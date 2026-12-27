//! WIM lookup table indexing, recursive `DIRENTRY` walker, and chunked resource reader.

use std::collections::HashMap;

use rsrar_core::{CoreError, StorageBackend};

use super::header::{
    WimHeaderInfo, WimResHdrShort, decode_utf16le_lossy, filetime_to_unix_ns, read_le_u16,
    read_le_u32, read_le_u64,
};
use super::lzx::decompress_lzx_chunk;
use super::xpress::decompress_xpress_chunk;
use super::{WIM_FLAG_COMPRESSION, WIM_FLAG_LZMS, WIM_FLAG_LZX, WIM_FLAG_XPRESS};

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
) -> Vec<WimScannedEntry> {
    let mut entries = Vec::new();
    let mut sha1_map: HashMap<[u8; 20], WimResHdrShort> = HashMap::new();
    let mut metadata_resources: Vec<WimResHdrShort> = Vec::new();

    if !header.offset_table.is_empty()
        && let Ok(tbl_bytes) = read_wim_resource(
            backend,
            &header.offset_table,
            header.flags,
            header.compression_size,
        )
    {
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
        if let Ok(meta_bytes) =
            read_wim_resource(backend, meta_res, header.flags, header.compression_size)
        {
            let prefix = if metadata_resources.len() > 1 {
                format!("image_{}/", img_idx + 1)
            } else {
                String::new()
            };
            parse_wim_metadata_resource(&meta_bytes, &sha1_map, &prefix, &mut entries);
        }
    }

    // Surface UTF-16LE XML manifest if present.
    if !header.xml_data.is_empty()
        && let Ok(raw_xml) = read_wim_resource(
            backend,
            &header.xml_data,
            header.flags,
            header.compression_size,
        )
    {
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

    // Backwards-compatible summary item for header-only test WIM buffers.
    if entries.is_empty() {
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

    entries
}

fn parse_wim_metadata_resource(
    meta: &[u8],
    sha1_map: &HashMap<[u8; 20], WimResHdrShort>,
    prefix: &str,
    out: &mut Vec<WimScannedEntry>,
) {
    let Ok(sec_total) = read_le_u32(meta, 0) else {
        return;
    };
    let root_off = if sec_total == 0 {
        8
    } else {
        (sec_total as usize).saturating_add(7) & !7
    };
    parse_direntry_siblings(meta, root_off, prefix, sha1_map, out, 0);
}

fn parse_direntry_siblings(
    meta: &[u8],
    mut off: usize,
    parent_path: &str,
    sha1_map: &HashMap<[u8; 20], WimResHdrShort>,
    out: &mut Vec<WimScannedEntry>,
    depth: usize,
) {
    if depth > 64 {
        return;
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
                out.push(WimScannedEntry {
                    path: full_path.clone(),
                    is_dir: true,
                    size: 0,
                    mtime_unix_ns,
                    ctime_unix_ns,
                    win_attrs: attrs,
                    source: WimEntrySource::HeaderFallback(Vec::new()),
                });
            }
            if subdir_off > 0
                && let Ok(sub) = usize::try_from(subdir_off)
            {
                let next_parent = if full_path.is_empty() {
                    String::new()
                } else {
                    format!("{full_path}/")
                };
                parse_direntry_siblings(meta, sub, &next_parent, sha1_map, out, depth + 1);
            }
        } else if !full_path.is_empty() {
            if sha1 == [0u8; 20] {
                // Empty 0-byte WIM files have an all-zero SHA-1 and no lookup-table entry.
                out.push(WimScannedEntry {
                    path: full_path,
                    is_dir: false,
                    size: 0,
                    mtime_unix_ns,
                    ctime_unix_ns,
                    win_attrs: attrs,
                    source: WimEntrySource::HeaderFallback(Vec::new()),
                });
            } else if let Some(&res) = sha1_map.get(&sha1) {
                out.push(WimScannedEntry {
                    path: full_path,
                    is_dir: false,
                    size: res.original_size,
                    mtime_unix_ns,
                    ctime_unix_ns,
                    win_attrs: attrs,
                    source: WimEntrySource::Resource { res },
                });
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
}

/// Reads and optionally decompresses a WIM resource according to header flags and chunk table.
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
    if res
        .offset
        .checked_add(res.size_in_wim)
        .is_none_or(|end| end > backend.len())
    {
        return Err(CoreError::CorruptData(
            "WIM resource extends past end of archive".to_owned(),
        ));
    }

    let mut raw = vec![0u8; size_in_wim];
    backend.read_exact_at(res.offset, &mut raw)?;

    if !res.is_compressed() || (header_flags & WIM_FLAG_COMPRESSION) == 0 {
        raw.truncate(orig_size.min(raw.len()));
        return Ok(raw);
    }

    let cs = (chunk_size.max(1024)) as usize;
    let num_chunks = orig_size.div_ceil(cs);
    let wide_offsets = res.original_size >= (1u64 << 32);
    let entry_bytes = if wide_offsets { 8 } else { 4 };
    let table_len = num_chunks.saturating_sub(1).saturating_mul(entry_bytes);
    if raw.len() < table_len {
        return Err(CoreError::CorruptData(
            "truncated WIM chunk offset table".to_owned(),
        ));
    }

    let mut offsets = Vec::with_capacity(num_chunks + 1);
    offsets.push(0usize);
    for i in 0..num_chunks.saturating_sub(1) {
        let pos = i * entry_bytes;
        let v = if wide_offsets {
            usize::try_from(read_le_u64(&raw, pos)?).unwrap_or(usize::MAX)
        } else {
            read_le_u32(&raw, pos)? as usize
        };
        offsets.push(v);
    }
    offsets.push(raw.len().saturating_sub(table_len));

    let payload = raw.get(table_len..).unwrap_or(&[]);
    let mut out = Vec::with_capacity(orig_size);
    for i in 0..num_chunks {
        let start = offsets.get(i).copied().unwrap_or(0);
        let end = offsets.get(i + 1).copied().unwrap_or(payload.len());
        let expected = cs.min(orig_size.saturating_sub(out.len()));
        let chunk = payload
            .get(start..end)
            .ok_or_else(|| CoreError::CorruptData("invalid WIM chunk slice".to_owned()))?;
        if chunk.len() == expected {
            out.extend_from_slice(chunk);
        } else if (header_flags & WIM_FLAG_XPRESS) != 0 {
            decompress_xpress_chunk(chunk, expected, &mut out)?;
        } else if (header_flags & WIM_FLAG_LZX) != 0 {
            decompress_lzx_chunk(chunk, expected, &mut out)?;
        } else if (header_flags & WIM_FLAG_LZMS) != 0 {
            return Err(CoreError::ExternalEngineMissing(
                "solid LZMS WIM/ESD chunk requires external `7zz`".to_owned(),
            ));
        } else {
            return Err(CoreError::CorruptData(
                "compressed WIM chunk with unknown codec flag".to_owned(),
            ));
        }
    }
    Ok(out)
}
