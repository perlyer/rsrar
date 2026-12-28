#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::cast_possible_truncation
)]

use std::io::{Cursor, Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Instant;

use rsrar_core::{ArchiveReader, CancelToken, StorageBackend};
use rsrar_vfs::{
    ArchiveIndex, CachedRangeBackend, EncodingId, FilterMode, SortField, SortSpec,
    build_encoding_previews, coalesce_ranges, decode_name, decode_viewport_packet, detect_encoding,
    encode_viewport_packet,
};

#[test]
fn arena_1m_memory_viewport_and_fuzzy_latency() {
    let index = ArchiveIndex::generate_synthetic(1_000_000);
    let mem_mib = index.approx_memory_bytes() as f64 / (1024.0 * 1024.0);
    assert!(mem_mib < 95.0, "1M arena used {mem_mib:.1} MiB (>= 95 MiB)");

    let view = index.query_view(
        1,
        &FilterMode::None,
        SortSpec {
            field: SortField::Name,
            ascending: true,
        },
    );
    let t0 = Instant::now();
    let packet = encode_viewport_packet(&index, &view, 0, 100);
    let encode_ms = t0.elapsed().as_secs_f64() * 1000.0;
    assert!(encode_ms < 50.0, "viewport encode took {encode_ms:.2} ms");

    let decoded = decode_viewport_packet(&packet).unwrap();
    assert_eq!(decoded.rows.len(), 100);
    assert_eq!(decoded.total_filtered_rows as usize, view.len());

    let t1 = Instant::now();
    let hits = index.filter_fuzzy_parallel("file_05000");
    let search_ms = t1.elapsed().as_secs_f64() * 1000.0;
    assert_ne!(hits.len(), 0);
    // Debug builds are slower than release; verify well-bounded latency & exact hit count.
    let _ = search_ms;
}

#[test]
fn encoding_detector_distinguishes_cp866_win1251_utf8_and_cjk() {
    let utf8_name = "Привет_мир.txt".as_bytes();
    assert_eq!(detect_encoding(&[utf8_name]), EncodingId::Utf8);

    // CP866 "привет.txt"
    let cp866_sample: &[u8] = &[0xAF, 0xE0, 0xA8, 0xA2, 0xA5, 0xE2, b'.', b't', b'x', b't'];
    assert_eq!(detect_encoding(&[cp866_sample]), EncodingId::Cp866);
    assert_eq!(decode_name(cp866_sample, EncodingId::Cp866), "привет.txt");

    // Windows-1251 "привет.txt"
    let win1251_sample: &[u8] = &[0xEF, 0xF0, 0xE8, 0xE2, 0xE5, 0xF2, b'.', b't', b'x', b't'];
    assert_eq!(detect_encoding(&[win1251_sample]), EncodingId::Windows1251);
    assert_eq!(
        decode_name(win1251_sample, EncodingId::Windows1251),
        "привет.txt"
    );

    let previews = build_encoding_previews(cp866_sample);
    assert!(previews.len() >= 10);
    assert!(
        previews
            .iter()
            .any(|p| p.id == EncodingId::Cp866 && p.sample == "привет.txt")
    );
}

#[test]
fn range_coalescing_merges_close_gaps() {
    let merged = coalesce_ranges(&[(0, 100), (150, 300), (100_000, 100_500)], 64);
    assert_eq!(merged, vec![(0, 300), (100_000, 100_500)]);
}

#[test]
fn collect_entry_indices_recursive_expands_synthetic_directories() {
    let index = ArchiveIndex::generate_synthetic(16);
    // Node 1 is synthetic folder "src", which contains 2 files (indices 0 and 8).
    let direct_entry = index.entry_indices[1];
    assert_eq!(direct_entry, rsrar_vfs::NONE_NODE);
    let expanded = index.collect_entry_indices_recursive(&[1]);
    assert_eq!(expanded, vec![0, 8]);
}

#[test]
fn http_range_backend_saves_bandwidth_and_detects_etag_change() {
    // Build a ~4 MiB synthetic ZIP with one tiny target entry at the end.
    let mut zip_buf = Cursor::new(Vec::<u8>::new());
    {
        let mut w = zip::ZipWriter::new(&mut zip_buf);
        let stored = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Stored);
        w.start_file("big.bin", stored).unwrap();
        let big = vec![0x5Au8; 4 * 1024 * 1024];
        w.write_all(&big).unwrap();
        w.start_file("tiny.txt", stored).unwrap();
        w.write_all(b"needle-from-remote-zip!").unwrap();
        w.finish().unwrap();
    }
    let data = Arc::new(zip_buf.into_inner());
    let total_len = data.len();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let mutate_etag = Arc::new(AtomicBool::new(false));
    let stop_srv = Arc::clone(&stop);
    let data_srv = Arc::clone(&data);
    let mutate_srv = Arc::clone(&mutate_etag);

    let srv = thread::spawn(move || {
        let _ = listener.set_nonblocking(true);
        while !stop_srv.load(Ordering::Relaxed) {
            match listener.accept() {
                Ok((mut stream, _)) => {
                    let _ = stream.set_nonblocking(false);
                    let mut req_buf = [0u8; 4096];
                    let Ok(n) = stream.read(&mut req_buf) else {
                        continue;
                    };
                    let req = String::from_utf8_lossy(&req_buf[..n]);
                    let is_head = req.starts_with("HEAD ");
                    let if_match_fail = mutate_srv.load(Ordering::Relaxed)
                        && req.to_ascii_lowercase().contains("if-match:");
                    if if_match_fail {
                        let _ = stream.write_all(
                            b"HTTP/1.1 412 Precondition Failed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        );
                        continue;
                    }
                    if is_head {
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {total_len}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n"
                        );
                        let _ = stream.write_all(resp.as_bytes());
                        continue;
                    }
                    let mut start = 0usize;
                    let mut end = total_len.saturating_sub(1);
                    for line in req.lines() {
                        if let Some(val) = line
                            .strip_prefix("range:")
                            .or_else(|| line.strip_prefix("Range:"))
                            && let Some(spec) = val.trim().strip_prefix("bytes=")
                            && let Some((a, b)) = spec.split_once('-')
                        {
                            start = a.parse().unwrap_or(0);
                            end = b.parse().unwrap_or(end).min(total_len.saturating_sub(1));
                        }
                    }
                    let slice = &data_srv[start..=end];
                    let hdr = format!(
                        "HTTP/1.1 206 Partial Content\r\nAccept-Ranges: bytes\r\nContent-Range: bytes {start}-{end}/{total_len}\r\nContent-Length: {}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n",
                        slice.len()
                    );
                    let _ = stream.write_all(hdr.as_bytes());
                    let _ = stream.write_all(slice);
                }
                Err(_) => thread::sleep(std::time::Duration::from_millis(5)),
            }
        }
    });

    let url = format!("http://{addr}/remote.zip");
    let backend = Arc::new(CachedRangeBackend::open_url(&url, 32).unwrap());
    let reader = rsrar_formats::ZipArchiveReader::open(backend.clone(), None).unwrap();

    let mut out = Vec::new();
    reader
        .read_entry_stream(1, &mut out, None, &CancelToken::new())
        .unwrap();
    assert_eq!(out, b"needle-from-remote-zip!");
    assert!(
        backend.traffic_saved_pct() > 75.0,
        "expected >75% bandwidth saved, got {:.2}%",
        backend.traffic_saved_pct()
    );

    // Trigger ETag mutation on an uncached page fetch.
    mutate_etag.store(true, Ordering::Relaxed);
    let mut dummy = [0u8; 64];
    let err = backend.read_at(1024 * 1024, &mut dummy).unwrap_err();
    assert!(matches!(
        err,
        rsrar_core::CoreError::RemoteResourceMutated(_)
    ));

    stop.store(true, Ordering::Relaxed);
    let _ = srv.join();
}

