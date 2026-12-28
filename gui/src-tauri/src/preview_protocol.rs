//! Streaming `rsrar-preview://localhost/{session_id}/{node_id}` protocol with HTTP Range
//! support plus `PE` / `ELF` / `Mach-O` binary header inspection.

use rsrar_core::CancelToken;
use serde::{Deserialize, Serialize};
use tauri::http::{Request, Response, StatusCode, header};

use crate::state::AppState;

/// Parsed executable/binary header summary shown in Quick Look.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BinaryHeaderInfo {
    pub kind: String,
    pub arch: String,
    pub detail: String,
}

/// Inspects the leading bytes of a file for `PE`, `ELF`, or `Mach-O` signatures.
pub fn inspect_binary_header(bytes: &[u8]) -> BinaryHeaderInfo {
    if bytes.starts_with(b"\x7FELF") {
        let bits = match bytes.get(4) {
            Some(2) => "64-bit",
            Some(1) => "32-bit",
            _ => "unknown",
        };
        let arch = match bytes.get(18..20) {
            Some([0x3E, 0x00]) => "x86_64",
            Some([0xB7, 0x00]) => "aarch64",
            Some([0x03, 0x00]) => "x86",
            _ => "unknown",
        };
        return BinaryHeaderInfo {
            kind: "ELF".to_owned(),
            arch: format!("{arch} ({bits})"),
            detail: "Executable and Linkable Format".to_owned(),
        };
    }
    if bytes.starts_with(b"\xCF\xFA\xED\xFE") || bytes.starts_with(b"\xFE\xED\xFA\xCF") {
        let arch = match bytes.get(4..8) {
            Some([0x0C, 0x00, 0x00, 0x01]) => "arm64",
            Some([0x07, 0x00, 0x00, 0x01]) => "x86_64",
            _ => "mach-o",
        };
        return BinaryHeaderInfo {
            kind: "Mach-O".to_owned(),
            arch: arch.to_owned(),
            detail: "Apple 64-bit binary".to_owned(),
        };
    }
    if bytes.starts_with(b"\xCA\xFE\xBA\xBE") {
        return BinaryHeaderInfo {
            kind: "Mach-O Universal".to_owned(),
            arch: "fat binary".to_owned(),
            detail: "Multi-architecture Apple binary".to_owned(),
        };
    }
    if bytes.starts_with(b"MZ") {
        return BinaryHeaderInfo {
            kind: "PE/COFF".to_owned(),
            arch: "Windows".to_owned(),
            detail: "Portable Executable".to_owned(),
        };
    }
    BinaryHeaderInfo {
        kind: "Data".to_owned(),
        arch: "—".to_owned(),
        detail: "Generic file".to_owned(),
    }
}

/// Handles `OPTIONS` preflight and `/icon/*` routes fast on the caller thread without decompression.
pub fn try_handle_icon_request(
    state: &AppState,
    request: &Request<Vec<u8>>,
) -> Option<Response<Vec<u8>>> {
    let origin = allowed_origin(request);
    if request.method() == tauri::http::Method::OPTIONS {
        return Some(
            with_cors(Response::builder().status(StatusCode::NO_CONTENT), origin)
                .body(Vec::new())
                .unwrap_or_default(),
        );
    }
    let icon_key = parse_icon_route(request.uri().path())?;
    let resp = match crate::system_icons::get_system_icon_png(state, &icon_key) {
        Some(png) => with_cors(
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, "image/png")
                .header(header::CACHE_CONTROL, "public, max-age=86400"),
            origin,
        )
        .body(png)
        .unwrap_or_default(),
        None => error_response(StatusCode::NOT_FOUND, "icon unavailable", origin),
    };
    Some(resp)
}

#[derive(Debug, Clone, Copy)]
enum ByteRange {
    /// `bytes=start-end` or `bytes=start-`
    From { start: usize, end: Option<usize> },
    /// `bytes=-suffix_len`
    Suffix(usize),
}

fn parse_range_header(hdr: &str) -> Result<ByteRange, ()> {
    let spec = hdr.trim().strip_prefix("bytes=").ok_or(())?;
    if spec.contains(',') {
        return Err(());
    }
    let (a, b) = spec.split_once('-').ok_or(())?;
    let a = a.trim();
    let b = b.trim();
    if a.is_empty() {
        let suffix = b.parse::<usize>().map_err(|_| ())?;
        if suffix == 0 {
            return Err(());
        }
        Ok(ByteRange::Suffix(suffix))
    } else {
        let start = a.parse::<usize>().map_err(|_| ())?;
        let end = if b.is_empty() {
            None
        } else {
            let e = b.parse::<usize>().map_err(|_| ())?;
            if e < start {
                return Err(());
            }
            Some(e)
        };
        Ok(ByteRange::From { start, end })
    }
}

