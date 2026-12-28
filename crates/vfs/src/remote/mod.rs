//! HTTP/HTTPS and native `s3://` Range-based [`StorageBackend`] with L1 RAM LRU cache,
//! L2 persistent sparse disk cache, `< 64 KiB` range coalescing, and AWS SigV4 signing.

mod disk_cache;
mod s3_sigv4;

use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bytes::Bytes;
use lru::LruCache;
use parking_lot::Mutex;
use reqwest::blocking::Client;
use reqwest::header::{ACCEPT_RANGES, CONTENT_LENGTH, ETAG, IF_MATCH, RANGE};
use rsrar_core::{CoreError, StorageBackend};

pub use disk_cache::{MAX_REMOTE_ARCHIVE_BYTES, SparseDiskPageCache};
pub use s3_sigv4::{S3Credentials, parse_s3_uri, sign_s3_v4_request};

/// Default remote cache page size (`256 KiB`).
pub const REMOTE_PAGE_SIZE: u64 = 256 * 1024;

/// Default L1 RAM cache capacity (`64 MiB` = 256 pages).
pub const DEFAULT_CACHE_PAGES: usize = 256;

/// Coalescing gap threshold (`64 KiB`).
pub const COALESCE_GAP_BYTES: u64 = 64 * 1024;

struct S3AuthContext {
    creds: S3Credentials,
    host: String,
    canonical_uri: String,
}

/// Positional remote archive backend powered by HTTP byte-range requests (`rustls`),
/// optional AWS SigV4 `s3://` signing, L1 RAM LRU cache, and L2 persistent sparse disk cache.
pub struct CachedRangeBackend {
    client: Client,
    url: String,
    total_len: u64,
    etag: Option<String>,
    s3_auth: Option<S3AuthContext>,
    cache: Mutex<LruCache<u64, Bytes>>,
    disk_cache: Option<SparseDiskPageCache>,
    bytes_fetched: AtomicU64,
    requests_made: AtomicU64,
}

impl std::fmt::Debug for CachedRangeBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedRangeBackend")
            .field("url", &self.url)
            .field("total_len", &self.total_len)
            .field("is_s3_signed", &self.s3_auth.is_some())
            .field("has_l2_cache", &self.disk_cache.is_some())
            .field("bytes_fetched", &self.bytes_fetched.load(Ordering::Relaxed))
            .field("requests_made", &self.requests_made.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

fn default_private_l2_cache_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(xdg).join("rsrar").join("remote-cache");
    }
    #[cfg(windows)]
    if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
        return PathBuf::from(local).join("rsrar").join("remote-cache");
    }
    if let Some(home) = std::env::var_os("HOME").filter(|v| !v.is_empty()) {
        return PathBuf::from(home)
            .join(".cache")
            .join("rsrar")
            .join("remote-cache");
    }
    #[cfg(target_os = "linux")]
    let user_tag = {
        #[allow(unsafe_code)]
        // SAFETY: `geteuid` is a trivial POSIX getter with no preconditions.
        unsafe { libc::geteuid() }.to_string()
    };
    #[cfg(not(target_os = "linux"))]
    let user_tag: String = std::env::var("USER")
        .or_else(|_| std::env::var("LOGNAME"))
        .or_else(|_| std::env::var("USERNAME"))
        .ok()
        .map(|s| {
            s.chars()
                .filter(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
                .collect::<String>()
        })
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| std::process::id().to_string());
    std::env::temp_dir().join(format!("rsrar-remote-cache-{user_tag}"))
}

impl CachedRangeBackend {
    /// Connects to an HTTP/HTTPS URL via `HEAD`, enabling L2 disk cache automatically.
    pub fn open_url(url: &str, max_pages: usize) -> Result<Self, CoreError> {
        Self::open_url_or_s3(url, max_pages, None)
    }

    /// Connects to an HTTP/HTTPS or `s3://bucket/key` URL with optional SigV4 credentials.
    pub fn open_url_or_s3(
        spec: &str,
        max_pages: usize,
        s3_creds: Option<S3Credentials>,
    ) -> Result<Self, CoreError> {
        let base_dir = default_private_l2_cache_dir();
        Self::open_with_cache_dir(spec, max_pages, s3_creds, Some(&base_dir))
    }

