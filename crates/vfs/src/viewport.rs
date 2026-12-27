//! Binary `"RSRV"` (`0x52535256`) viewport serializer matching the Tauri v2 IPC spec (ADR 0002).

use std::collections::HashSet;

use crate::arena::{ArchiveIndex, FLAG_DIR, NONE_NODE};

/// Wire magic bytes (`"RSRV"` Little-Endian).
pub const RSRV_MAGIC: u32 = 0x5253_5256;

/// Header byte length.
pub const RSRV_HEADER_LEN: usize = 24;

/// Fixed per-row descriptor length before variable UTF-8 name bytes.
pub const RSRV_ROW_FIXED_LEN: usize = 52;

/// Computes `(total_uncompressed, total_compressed)` for `view_ids` without double-counting
/// a directory whose descendants also appear in `view_ids` (e.g. archive-wide search hits).
pub fn compute_view_totals(index: &ArchiveIndex, view_ids: &[u32]) -> (u64, u64) {
    let dir_ids: HashSet<u32> = view_ids
        .iter()
        .copied()
        .filter(|&id| {
            index
                .nodes
                .get(id as usize)
                .is_some_and(|n| (n.flags & FLAG_DIR) != 0)
        })
        .collect();

    let mut excluded_dirs: HashSet<u32> = HashSet::new();
    if !dir_ids.is_empty() {
        for &id in view_ids {
            let mut cur = index
                .nodes
                .get(id as usize)
                .map_or(NONE_NODE, |n| n.parent_idx);
            let mut guard = 0usize;
            while cur != 0 && cur != NONE_NODE && guard < 256 {
                if dir_ids.contains(&cur) {
                    excluded_dirs.insert(cur);
                }
                cur = index
                    .nodes
                    .get(cur as usize)
                    .map_or(NONE_NODE, |n| n.parent_idx);
                guard += 1;
            }
        }
    }

    let mut total_uncompressed = 0u64;
    let mut total_compressed = 0u64;
    for &id in view_ids {
        if excluded_dirs.contains(&id) {
            continue;
        }
        if let Some(node) = index.nodes.get(id as usize) {
            total_uncompressed = total_uncompressed.saturating_add(node.uncompressed_size);
            total_compressed = total_compressed.saturating_add(node.compressed_size);
        }
    }
    (total_uncompressed, total_compressed)
}

/// Encodes a slice of `view_ids[offset .. offset + limit]` into a compact Little-Endian `"RSRV"` packet.
///
/// Format:
/// - `[0..4]`   `u32` magic = `0x52535256`
/// - `[4..8]`   `u32` `total_filtered_rows`
/// - `[8..16]`  `u64` `total_uncompressed_bytes_in_view`
/// - `[16..24]` `u64` `total_compressed_bytes_in_view`
/// - Repeated row records (`52 + name_utf8_len` bytes each):
///   `[0..4] node_id`, `[4..6] flags`, `[6..8] method_code`, `[8..16] uncompressed_size`,
///   `[16..24] compressed_size`, `[24..32] mtime_unix`, `[32..40] ctime_unix`,
///   `[40..44] crc32`, `[44..48] child_count`, `[48..50] mode_short`, `[50..52] name_len`
pub fn encode_viewport_packet(
    index: &ArchiveIndex,
    view_ids: &[u32],
    offset: usize,
    limit: usize,
) -> Vec<u8> {
    let (total_uncompressed, total_compressed) = compute_view_totals(index, view_ids);
    encode_viewport_packet_with_totals(
        index,
        view_ids,
        offset,
        limit,
        total_uncompressed,
        total_compressed,
    )
}

