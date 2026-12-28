//! WIM lookup table indexing, recursive `DIRENTRY` walker, and streaming chunked resource reader.

use std::collections::{HashMap, HashSet};
use std::io::Write;

use rsrar_core::{CancelToken, CoreError, StorageBackend};

use super::header::{
    WimHeaderInfo, WimResHdrShort, decode_utf16le_lossy, filetime_to_unix_ns, read_le_u16,
    read_le_u32, read_le_u64,
};
use super::lzx::decompress_lzx_chunk;
use super::xpress::decompress_xpress_chunk;
use super::{WIM_FLAG_COMPRESSION, WIM_FLAG_LZMS, WIM_FLAG_LZX, WIM_FLAG_XPRESS};

const MAX_WIM_ENTRIES: usize = 2_000_000;
const MAX_WIM_CHUNK_TABLE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone)]
pub(super) enum WimEntrySource {
    Resource { res: WimResHdrShort },
    XmlManifest(Vec<u8>),
    HeaderFallback(Vec<u8>),
}

#[derive(Debug, Clone)]
pub(super) struct WimScannedEntry {
    pub(super) path: String,
    pub(super) is_dir: bool,
    pub(super) size: u64,
    pub(super) mtime_unix_ns: Option<i128>,
    pub(super) ctime_unix_ns: Option<i128>,
    pub(super) win_attrs: u32,
    pub(super) source: WimEntrySource,
}

pub(super) fn index_wim_entries(
    backend: &dyn StorageBackend,
    header: &WimHeaderInfo,
) -> Result<Vec<WimScannedEntry>, CoreError> {
    let mut entries = Vec::new();
    let mut sha1_map: HashMap<[u8; 20], WimResHdrShort> = HashMap::new();
    let mut metadata_resources: Vec<WimResHdrShort> = Vec::new();

    if !header.offset_table.is_empty() {
        let tbl_bytes = read_wim_resource(
            backend,
            &header.offset_table,
            header.flags,
            header.compression_size,
        )?;
        for chunk in tbl_bytes.as_chunks::<50>().0 {
            if let Ok(res) = WimResHdrShort::parse(chunk.get(0..24).unwrap_or(&[]))
                && let Some(sha_slice) = chunk.get(30..50)
                && let Ok(sha1) = <[u8; 20]>::try_from(sha_slice)
            {
                if (res.flags & 0x02) != 0 {
                    metadata_resources.push(res);
                } else {
                    sha1_map.insert(sha1, res);
                }
            }
        }
    }

    if metadata_resources.is_empty() && !header.boot_metadata.is_empty() {
        metadata_resources.push(header.boot_metadata);
    }

    for (img_idx, meta_res) in metadata_resources.iter().enumerate() {
        let meta_bytes =
            read_wim_resource(backend, meta_res, header.flags, header.compression_size)?;
        let prefix = if metadata_resources.len() > 1 {
            format!("image_{}/", img_idx + 1)
        } else {
            String::new()
        };
        parse_wim_metadata_resource(&meta_bytes, &sha1_map, &prefix, &mut entries)?;
    }

    // Surface UTF-16LE XML manifest if present.
    if !header.xml_data.is_empty() {
        let raw_xml = read_wim_resource(
            backend,
            &header.xml_data,
            header.flags,
            header.compression_size,
        )?;
        let decoded = decode_utf16le_lossy(&raw_xml);
        let xml_bytes = decoded.into_bytes();
        let len = xml_bytes.len() as u64;
        entries.push(WimScannedEntry {
            path: "wim_manifest.xml".to_owned(),
            is_dir: false,
            size: len,
            mtime_unix_ns: None,
            ctime_unix_ns: None,
            win_attrs: 0x20,
            source: WimEntrySource::XmlManifest(xml_bytes),
        });
    }

    // Backwards-compatible summary item only for header-only test WIM buffers with no resources.
    if entries.is_empty()
        && header.offset_table.is_empty()
        && header.boot_metadata.is_empty()
        && header.xml_data.is_empty()
    {
        let info = format!(
            "WIM v{:#x}\nflags={:#x}\ncompression_size={}\nimages={}\n",
            header.version, header.flags, header.compression_size, header.image_count
        )
        .into_bytes();
        let len = info.len() as u64;
        entries.push(WimScannedEntry {
            path: format!("wim_image_info_v{}.txt", header.version),
            is_dir: false,
            size: len,
            mtime_unix_ns: None,
            ctime_unix_ns: None,
            win_attrs: 0x20,
            source: WimEntrySource::HeaderFallback(info),
        });
    }

    Ok(entries)
}

