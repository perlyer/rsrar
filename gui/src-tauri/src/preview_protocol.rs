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
                if bytes.is_empty() {
                    None
                } else {
                    let start = bytes.len().saturating_sub(suffix);
                    Some((start, bytes.len() - 1))
                }
            }
        };
        let Some((start, end_inc)) = resolved else {
            return with_cors(
                Response::builder()
                    .status(StatusCode::RANGE_NOT_SATISFIABLE)
                    .header(header::CONTENT_RANGE, format!("bytes */{total}")),
                origin,
            )
            .body(Vec::new())
            .unwrap_or_default();
        };
        let slice = bytes.get(start..=end_inc).unwrap_or(&[]).to_vec();
        return with_cors(
            Response::builder()
                .status(StatusCode::PARTIAL_CONTENT)
                .header(header::CONTENT_TYPE, mime)
                .header(header::ACCEPT_RANGES, "bytes")
                .header(
                    header::CONTENT_RANGE,
                    format!("bytes {start}-{end_inc}/{total}"),
                ),
            origin,
        )
        .body(slice)
        .unwrap_or_else(|_| {
            error_response(StatusCode::INTERNAL_SERVER_ERROR, "build error", origin)
        });
    }

    with_cors(
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, mime)
            .header(header::ACCEPT_RANGES, "bytes"),
        origin,
    )
    .body(bytes)
    .unwrap_or_else(|_| error_response(StatusCode::INTERNAL_SERVER_ERROR, "build error", origin))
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
    with_cors(
        Response::builder()
            .status(status)
            .header(header::CONTENT_TYPE, "text/plain; charset=utf-8"),
        origin,
    )
    .body(msg.as_bytes().to_vec())
    .unwrap_or_default()
}
