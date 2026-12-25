//! WIM header, `RESHDR_DISK_SHORT`, lookup table descriptor, and LE/UTF-16LE helpers.

use rsrar_core::{CompressionMethod, CoreError};
use winnow::Parser;
use winnow::token::literal;

use super::{RES_FLAG_COMPRESSED, WIM_FLAG_LZMS, WIM_FLAG_LZX, WIM_FLAG_XPRESS};

/// 24-byte `RESHDR_DISK_SHORT` descriptor inside WIM headers and lookup tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WimResHdrShort {
    pub size_in_wim: u64,
    pub flags: u8,
    pub offset: u64,
    pub original_size: u64,
}

impl WimResHdrShort {
    /// Parses a 24-byte little-endian `RESHDR_DISK_SHORT`.
    pub fn parse(bytes: &[u8]) -> Result<Self, CoreError> {
        let sf = read_le_u64(bytes, 0)?;
        let size_in_wim = sf & 0x00FF_FFFF_FFFF_FFFF;
        let flags = u8::try_from(sf >> 56).unwrap_or(0);
        let offset = read_le_u64(bytes, 8)?;
        let original_size = read_le_u64(bytes, 16)?;
        Ok(Self {
            size_in_wim,
            flags,
            offset,
            original_size,
        })
    }

    /// Serializes a 24-byte `RESHDR_DISK_SHORT` (used by format tests).
    pub fn encode(&self) -> [u8; 24] {
        let mut out = [0u8; 24];
        let sf = (self.size_in_wim & 0x00FF_FFFF_FFFF_FFFF) | (u64::from(self.flags) << 56);
        if let Some(s) = out.get_mut(0..8) {
            s.copy_from_slice(&sf.to_le_bytes());
        }
        if let Some(s) = out.get_mut(8..16) {
            s.copy_from_slice(&self.offset.to_le_bytes());
        }
        if let Some(s) = out.get_mut(16..24) {
            s.copy_from_slice(&self.original_size.to_le_bytes());
        }
        out
    }

    pub const fn is_compressed(&self) -> bool {
        (self.flags & RES_FLAG_COMPRESSED) != 0 && self.size_in_wim < self.original_size
    }

    pub const fn is_empty(&self) -> bool {
        self.original_size == 0 || self.size_in_wim == 0
    }
}

/// 50-byte entry inside the WIM offset/lookup table mapping SHA-1 hashes to resources.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WimLookupEntry {
    pub res: WimResHdrShort,
    pub part_number: u16,
    pub ref_count: u32,
    pub sha1: [u8; 20],
}

/// Parsed 208-byte `MSWIM` header metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WimHeaderInfo {
    pub version: u32,
    pub flags: u32,
    pub compression_size: u32,
    pub image_count: u32,
    pub offset_table: WimResHdrShort,
    pub xml_data: WimResHdrShort,
    pub boot_metadata: WimResHdrShort,
}

impl WimHeaderInfo {
    /// Returns the declared compression codec for this WIM container.
    pub const fn codec(&self) -> CompressionMethod {
        if (self.flags & WIM_FLAG_LZMS) != 0 {
            CompressionMethod::Lzms
        } else if (self.flags & WIM_FLAG_LZX) != 0 {
            CompressionMethod::Lzx
        } else if (self.flags & WIM_FLAG_XPRESS) != 0 {
            CompressionMethod::Xpress
        } else {
            CompressionMethod::Store
        }
    }
}

/// Validates and parses the leading 208-byte `MSWIM` header (falls back cleanly on 120B headers).
pub fn parse_wim_header(prefix: &[u8]) -> Result<WimHeaderInfo, CoreError> {
    if prefix.len() < 120 {
        return Err(CoreError::CorruptData("truncated WIM header".to_owned()));
    }
    let mut input = prefix;
    literal::<_, _, winnow::error::ContextError>(b"MSWIM\x00\x00\x00".as_slice())
        .parse_next(&mut input)
        .map_err(|_| CoreError::CorruptData("invalid WIM magic".to_owned()))?;

    let offset_table = if prefix.len() >= 96 {
        WimResHdrShort::parse(prefix.get(72..96).unwrap_or(&[]))?
    } else {
        WimResHdrShort::default()
    };
    let xml_data = if prefix.len() >= 120 {
        WimResHdrShort::parse(prefix.get(96..120).unwrap_or(&[]))?
    } else {
        WimResHdrShort::default()
    };
    let boot_metadata = if prefix.len() >= 144 {
        WimResHdrShort::parse(prefix.get(120..144).unwrap_or(&[]))?
    } else {
        WimResHdrShort::default()
    };

    let raw_comp_size = read_le_u32(prefix, 20)?;
    Ok(WimHeaderInfo {
        version: read_le_u32(prefix, 12)?,
        flags: read_le_u32(prefix, 16)?,
        compression_size: if raw_comp_size == 0 {
            32_768
        } else {
            raw_comp_size
        },
        image_count: read_le_u32(prefix, 44)?,
        offset_table,
        xml_data,
        boot_metadata,
    })
}

/// Discovered entry inside a parsed WIM metadata tree.
pub(super) fn decode_utf16le_lossy(bytes: &[u8]) -> String {
    let clean = bytes.strip_prefix(&[0xFF, 0xFE]).unwrap_or(bytes);
    let units: Vec<u16> = clean
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| u16::from_le_bytes(c))
        .collect();
    String::from_utf16_lossy(&units)
}

pub(super) fn filetime_to_unix_ns(ft: u64) -> Option<i128> {
    const DIFF: i128 = 116_444_736_000_000_000;
    if ft == 0 {
        return None;
    }
    Some((i128::from(ft) - DIFF) * 100)
}

pub(super) fn read_le_u16(buf: &[u8], off: usize) -> Result<u16, CoreError> {
    let s = buf
        .get(off..off + 2)
        .ok_or_else(|| CoreError::CorruptData("truncated WIM u16".to_owned()))?;
    Ok(u16::from_le_bytes([
        s.first().copied().unwrap_or(0),
        s.get(1).copied().unwrap_or(0),
    ]))
}

pub(super) fn read_le_u32(buf: &[u8], off: usize) -> Result<u32, CoreError> {
    let s = buf
        .get(off..off + 4)
        .ok_or_else(|| CoreError::CorruptData("truncated WIM u32".to_owned()))?;
    let arr: [u8; 4] = s
        .try_into()
        .map_err(|_| CoreError::CorruptData("truncated WIM u32".to_owned()))?;
    Ok(u32::from_le_bytes(arr))
}

pub(super) fn read_le_u64(buf: &[u8], off: usize) -> Result<u64, CoreError> {
    let s = buf
        .get(off..off + 8)
        .ok_or_else(|| CoreError::CorruptData("truncated WIM u64".to_owned()))?;
    let arr: [u8; 8] = s
        .try_into()
        .map_err(|_| CoreError::CorruptData("truncated WIM u64".to_owned()))?;
    Ok(u64::from_le_bytes(arr))
}