fn parse_wim_metadata_resource(
    meta: &[u8],
    sha1_map: &HashMap<[u8; 20], WimResHdrShort>,
    prefix: &str,
    out: &mut Vec<WimScannedEntry>,
) -> Result<(), CoreError> {
    let Ok(sec_total) = read_le_u32(meta, 0) else {
        return Ok(());
    };
    let root_off = if sec_total == 0 {
        8
    } else {
        (sec_total as usize).saturating_add(7) & !7
    };
    let mut visited_subdirs = HashSet::new();
    parse_direntry_siblings(
        meta,
        root_off,
        prefix,
        sha1_map,
        out,
        0,
        &mut visited_subdirs,
    )
}

fn push_wim_entry(out: &mut Vec<WimScannedEntry>, entry: WimScannedEntry) -> Result<(), CoreError> {
    if out.len() >= MAX_WIM_ENTRIES {
        return Err(CoreError::CorruptData(
            "WIM entry count exceeds 2,000,000 limit".to_owned(),
        ));
    }
    out.push(entry);
    Ok(())
}

fn parse_direntry_siblings(
    meta: &[u8],
    mut off: usize,
    parent_path: &str,
    sha1_map: &HashMap<[u8; 20], WimResHdrShort>,
    out: &mut Vec<WimScannedEntry>,
    depth: usize,
    visited_subdirs: &mut HashSet<usize>,
) -> Result<(), CoreError> {
    if depth > 64 {
        return Err(CoreError::CorruptData(
            "WIM directory recursion depth exceeds 64".to_owned(),
        ));
    }
    if !visited_subdirs.insert(off) {
        return Err(CoreError::CorruptData(
            "cyclic or shared WIM directory offset".to_owned(),
        ));
    }
    while let Ok(length) = read_le_u64(meta, off) {
        if length == 0 {
            break;
        }
        let Ok(len_usize) = usize::try_from(length) else {
            break;
        };
        if len_usize < 102 || off.saturating_add(len_usize) > meta.len() {
            break;
        }
        let attrs = read_le_u32(meta, off + 8).unwrap_or(0);
        let subdir_off = read_le_u64(meta, off + 16).unwrap_or(0);
        let creation_ft = read_le_u64(meta, off + 40).unwrap_or(0);
        let write_ft = read_le_u64(meta, off + 56).unwrap_or(0);
        let sha1 = meta
            .get(off + 64..off + 84)
            .and_then(|s| <[u8; 20]>::try_from(s).ok())
            .unwrap_or([0u8; 20]);
        let w_streams = read_le_u16(meta, off + 96).unwrap_or(0);
        // Offset 98..100 is wShortNameLength (8.3 DOS name); offset 100..102 is wFileNameLength.
        let name_len = usize::from(read_le_u16(meta, off + 100).unwrap_or(0));
        let name_slice = meta.get(off + 102..off + 102 + name_len).unwrap_or(&[]);
        let name = decode_utf16le_lossy(name_slice)
            .trim_end_matches('\0')
            .to_owned();
        let is_dir = (attrs & 0x10) != 0;
        let mtime_unix_ns = filetime_to_unix_ns(write_ft);
        let ctime_unix_ns = filetime_to_unix_ns(creation_ft);

        let full_path = if name.is_empty() {
            parent_path.trim_end_matches('/').to_owned()
        } else if parent_path.is_empty() {
            name.clone()
        } else {
            format!("{parent_path}{name}")
        };

        if is_dir {
            if !full_path.is_empty() {
                push_wim_entry(
                    out,
                    WimScannedEntry {
                        path: full_path.clone(),
                        is_dir: true,
                        size: 0,
                        mtime_unix_ns,
                        ctime_unix_ns,
                        win_attrs: attrs,
                        source: WimEntrySource::HeaderFallback(Vec::new()),
                    },
                )?;
            }
            if subdir_off > 0
                && let Ok(sub) = usize::try_from(subdir_off)
            {
                let next_parent = if full_path.is_empty() {
                    String::new()
                } else {
                    format!("{full_path}/")
                };
                parse_direntry_siblings(
                    meta,
                    sub,
                    &next_parent,
                    sha1_map,
                    out,
                    depth + 1,
                    visited_subdirs,
                )?;
            }
        } else if !full_path.is_empty() {
            if sha1 == [0u8; 20] {
                // Empty 0-byte WIM files have an all-zero SHA-1 and no lookup-table entry.
                push_wim_entry(
                    out,
                    WimScannedEntry {
                        path: full_path,
                        is_dir: false,
                        size: 0,
                        mtime_unix_ns,
                        ctime_unix_ns,
                        win_attrs: attrs,
                        source: WimEntrySource::HeaderFallback(Vec::new()),
                    },
                )?;
            } else if let Some(&res) = sha1_map.get(&sha1) {
                push_wim_entry(
                    out,
                    WimScannedEntry {
                        path: full_path,
                        is_dir: false,
                        size: res.original_size,
                        mtime_unix_ns,
                        ctime_unix_ns,
                        win_attrs: attrs,
                        source: WimEntrySource::Resource { res },
                    },
                )?;
            }
        }

        off = off.saturating_add(len_usize);
        // Skip any attached alternate data stream (STREAMENTRY) records.
        for _ in 0..w_streams {
            let Ok(s_len) = read_le_u64(meta, off) else {
                break;
            };
            let Ok(s_usize) = usize::try_from(s_len) else {
                break;
            };
            if s_usize == 0 || off.saturating_add(s_usize) > meta.len() {
                break;
            }
            off = off.saturating_add(s_usize);
        }
    }
    Ok(())
}