/// Handles `rsrar-preview://localhost/{session_id}/{node_id}` requests with RFC 9110 `Range` slicing.
pub fn handle_preview_request(state: &AppState, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    if let Some(resp) = try_handle_icon_request(state, request) {
        return resp;
    }
    let origin = allowed_origin(request);
    let path = request.uri().path();
    let mut parts = path.trim_start_matches('/').split('/');
    let (Some(sid_s), Some(nid_s)) = (parts.next(), parts.next()) else {
        return error_response(StatusCode::BAD_REQUEST, "invalid preview URI", origin);
    };
    let (Ok(session_id), Ok(node_id)) = (sid_s.parse::<u32>(), nid_s.parse::<u32>()) else {
        return error_response(
            StatusCode::BAD_REQUEST,
            "invalid session or node id",
            origin,
        );
    };

    let parsed_range: Option<ByteRange> = match request
        .headers()
        .get(header::RANGE)
        .and_then(|v| v.to_str().ok())
    {
        Some(raw) => match parse_range_header(raw) {
            Ok(r) => Some(r),
            Err(()) => {
                return error_response(
                    StatusCode::RANGE_NOT_SATISFIABLE,
                    "malformed Range header",
                    origin,
                );
            }
        },
        None => None,
    };

    let read_cap: u64 = match parsed_range {
        Some(ByteRange::From { end: Some(end), .. }) => {
            (end as u64).saturating_add(1).min(64 * 1024 * 1024)
        }
        _ => 64 * 1024 * 1024,
    };

    let lookup_res: Result<
        (
            std::sync::Arc<dyn rsrar_core::ArchiveReader>,
            u32,
            u64,
            String,
        ),
        String,
    > = (|| {
        let guard = state.sessions.lock();
        let sess = guard
            .get(&session_id)
            .ok_or_else(|| "session not found".to_owned())?;
        let entry_idx = sess
            .index
            .entry_indices
            .get(node_id as usize)
            .copied()
            .ok_or_else(|| "node not found".to_owned())?;
        if entry_idx == u32::MAX {
            return Err("entry has no backing stream".to_owned());
        }
        let uncompressed = sess
            .index
            .nodes
            .get(node_id as usize)
            .map_or(0, |n| n.uncompressed_size);
        let name = sess.index.decoded_name(node_id);
        Ok((
            std::sync::Arc::clone(&sess.reader),
            entry_idx,
            uncompressed,
            mime_for_name(&name).to_owned(),
        ))
    })();

    let (reader, entry_idx, uncompressed_size, mime) = match lookup_res {
        Ok(v) => v,
        Err(msg) => return error_response(StatusCode::NOT_FOUND, &msg, origin),
    };

    if request.method() == tauri::http::Method::HEAD {
        return with_preview_headers(with_cors(
            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime)
                .header(header::ACCEPT_RANGES, "bytes")
                .header(header::CONTENT_LENGTH, uncompressed_size.to_string()),
            origin,
        ))
        .body(Vec::new())
        .unwrap_or_else(|_| {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "build error", origin)
        });
    }

    // Mutex guard is already dropped here so decompression never blocks navigation IPC.
    let mut bytes = Vec::new();
    if let Err(err) =
        reader.read_entry_stream(entry_idx, &mut bytes, Some(read_cap), &CancelToken::new())
    {
        return error_response(StatusCode::NOT_FOUND, &err.to_string(), origin);
    }
    let total = uncompressed_size.max(bytes.len() as u64);

    if let Some(range) = parsed_range {
        let resolved = match range {
            ByteRange::From { start, end } => {
                if start >= bytes.len() {
                    None
                } else {
                    let end_inc = end
                        .unwrap_or_else(|| bytes.len().saturating_sub(1))
                        .min(bytes.len().saturating_sub(1));
                    Some((start, end_inc))
                }
            }
            ByteRange::Suffix(suffix) => {
                // If the stream was capped below the full uncompressed size, we do not have
                // the true suffix of the file; return 416 rather than serving wrong mid-file bytes.
                if bytes.is_empty() || uncompressed_size > bytes.len() as u64 {
                    None
                } else {
                    let start = bytes.len().saturating_sub(suffix);
                    Some((start, bytes.len() - 1))
                }
            }
        };
        let Some((start, end_inc)) = resolved else {
            return with_preview_headers(with_cors(
                Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{total}")),
                origin,
            ))
            .body(Vec::new())
            .unwrap_or_default();
        };
        let slice = bytes.get(start..=end_inc).unwrap_or(&[]).to_vec();
        return with_preview_headers(with_cors(
            Response::builder()
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_TYPE, mime)
                .header(header::ACCEPT_RANGES, "bytes")
                .header(
                    header::CONTENT_RANGE,
                    format!("bytes {start}-{end_inc}/{total}"),
                ),
            origin,
        ))
        .body(slice)
        .unwrap_or_else(|_| {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "build error", origin)
        });
    }

    with_preview_headers(with_cors(
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes"),
        origin,
    ))
    .body(bytes)
    .unwrap_or_else(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR, "build error", origin))
}