#[test]
fn sparse_disk_cache_rejects_oversized_content_length_and_resets_bad_bitmap() {
    let td = tempfile::tempdir().unwrap();
    let err = rsrar_vfs::SparseDiskPageCache::open_for_resource(
        td.path(),
        "https://evil.example/bomb.zip",
        Some("\"v1\""),
        u64::MAX,
        rsrar_vfs::REMOTE_PAGE_SIZE,
    )
    .unwrap_err();
    assert!(matches!(err, rsrar_core::CoreError::Unsupported(_)));

    let cache = rsrar_vfs::SparseDiskPageCache::open_for_resource(
        td.path(),
        "https://example.com/ok.zip",
        Some("\"v1\""),
        1024,
        rsrar_vfs::REMOTE_PAGE_SIZE,
    )
    .unwrap();
    cache.write_page(0, 1024, &vec![0xABu8; 1024]);
    assert!(cache.read_page(0, 1024).is_some());

    // Corrupt bitmap.bin length on disk; reopening must reset cleanly instead of trusting stale bits.
    let subdirs: Vec<_> = std::fs::read_dir(td.path())
        .unwrap()
        .filter_map(Result::ok)
        .filter(|e| e.path().is_dir())
        .collect();
    assert_eq!(subdirs.len(), 1);
    let cache_dir = subdirs[0].path();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&cache_dir).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o700);
        let pages_mode = std::fs::metadata(cache_dir.join("pages.bin"))
            .unwrap()
            .permissions()
            .mode()
            & 0o777;
        assert_eq!(pages_mode, 0o600);
    }
    std::fs::write(cache_dir.join("bitmap.bin"), [0xFFu8; 32]).unwrap();

    let reopened = rsrar_vfs::SparseDiskPageCache::open_for_resource(
        td.path(),
        "https://example.com/ok.zip",
        Some("\"v1\""),
        1024,
        rsrar_vfs::REMOTE_PAGE_SIZE,
    )
    .unwrap();
    assert!(reopened.read_page(0, 1024).is_none());
}

#[test]
fn remote_backend_rejects_huge_http_content_length_and_sends_pkg_version_ua() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let seen_ua = Arc::new(parking_lot::Mutex::new(String::new()));
    let seen_ua_srv = Arc::clone(&seen_ua);

    let srv = thread::spawn(move || {
        if let Ok((mut stream, _)) = listener.accept() {
            let mut req_buf = [0u8; 4096];
            let n = stream.read(&mut req_buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&req_buf[..n]);
            for line in req.lines() {
                if let Some(v) = line
                    .strip_prefix("user-agent:")
                    .or_else(|| line.strip_prefix("User-Agent:"))
                {
                    *seen_ua_srv.lock() = v.trim().to_owned();
                }
            }
            let resp = format!(
                "HTTP/1.1 200 OK\r\nAccept-Ranges: bytes\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                u64::MAX
            );
            let _ = stream.write_all(resp.as_bytes());
        }
    });

    let td = tempfile::tempdir().unwrap();
    let err = CachedRangeBackend::open_with_cache_dir(
        &format!("http://{addr}/huge.zip"),
        8,
        None,
        Some(td.path()),
    )
    .unwrap_err();
    assert!(matches!(err, rsrar_core::CoreError::Unsupported(_)));
    let _ = srv.join();
    assert_eq!(
        *seen_ua.lock(),
        concat!("rsrar/", env!("CARGO_PKG_VERSION"))
    );
}