/// Streams a WIM resource chunk-by-chunk directly into `writer` with `O(chunk_size)` memory.
pub(super) fn stream_wim_resource(
    backend: &dyn StorageBackend,
    res: &WimResHdrShort,
    header_flags: u32,
    chunk_size: u32,
    writer: &mut dyn Write,
    cancel: &CancelToken,
) -> Result<u64, CoreError> {
    if res.original_size == 0 {
        return Ok(0);
    }
    if res
        .offset
        .checked_add(res.size_in_wim)
        .is_none_or(|end| end > backend.len())
    {
        return Err(CoreError::CorruptData(
            "WIM resource extends past end of archive".to_owned(),
        ));
    }

    if !res.is_compressed() || (header_flags & WIM_FLAG_COMPRESSION) == 0 {
        let total_to_read = res.original_size.min(res.size_in_wim);
        let mut buf = vec![0u8; 64 * 1024];
        let mut written = 0u64;
        while written < total_to_read {
            cancel.check_or_wait()?;
            let rem = total_to_read - written;
            let take = usize::try_from(rem).unwrap_or(buf.len()).min(buf.len());
            let Some(slice) = buf.get_mut(..take) else {
                break;
            };
            backend.read_exact_at(res.offset.saturating_add(written), slice)?;
            writer.write_all(slice)?;
            written = written.saturating_add(slice.len() as u64);
        }
        return Ok(written);
    }

    let cs = u64::from(chunk_size.max(1024));
    let cs_usize = usize::try_from(cs)
        .map_err(|_| CoreError::CorruptData("WIM chunk size overflow".to_owned()))?;
    let num_chunks_u64 = res.original_size.div_ceil(cs);
    let num_chunks = usize::try_from(num_chunks_u64)
        .map_err(|_| CoreError::CorruptData("WIM chunk count overflow".to_owned()))?;
    let wide_offsets = res.original_size >= (1u64 << 32);
    let entry_bytes: usize = if wide_offsets { 8 } else { 4 };
    let table_len = num_chunks
        .saturating_sub(1)
        .checked_mul(entry_bytes)
        .ok_or_else(|| CoreError::CorruptData("WIM chunk offset table overflow".to_owned()))?;
    if table_len > MAX_WIM_CHUNK_TABLE_BYTES || (table_len as u64) > res.size_in_wim {
        return Err(CoreError::CorruptData(
            "truncated or oversized WIM chunk offset table".to_owned(),
        ));
    }

    let mut table_buf = vec![0u8; table_len];
    if table_len > 0 {
        backend.read_exact_at(res.offset, &mut table_buf)?;
    }
    let payload_base = res.offset.saturating_add(table_len as u64);
    let payload_len = res.size_in_wim.saturating_sub(table_len as u64);

    let mut offsets = Vec::with_capacity(num_chunks + 1);
    offsets.push(0u64);
    for i in 0..num_chunks.saturating_sub(1) {
        let pos = i * entry_bytes;
        let v = if wide_offsets {
            read_le_u64(&table_buf, pos)?
        } else {
            u64::from(read_le_u32(&table_buf, pos)?)
        };
        offsets.push(v);
    }
    offsets.push(payload_len);

    let mut comp_buf = Vec::new();
    let mut decomp_buf = Vec::with_capacity(cs_usize);
    let mut written = 0u64;
    for i in 0..num_chunks {
        cancel.check_or_wait()?;
        let start = offsets.get(i).copied().unwrap_or(0);
        let end = offsets.get(i + 1).copied().unwrap_or(payload_len);
        if end < start || end > payload_len {
            return Err(CoreError::CorruptData("invalid WIM chunk slice".to_owned()));
        }
        let chunk_len = usize::try_from(end - start)
            .map_err(|_| CoreError::CorruptData("WIM compressed chunk too large".to_owned()))?;
        let expected_u64 = cs.min(res.original_size.saturating_sub(written));
        let expected = usize::try_from(expected_u64).unwrap_or(cs_usize);
        if chunk_len > expected.saturating_mul(2).saturating_add(1024 * 1024) {
            return Err(CoreError::CorruptData(
                "WIM compressed chunk exceeds sane upper bound".to_owned(),
            ));
        }

        comp_buf.resize(chunk_len, 0);
        if chunk_len > 0 {
            backend.read_exact_at(payload_base.saturating_add(start), &mut comp_buf)?;
        }

        if chunk_len == expected {
            writer.write_all(&comp_buf)?;
            written = written.saturating_add(comp_buf.len() as u64);
        } else {
            decomp_buf.clear();
            if (header_flags & WIM_FLAG_XPRESS) != 0 {
                decompress_xpress_chunk(&comp_buf, expected, &mut decomp_buf)?;
            } else if (header_flags & WIM_FLAG_LZX) != 0 {
                decompress_lzx_chunk(&comp_buf, expected, &mut decomp_buf)?;
            } else if (header_flags & WIM_FLAG_LZMS) != 0 {
                return Err(CoreError::ExternalEngineMissing(
                    "solid LZMS WIM/ESD chunk requires external `7zz`".to_owned(),
                ));
            } else {
                return Err(CoreError::CorruptData(
                    "compressed WIM chunk with unknown codec flag".to_owned(),
                ));
            }
            writer.write_all(&decomp_buf)?;
            written = written.saturating_add(decomp_buf.len() as u64);
        }
    }
    Ok(written)
}

