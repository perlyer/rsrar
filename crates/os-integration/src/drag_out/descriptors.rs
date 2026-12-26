//! Cross-platform clipboard descriptor payload builders (`CF_HDROP`, `CFSTR_FILEDESCRIPTORW`).

use std::path::PathBuf;

/// Windows `FILETIME` epoch offset (100-ns intervals from 1601-01-01 to 1970-01-01).
pub(super) const WINDOWS_EPOCH_DIFF_100NS: u64 = 116_444_736_000_000_000;

pub fn build_cf_hdrop_payload(paths: &[PathBuf]) -> Vec<u8> {
    let mut out = Vec::with_capacity(22 + paths.len() * 64);
    // DROPFILES header: pFiles = 20, pt = (0, 0), fNC = 0, fWide = 1.
    out.extend_from_slice(&20u32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&1u32.to_le_bytes());
    for p in paths {
        for unit in p.to_string_lossy().encode_utf16() {
            out.extend_from_slice(&unit.to_le_bytes());
        }
        out.extend_from_slice(&0u16.to_le_bytes());
    }
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

/// Encodes a Win32 `FILEGROUPDESCRIPTORW` payload (`cItems: u32` + 592-byte `FILEDESCRIPTORW` rows).
///
/// Each tuple is `(relative_path, size, mtime_unix, is_dir)`.
pub fn build_file_group_descriptor_w(items: &[(&str, u64, Option<i64>, bool)]) -> Vec<u8> {
    const FD_ATTRIBUTES: u32 = 0x0004;
    const FD_WRITESTIME: u32 = 0x0020;
    const FD_FILESIZE: u32 = 0x0040;
    const FD_PROGRESSUI: u32 = 0x4000;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0010;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x0080;
    const RECORD_SIZE: usize = 592;
    const FILENAME_OFFSET: usize = 72;
    const MAX_FILENAME_UTF16: usize = 260;

    let count = u32::try_from(items.len()).unwrap_or(u32::MAX);
    let mut out = Vec::with_capacity(4 + items.len() * RECORD_SIZE);
    out.extend_from_slice(&count.to_le_bytes());

    for &(rel_path, size, mtime_unix, is_dir) in items {
        let mut rec = [0u8; RECORD_SIZE];
        let mut flags = FD_ATTRIBUTES | FD_PROGRESSUI;
        let attrs = if is_dir {
            FILE_ATTRIBUTE_DIRECTORY
        } else {
            flags |= FD_FILESIZE;
            FILE_ATTRIBUTE_NORMAL
        };
        if let Some(unix) = mtime_unix {
            flags |= FD_WRITESTIME;
            let ft = if unix >= 0 {
                WINDOWS_EPOCH_DIFF_100NS
                    .saturating_add(unix.unsigned_abs().saturating_mul(10_000_000))
            } else {
                WINDOWS_EPOCH_DIFF_100NS
                    .saturating_sub(unix.unsigned_abs().saturating_mul(10_000_000))
            };
            let lo = u32::try_from(ft & 0xFFFF_FFFF).unwrap_or(0);
            let hi = u32::try_from(ft >> 32).unwrap_or(0);
            if let Some(s) = rec.get_mut(56..60) {
                s.copy_from_slice(&lo.to_le_bytes());
            }
            if let Some(s) = rec.get_mut(60..64) {
                s.copy_from_slice(&hi.to_le_bytes());
            }
        }
        if let Some(s) = rec.get_mut(0..4) {
            s.copy_from_slice(&flags.to_le_bytes());
        }
        if let Some(s) = rec.get_mut(4..8) {
            s.copy_from_slice(&attrs.to_le_bytes());
        }
        if !is_dir {
            let size_hi = u32::try_from(size >> 32).unwrap_or(0);
            let size_lo = u32::try_from(size & 0xFFFF_FFFF).unwrap_or(0);
            if let Some(s) = rec.get_mut(64..68) {
                s.copy_from_slice(&size_hi.to_le_bytes());
            }
            if let Some(s) = rec.get_mut(68..72) {
                s.copy_from_slice(&size_lo.to_le_bytes());
            }
        }
        let safe_rel = sanitize_win_rel_path(rel_path);
        for (i, unit) in safe_rel
            .encode_utf16()
            .take(MAX_FILENAME_UTF16 - 1)
            .enumerate()
        {
            let off = FILENAME_OFFSET + i * 2;
            if let Some(s) = rec.get_mut(off..off + 2) {
                s.copy_from_slice(&unit.to_le_bytes());
            }
        }
        out.extend_from_slice(&rec);
    }
    out
}

fn sanitize_win_rel_path(raw: &str) -> String {
    let mut parts = Vec::new();
    for seg in raw.split(['/', '\\']) {
        if seg.is_empty() || seg == "." || seg == ".." || seg.contains(':') {
            continue;
        }
        parts.push(seg);
    }
    parts.join("\\")
}