const PREVIEW_CSP: &str =
    "default-src 'none'; style-src 'unsafe-inline'; img-src data:; media-src 'self'; sandbox";

fn with_preview_headers(builder: tauri::http::response::Builder) -> tauri::http::response::Builder {
    builder
        .header(header::X_CONTENT_TYPE_OPTIONS, "nosniff")
        .header(header::CONTENT_SECURITY_POLICY, PREVIEW_CSP)
}

fn allowed_origin(request: &Request<Vec<u8>>) -> &'static str {
    let raw = request
        .headers()
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    match raw {
        "http://tauri.localhost" => "http://tauri.localhost",
        "http://localhost:1420" => "http://localhost:1420",
        "https://tauri.localhost" => "https://tauri.localhost",
        _ => "tauri://localhost",
    }
}

fn with_cors(
    builder: tauri::http::response::Builder,
    origin: &'static str,
) -> tauri::http::response::Builder {
    builder
        .header(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin)
        .header(header::ACCESS_CONTROL_ALLOW_METHODS, "GET, HEAD, OPTIONS")
        .header(header::ACCESS_CONTROL_ALLOW_HEADERS, "Range, Content-Type")
        .header(
            header::ACCESS_CONTROL_EXPOSE_HEADERS,
            "Content-Range, Accept-Ranges, Content-Length",
        )
}

fn mime_for_name(name: &str) -> &'static str {
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        Some("gif") => "image/gif",
        Some("bmp") => "image/bmp",
        Some("ico") => "image/x-icon",
        Some("avif") => "image/avif",
        Some("svg") => "image/svg+xml",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mov") => "video/quicktime",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("flac") => "audio/flac",
        Some("ogg") => "audio/ogg",
        Some("m4a") => "audio/mp4",
        Some("aac") => "audio/aac",
        _ => "application/octet-stream",
    }
}

fn parse_icon_route(path: &str) -> Option<String> {
    if path == "/icon/app" {
        return Some("app".to_owned());
    }
    if path == "/icon/dir" {
        return Some("dir".to_owned());
    }
    let ext = path.strip_prefix("/icon/ext/")?;
    let clean: String = ext
        .chars()
        .take(16)
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    if clean.is_empty() {
        Some("file".to_owned())
    } else {
        Some(clean)
    }
}