/// Reads and optionally decompresses a WIM resource into memory according to header flags and chunk table.
pub fn read_wim_resource(
    backend: &dyn StorageBackend,
    res: &WimResHdrShort,
    header_flags: u32,
    chunk_size: u32,
) -> Result<Vec<u8>, CoreError> {
    if res.original_size == 0 {
        return Ok(Vec::new());
    }
    let size_in_wim = usize::try_from(res.size_in_wim)
        .map_err(|_| CoreError::CorruptData("WIM resource too large".to_owned()))?;
    let orig_size = usize::try_from(res.original_size)
        .map_err(|_| CoreError::CorruptData("WIM original size too large".to_owned()))?;
    if orig_size > 512 * 1024 * 1024 || size_in_wim > 512 * 1024 * 1024 {
        return Err(CoreError::Unsupported(
            "WIM resource exceeds 512 MiB pure-Rust limit".to_owned(),
        ));
    }
    let mut out = Vec::with_capacity(orig_size);
    let cancel = CancelToken::new();
    stream_wim_resource(backend, res, header_flags, chunk_size, &mut out, &cancel)?;
    Ok(out)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    fn build_direntry(len: u64, attrs: u32, subdir_off: u64, name_ascii: &str) -> Vec<u8> {
        let mut entry = vec![0u8; usize::try_from(len).unwrap()];
        entry[0..8].copy_from_slice(&len.to_le_bytes());
        entry[8..12].copy_from_slice(&attrs.to_le_bytes());
        entry[16..24].copy_from_slice(&subdir_off.to_le_bytes());
        let name_utf16: Vec<u8> = name_ascii
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        let name_len = u16::try_from(name_utf16.len()).unwrap();
        entry[100..102].copy_from_slice(&name_len.to_le_bytes());
        entry[102..102 + name_utf16.len()].copy_from_slice(&name_utf16);
        entry
    }

    #[test]
    fn rejects_cyclic_or_shared_wim_subdir_offsets() {
        // Security block total = 0 => root_off = 8.
        let mut meta = vec![0u8; 8];
        // Two sibling directories both pointing to shared child offset 256 (DAG bomb),
        // and a cyclic directory pointing back to root_off = 8.
        let d1 = build_direntry(120, 0x10, 8, "loop");
        meta.extend_from_slice(&d1);
        meta.extend_from_slice(&0u64.to_le_bytes());

        let sha1_map = HashMap::new();
        let mut out = Vec::new();
        let err = parse_wim_metadata_resource(&meta, &sha1_map, "", &mut out).unwrap_err();
        assert!(matches!(err, CoreError::CorruptData(_)));

        // Shared DAG offset between two siblings at root_off = 8.
        let child_off = 8u64 + 120 + 120 + 8;
        let mut dag = vec![0u8; 8];
        dag.extend_from_slice(&build_direntry(120, 0x10, child_off, "a"));
        dag.extend_from_slice(&build_direntry(120, 0x10, child_off, "b"));
        dag.extend_from_slice(&0u64.to_le_bytes());
        dag.extend_from_slice(&build_direntry(120, 0x10, 0, "shared"));
        dag.extend_from_slice(&0u64.to_le_bytes());

        let mut dag_out = Vec::new();
        let err2 = parse_wim_metadata_resource(&dag, &sha1_map, "", &mut dag_out).unwrap_err();
        assert!(matches!(err2, CoreError::CorruptData(_)));
    }
}