/// Encodes a slice of `view_ids[offset .. offset + limit]` using precomputed totals (`O(limit)`).
pub fn encode_viewport_packet_with_totals(
    index: &ArchiveIndex,
    view_ids: &[u32],
    offset: usize,
    limit: usize,
    total_uncompressed: u64,
    total_compressed: u64,
) -> Vec<u8> {
    let end = offset.saturating_add(limit).min(view_ids.len());
    let slice = view_ids.get(offset..end).unwrap_or(&[]);

    let mut buf = Vec::with_capacity(RSRV_HEADER_LEN + slice.len() * (RSRV_ROW_FIXED_LEN + 32));
    buf.extend_from_slice(&RSRV_MAGIC.to_le_bytes());
    buf.extend_from_slice(&(u32::try_from(view_ids.len()).unwrap_or(u32::MAX)).to_le_bytes());
    buf.extend_from_slice(&total_uncompressed.to_le_bytes());
    buf.extend_from_slice(&total_compressed.to_le_bytes());

    for &node_id in slice {
        let Some(node) = index.nodes.get(node_id as usize) else {
            continue;
        };
        let method = index
            .method_codes
            .get(node_id as usize)
            .copied()
            .unwrap_or(0);
        let mode = index
            .mode_shorts
            .get(node_id as usize)
            .copied()
            .unwrap_or(0);
        let ctime = index.ctime_unix.get(node_id as usize).copied().unwrap_or(0);
        let child_count = index.dir_child_counts.get(&node_id).copied().unwrap_or(0);
        let decoded = index.decoded_name(node_id);
        let name_bytes = decoded.as_bytes();
        let name_len =
            u16::try_from(name_bytes.len().min(usize::from(u16::MAX))).unwrap_or(u16::MAX);

        buf.extend_from_slice(&node_id.to_le_bytes());
        buf.extend_from_slice(&node.flags.to_le_bytes());
        buf.extend_from_slice(&method.to_le_bytes());
        buf.extend_from_slice(&node.uncompressed_size.to_le_bytes());
        buf.extend_from_slice(&node.compressed_size.to_le_bytes());
        buf.extend_from_slice(&node.mtime_unix.to_le_bytes());
        buf.extend_from_slice(&ctime.to_le_bytes());
        buf.extend_from_slice(&node.crc32.to_le_bytes());
        buf.extend_from_slice(&child_count.to_le_bytes());
        buf.extend_from_slice(&mode.to_le_bytes());
        buf.extend_from_slice(&name_len.to_le_bytes());
        if let Some(s) = name_bytes.get(..usize::from(name_len)) {
            buf.extend_from_slice(s);
        }
    }

    buf
}

/// Decoded viewport row (used for tests and diagnostics).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedViewportRow {
    pub node_id: u32,
    pub flags: u16,
    pub method_code: u16,
    pub uncompressed_size: u64,
    pub compressed_size: u64,
    pub mtime_unix: i64,
    pub ctime_unix: i64,
    pub crc32: u32,
    pub child_count: u32,
    pub mode_short: u16,
    pub name: String,
}

/// Decoded `"RSRV"` viewport frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedViewportPacket {
    pub total_filtered_rows: u32,
    pub total_uncompressed_bytes: u64,
    pub total_compressed_bytes: u64,
    pub rows: Vec<DecodedViewportRow>,
}

fn read_u16_le(slice: &[u8], off: usize) -> Option<u16> {
    let bytes: [u8; 2] = slice.get(off..off + 2)?.try_into().ok()?;
    Some(u16::from_le_bytes(bytes))
}

fn read_u32_le(slice: &[u8], off: usize) -> Option<u32> {
    let bytes: [u8; 4] = slice.get(off..off + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(bytes))
}

fn read_u64_le(slice: &[u8], off: usize) -> Option<u64> {
    let bytes: [u8; 8] = slice.get(off..off + 8)?.try_into().ok()?;
    Some(u64::from_le_bytes(bytes))
}

fn read_i64_le(slice: &[u8], off: usize) -> Option<i64> {
    let bytes: [u8; 8] = slice.get(off..off + 8)?.try_into().ok()?;
    Some(i64::from_le_bytes(bytes))
}

/// Parses an `"RSRV"` binary packet back into structured rows.
pub fn decode_viewport_packet(data: &[u8]) -> Option<DecodedViewportPacket> {
    let hdr = data.get(..RSRV_HEADER_LEN)?;
    if read_u32_le(hdr, 0)? != RSRV_MAGIC {
        return None;
    }
    let total_filtered_rows = read_u32_le(hdr, 4)?;
    let total_uncompressed_bytes = read_u64_le(hdr, 8)?;
    let total_compressed_bytes = read_u64_le(hdr, 16)?;

    let mut pos = RSRV_HEADER_LEN;
    let mut rows = Vec::new();
    while let Some(r) = data.get(pos..pos + RSRV_ROW_FIXED_LEN) {
        let name_len = read_u16_le(r, 50)? as usize;
        let name_start = pos + RSRV_ROW_FIXED_LEN;
        let name_bytes = data.get(name_start..name_start + name_len)?;
        rows.push(DecodedViewportRow {
            node_id: read_u32_le(r, 0)?,
            flags: read_u16_le(r, 4)?,
            method_code: read_u16_le(r, 6)?,
            uncompressed_size: read_u64_le(r, 8)?,
            compressed_size: read_u64_le(r, 16)?,
            mtime_unix: read_i64_le(r, 24)?,
            ctime_unix: read_i64_le(r, 32)?,
            crc32: read_u32_le(r, 40)?,
            child_count: read_u32_le(r, 44)?,
            mode_short: read_u16_le(r, 48)?,
            name: String::from_utf8_lossy(name_bytes).into_owned(),
        });
        pos = name_start + name_len;
    }

    Some(DecodedViewportPacket {
        total_filtered_rows,
        total_uncompressed_bytes,
        total_compressed_bytes,
        rows,
    })
}