    /// Opens a remote HTTP/HTTPS or `s3://` resource using a custom L2 cache directory.
    pub fn open_with_cache_dir(
        spec: &str,
        max_pages: usize,
        s3_creds: Option<S3Credentials>,
        l2_cache_dir: Option<&Path>,
    ) -> Result<Self, CoreError> {
        let client = Client::builder()
            .user_agent(concat!("rsrar/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| CoreError::Network(format!("HTTP client init: {e}")))?;

        let (url, s3_auth) = if spec.starts_with("s3://") {
            let creds = s3_creds.or_else(S3Credentials::from_env).ok_or_else(|| {
                CoreError::AuthFailed(
                    "S3 credentials missing (set AWS_ACCESS_KEY_ID/SECRET)".to_owned(),
                )
            })?;
            let (https_url, host, canonical_uri) =
                parse_s3_uri(spec, creds.endpoint.as_deref(), &creds.region)?;
            (
                https_url,
                Some(S3AuthContext {
                    creds,
                    host,
                    canonical_uri,
                }),
            )
        } else {
            (spec.to_owned(), None)
        };

        let mut head_req = client.head(&url);
        if let Some(auth) = &s3_auth {
            let sig_headers = sign_s3_v4_request(
                "HEAD",
                &auth.canonical_uri,
                "",
                &[("host".to_owned(), auth.host.clone())],
                &auth.creds,
                time::OffsetDateTime::now_utc(),
            );
            for (k, v) in sig_headers {
                head_req = head_req.header(k, v);
            }
        }
        let resp = head_req
            .send()
            .map_err(|e| CoreError::Network(format!("HEAD {url}: {e}")))?;

        if !resp.status().is_success() {
            return Err(CoreError::Network(format!(
                "HEAD {url} failed with HTTP {}",
                resp.status()
            )));
        }

        let accept_ranges = resp
            .headers()
            .get(ACCEPT_RANGES)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        if accept_ranges.eq_ignore_ascii_case("none") {
            return Err(CoreError::Unsupported(
                "remote server explicitly disabled byte-range requests".to_owned(),
            ));
        }

        let total_len = resp
            .headers()
            .get(CONTENT_LENGTH)
            .and_then(|v| v.to_str().ok())
            .and_then(|s| s.parse::<u64>().ok())
            .ok_or_else(|| {
                CoreError::Network("remote server omitted Content-Length header".to_owned())
            })?;
        if total_len > MAX_REMOTE_ARCHIVE_BYTES {
            return Err(CoreError::Unsupported(format!(
                "remote archive length {total_len} exceeds maximum supported size ({MAX_REMOTE_ARCHIVE_BYTES} bytes)"
            )));
        }

        let etag = resp
            .headers()
            .get(ETAG)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned);

        let disk_cache = l2_cache_dir.and_then(|d| {
            SparseDiskPageCache::open_for_resource(
                d,
                &url,
                etag.as_deref(),
                total_len,
                REMOTE_PAGE_SIZE,
            )
            .ok()
        });

        let cap = NonZeroUsize::new(max_pages.max(4)).unwrap_or(NonZeroUsize::MIN);
        Ok(Self {
            client,
            url,
            total_len,
            etag,
            s3_auth,
            cache: Mutex::new(LruCache::new(cap)),
            disk_cache,
            bytes_fetched: AtomicU64::new(0),
            requests_made: AtomicU64::new(0),
        })
    }

    /// Returns percentage of the total archive size avoided via range requests.
    pub fn traffic_saved_pct(&self) -> f64 {
        if self.total_len == 0 {
            return 0.0;
        }
        let fetched = self.bytes_fetched.load(Ordering::Relaxed);
        let saved = self.total_len.saturating_sub(fetched);
        (saved as f64 / self.total_len as f64) * 100.0
    }

    fn fetch_page(&self, page_idx: u64) -> Result<Bytes, CoreError> {
        {
            let mut guard = self.cache.lock();
            if let Some(hit) = guard.get(&page_idx) {
                return Ok(hit.clone());
            }
        }
        let start = page_idx.saturating_mul(REMOTE_PAGE_SIZE);
        if start >= self.total_len {
            return Ok(Bytes::new());
        }
        let end_inclusive = start
            .saturating_add(REMOTE_PAGE_SIZE)
            .saturating_sub(1)
            .min(self.total_len.saturating_sub(1));
        let expected_len = usize::try_from(end_inclusive - start + 1).unwrap_or(0);

        if let Some(l2) = &self.disk_cache
            && let Some(hit) = l2.read_page(page_idx, expected_len)
        {
            self.cache.lock().put(page_idx, hit.clone());
            return Ok(hit);
        }

        let data = self.fetch_range_raw(start, end_inclusive)?;
        if let Some(l2) = &self.disk_cache {
            l2.write_page(page_idx, expected_len, &data);
        }
        self.cache.lock().put(page_idx, data.clone());
        Ok(data)
    }

    fn fetch_range_raw(&self, start: u64, end_inclusive: u64) -> Result<Bytes, CoreError> {
        let range_val = format!("bytes={start}-{end_inclusive}");
        let mut req = self.client.get(&self.url).header(RANGE, &range_val);
        // RFC 9110 §13.1.1 forbids weak ETags (`W/"..."`) in `If-Match`.
        let strong_etag = self.etag.as_deref().filter(|e| !e.starts_with("W/"));
        if let Some(etag) = strong_etag {
            req = req.header(IF_MATCH, etag);
        }
        if let Some(auth) = &self.s3_auth {
            let mut to_sign = vec![
                ("host".to_owned(), auth.host.clone()),
                ("range".to_owned(), range_val),
            ];
            if let Some(etag) = strong_etag {
                to_sign.push(("if-match".to_owned(), etag.to_owned()));
            }
            let sig_headers = sign_s3_v4_request(
                "GET",
                &auth.canonical_uri,
                "",
                &to_sign,
                &auth.creds,
                time::OffsetDateTime::now_utc(),
            );
            for (k, v) in sig_headers {
                req = req.header(k, v);
            }
        }

        let resp = req
            .send()
            .map_err(|e| CoreError::Network(format!("GET range {start}-{end_inclusive}: {e}")))?;

        if resp.status() == reqwest::StatusCode::PRECONDITION_FAILED {
            return Err(CoreError::RemoteResourceMutated(self.url.clone()));
        }
        let status = resp.status();
        let allow_full_200 =
            status == reqwest::StatusCode::OK && start == 0 && self.total_len <= REMOTE_PAGE_SIZE;
        if status != reqwest::StatusCode::PARTIAL_CONTENT && !allow_full_200 {
            if status == reqwest::StatusCode::OK {
                return Err(CoreError::Unsupported(
                    "remote server ignored Range header (returned 200 OK instead of 206)"
                        .to_owned(),
                ));
            }
            return Err(CoreError::Network(format!(
                "GET range failed with HTTP {status}"
            )));
        }
        let bytes = resp
            .bytes()
            .map_err(|e| CoreError::Network(format!("read range body: {e}")))?;
        self.requests_made.fetch_add(1, Ordering::Relaxed);
        self.bytes_fetched
            .fetch_add(bytes.len() as u64, Ordering::Relaxed);
        Ok(bytes)
    }
}

/// Coalesces overlapping or nearly-adjacent byte intervals (gap `< gap_bytes`).
pub fn coalesce_ranges(ranges: &[(u64, u64)], gap_bytes: u64) -> Vec<(u64, u64)> {
    if ranges.is_empty() {
        return Vec::new();
    }
    let mut sorted = ranges.to_vec();
    sorted.sort_unstable_by_key(|&(s, e)| (s, e));
    let mut out = Vec::new();
    let mut cur_opt: Option<(u64, u64)> = None;
    for (s, e) in sorted {
        if let Some((cs, ce)) = cur_opt {
            if s <= ce.saturating_add(gap_bytes) {
                cur_opt = Some((cs, ce.max(e)));
            } else {
                out.push((cs, ce));
                cur_opt = Some((s, e));
            }
        } else {
            cur_opt = Some((s, e));
        }
    }
    if let Some(last) = cur_opt {
        out.push(last);
    }
    out
}

impl StorageBackend for CachedRangeBackend {
    fn len(&self) -> u64 {
        self.total_len
    }