fn error_response(status: StatusCode, msg: &str, origin: &'static str) -> Response<Vec<u8>> {
    with_preview_headers(with_cors(
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8"),
        origin,
    ))
    .body(msg.as_bytes().to_vec())
    .unwrap_or_default()
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use std::io::Write;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use bytes::Bytes;
    use rsrar_core::{
        ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveReader, ArchiveSummary,
        CancelToken, CompressionMethod, CoreError, EntryKind, ExtractionReport, MemoryBackend,
        ProgressSink, SafeEntrySink,
    };
    use rsrar_vfs::ArchiveIndex;

    use super::*;
    use crate::state::ArchiveSession;

    struct StubReader {
        payload: Vec<u8>,
        reads: Arc<AtomicUsize>,
    }

    impl ArchiveReader for StubReader {
        fn format_info(&self) -> ArchiveFormatInfo {
            ArchiveFormatInfo {
                format: ArchiveFormatId::Zip,
                is_solid: false,
                is_encrypted_headers: false,
                has_encrypted_entries: false,
                is_multivolume: false,
                dictionary_size: None,
                comment: None,
                volume_count: 1,
                codecs: vec![CompressionMethod::Store],
            }
        }
        fn scan_entries(
            &self,
            _sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
            _cancel: &CancelToken,
        ) -> Result<ArchiveSummary, CoreError> {
            Ok(ArchiveSummary::default())
        }
        fn extract_entries(
            &self,
            _indices: &[u32],
            _extractor: &dyn SafeEntrySink,
            _progress: &dyn ProgressSink,
            _cancel: &CancelToken,
        ) -> Result<ExtractionReport, CoreError> {
            Ok(ExtractionReport::default())
        }
        fn read_entry_stream(
            &self,
            _index: u32,
            writer: &mut dyn Write,
            max_bytes: Option<u64>,
            _cancel: &CancelToken,
        ) -> Result<u64, CoreError> {
            self.reads.fetch_add(1, Ordering::SeqCst);
            let limit = max_bytes
                .and_then(|m| usize::try_from(m).ok())
                .unwrap_or(self.payload.len())
                .min(self.payload.len());
            writer.write_all(self.payload.get(..limit).unwrap_or(&[]))?;
            Ok(limit as u64)
        }
    }

    fn state_with_entry(
        name: &str,
        payload: Vec<u8>,
        advertised_size: u64,
    ) -> (AppState, Arc<AtomicUsize>) {
        let state = AppState::default();
        let reads = Arc::new(AtomicUsize::new(0));
        let mut index = ArchiveIndex::new();
        index.insert_entry(&ArchiveEntry {
            index: 0,
            raw_path: Bytes::from(name.to_owned()),
            is_utf8_flagged: true,
            kind: EntryKind::File,
            uncompressed_size: advertised_size,
            compressed_size: payload.len() as u64,
            mtime_unix_ns: None,
            ctime_unix_ns: None,
            unix_mode: None,
            win_attrs: None,
            checksum: None,
            method: CompressionMethod::Store,
            is_encrypted: false,
            solid_block_id: None,
            header_offset: 0,
        });
        index.finalize();
        let reader: Arc<dyn ArchiveReader> = Arc::new(StubReader {
            payload,
            reads: Arc::clone(&reads),
        });
        state.sessions.lock().insert(
            1,
            ArchiveSession {
                source: "test.zip".to_owned(),
                local_path: None,
                name_hint: None,
                volume_paths: Vec::new(),
                is_multivolume: false,
                backend: Arc::new(MemoryBackend::new(Bytes::new())),
                reader,
                password: None,
                index,
                viewport_cache: None,
                taint: None,
                is_solid: false,
                is_encrypted: false,
                format_name: "ZIP".to_owned(),
                comment: None,
            },
        );
        (state, reads)
    }

    #[test]
    fn preview_sets_nosniff_and_sandbox_csp_on_svg() {
        let (state, _) = state_with_entry("icon.svg", b"<svg/>".to_vec(), 6);
        let req = Request::builder()
            .uri("rsrar-preview://localhost/1/1")
            .body(Vec::new())
            .unwrap();
        let resp = handle_preview_request(&state, &req);
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(
            resp.headers().get(header::X_CONTENT_TYPE_OPTIONS).unwrap(),
            "nosniff"
        );
        let csp = resp
            .headers()
            .get(header::CONTENT_SECURITY_POLICY)
            .unwrap()
            .to_str()
            .unwrap();
        assert!(csp.contains("sandbox"));
    }

    #[test]
    fn preview_head_skips_decompression() {
        let (state, reads) = state_with_entry("video.mp4", b"0123456789".to_vec(), 999_999);
        let req = Request::builder()
            .method(tauri::http::Method::HEAD)
            .uri("rsrar-preview://localhost/1/1")
            .body(Vec::new())
            .unwrap();
        let resp = handle_preview_request(&state, &req);
        assert_eq!(resp.status(), StatusCode::OK);
        assert_eq!(reads.load(Ordering::SeqCst), 0);
        assert_eq!(
            resp.headers().get(header::CONTENT_LENGTH).unwrap(),
            "999999"
        );
        assert_eq!(resp.body().as_slice(), b"");
    }

    #[test]
    fn preview_suffix_range_rejects_capped_large_file() {
        let (state, _) = state_with_entry("big.mp4", vec![0u8; 16], 100 * 1024 * 1024);
        let req = Request::builder()
            .uri("rsrar-preview://localhost/1/1")
            .header(header::RANGE, "bytes=-8")
            .body(Vec::new())
            .unwrap();
        let resp = handle_preview_request(&state, &req);
        assert_eq!(resp.status(), StatusCode::RANGE_NOT_SATISFIABLE);
        assert_eq!(
            resp.headers().get(header::CONTENT_RANGE).unwrap(),
            "bytes */104857600"
        );
    }
}