    fn is_remote(&self) -> bool {
        true
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, CoreError> {
        if offset >= self.total_len || buf.is_empty() {
            return Ok(0);
        }
        let total_want = (buf.len() as u64).min(self.total_len - offset);
        let mut copied = 0usize;
        while (copied as u64) < total_want {
            let cur_off = offset.saturating_add(copied as u64);
            let page_idx = cur_off / REMOTE_PAGE_SIZE;
            let in_page = usize::try_from(cur_off % REMOTE_PAGE_SIZE).unwrap_or(0);
            let page = self.fetch_page(page_idx)?;
            if in_page >= page.len() {
                break;
            }
            let avail = page.len() - in_page;
            let rem = usize::try_from(total_want - copied as u64).unwrap_or(avail);
            let take = avail.min(rem);
            if let (Some(src), Some(dst)) = (
                page.get(in_page..in_page + take),
                buf.get_mut(copied..copied + take),
            ) {
                dst.copy_from_slice(src);
                copied += take;
            } else {
                break;
            }
        }
        Ok(copied)
    }

    fn prefetch_ranges(&self, ranges: &[(u64, u64)]) -> Result<(), CoreError> {
        for (start, end) in coalesce_ranges(ranges, COALESCE_GAP_BYTES) {
            if end <= start {
                continue;
            }
            let first = start / REMOTE_PAGE_SIZE;
            let last = (end - 1) / REMOTE_PAGE_SIZE;
            for page in first..=last.min(first + 32) {
                let _ = self.fetch_page(page)?;
            }
        }
        Ok(())
    }

    fn bytes_transferred(&self) -> u64 {
        self.bytes_fetched.load(Ordering::Relaxed)
    }

    fn remote_requests(&self) -> u64 {
        self.requests_made.load(Ordering::Relaxed)
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::Arc;

    #[test]
    fn signs_s3_v4_deterministically() {
        let creds = S3Credentials {
            access_key_id: "AKIAEXAMPLE".to_owned(),
            secret_access_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY".to_owned(),
            session_token: None,
            region: "us-east-1".to_owned(),
            endpoint: None,
        };
        let dt = time::OffsetDateTime::from_unix_timestamp(1_766_660_000).unwrap();
        let h1 = sign_s3_v4_request(
            "GET",
            "/archive.tar.zst",
            "",
            &[
                (
                    "host".to_owned(),
                    "bucket.s3.us-east-1.amazonaws.com".to_owned(),
                ),
                ("range".to_owned(), "bytes=0-255".to_owned()),
            ],
            &creds,
            dt,
        );
        let h2 = sign_s3_v4_request(
            "GET",
            "/archive.tar.zst",
            "",
            &[
                (
                    "host".to_owned(),
                    "bucket.s3.us-east-1.amazonaws.com".to_owned(),
                ),
                ("range".to_owned(), "bytes=0-255".to_owned()),
            ],
            &creds,
            dt,
        );
        assert_eq!(h1, h2);
        let auth = h1.iter().find(|(k, _)| k == "Authorization").unwrap();
        assert!(
            auth.1
                .starts_with("AWS4-HMAC-SHA256 Credential=AKIAEXAMPLE/")
        );
        assert!(
            auth.1
                .contains("SignedHeaders=host;range;x-amz-content-sha256;x-amz-date")
        );
    }

    #[test]
    fn s3_backend_sends_sigv4_and_hits_l2_sparse_disk_cache() {
        let payload: Vec<u8> = (0..1024).map(|i| u8::try_from(i % 251).unwrap()).collect();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let saw_sigv4 = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let saw_flag = Arc::clone(&saw_sigv4);
        let data = payload.clone();

        let srv = std::thread::spawn(move || {
            // Serve 3 requests: HEAD + GET (instance 1) + HEAD (instance 2; GET served from L2!).
            for _ in 0..3 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut req_buf = [0u8; 4096];
                let n = stream.read(&mut req_buf).unwrap_or(0);
                let req = String::from_utf8_lossy(req_buf.get(..n).unwrap_or(&[]));
                if req.to_ascii_lowercase().contains("aws4-hmac-sha256") {
                    saw_flag.store(true, Ordering::Relaxed);
                }
                if req.starts_with("HEAD ") {
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                } else {
                    let resp = format!(
                        "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    let _ = stream.write_all(resp.as_bytes());
                    let _ = stream.write_all(&data);
                }
            }
        });

        let td = tempfile::tempdir().unwrap();
        let creds = S3Credentials {
            access_key_id: "AKIA_TEST".to_owned(),
            secret_access_key: "SECRET_TEST".to_owned(),
            session_token: None,
            region: "us-east-1".to_owned(),
            endpoint: Some(format!("http://{addr}")),
        };
        let b1 = CachedRangeBackend::open_with_cache_dir(
            "s3://demo/archive.bin",
            8,
            Some(creds.clone()),
            Some(td.path()),
        )
        .unwrap();
        let mut out1 = vec![0u8; 1024];
        b1.read_exact_at(0, &mut out1).unwrap();
        assert_eq!(out1, payload);
        assert_eq!(b1.remote_requests(), 1);
        assert!(saw_sigv4.load(Ordering::Relaxed));

        // Second fresh backend with matching ETag hits L2 disk cache => 0 GET requests!
        let b2 = CachedRangeBackend::open_with_cache_dir(
            "s3://demo/archive.bin",
            8,
            Some(creds),
            Some(td.path()),
        )
        .unwrap();
        let mut out2 = vec![0u8; 1024];
        b2.read_exact_at(0, &mut out2).unwrap();
        assert_eq!(out2, payload);
        assert_eq!(b2.remote_requests(), 0);

        let _ = srv.join();
    }
}
