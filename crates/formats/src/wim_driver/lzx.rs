//! Pure-Rust LZX chunk decoder for Microsoft WIM images.

use rsrar_core::CoreError;

use super::xpress::{BitReader16, build_canonical_table};

/// Decompresses a single WIM LZX chunk (supporting uncompressed type 3, verbatim type 1,
/// and aligned-offset type 2 blocks with R0/R1/R2 LRU match offsets).
pub fn decompress_lzx_chunk(
    src: &[u8],
    expected_len: usize,
    out: &mut Vec<u8>,
) -> Result<(), CoreError> {
    let mut br = BitReader16::new(src);
    let chunk_start = out.len();
    let target = chunk_start.saturating_add(expected_len);
    let (mut r0, mut r1, mut r2) = (1usize, 1usize, 1usize);
    // WIM LZX delta-encodes Huffman code lengths across blocks within a chunk.
    let mut main_lengths = vec![0u8; 496];
    let mut len_lengths = vec![0u8; 249];

    while out.len() < target {
        let block_type = br.read_bits(3);
        // WIM LZX block size header: 1-bit flag (1 = default 32768, 0 = 16-bit custom size).
        let is_default_size = br.read_bits(1) != 0;
        let block_size = if is_default_size {
            32_768
        } else {
            br.read_bits(16) as usize
        };
        if block_size == 0 {
            break;
        }
        let block_end = target.min(out.len().saturating_add(block_size));

        match block_type {
            // Uncompressed block
            3 => {
                br.align_to_16();
                r0 = br.read_le_u32()? as usize;
                r1 = br.read_le_u32()? as usize;
                r2 = br.read_le_u32()? as usize;
                let need = block_end.saturating_sub(out.len());
                let slice = br.src.get(br.pos..br.pos + need).ok_or_else(|| {
                    CoreError::CorruptData("truncated LZX uncompressed block".to_owned())
                })?;
                out.extend_from_slice(slice);
                br.pos += need;
                if need % 2 == 1 {
                    br.pos = br.pos.saturating_add(1).min(br.src.len());
                }
                br.bitbuf = 0;
                br.bitcount = 0;
            }
            // Verbatim (1) or Aligned-Offset (2)
            1 | 2 => {
                let mut aligned_lengths = [0u8; 8];
                if block_type == 2 {
                    for l in &mut aligned_lengths {
                        *l = u8::try_from(br.read_bits(3)).unwrap_or(0);
                    }
                }
                let aligned_table = if block_type == 2 {
                    Some(build_canonical_table(&aligned_lengths, 7)?)
                } else {
                    None
                };

                // 32 KiB window uses 30 position slots => 256 + 30*8 = 496 main symbols.
                read_lzx_huffman_lengths(&mut br, &mut main_lengths, 0, 256)?;
                read_lzx_huffman_lengths(&mut br, &mut main_lengths, 256, 496)?;
                read_lzx_huffman_lengths(&mut br, &mut len_lengths, 0, 249)?;

                let main_table = build_canonical_table(&main_lengths, 16)?;
                let len_table = build_canonical_table(&len_lengths, 16)?;

                while out.len() < block_end {
                    let sym_entry = main_table
                        .get(br.peek_bits(16) as usize)
                        .copied()
                        .unwrap_or(0);
                    let sym = usize::from(sym_entry >> 5);
                    let bits = usize::from(sym_entry & 0x1F);
                    if bits == 0 {
                        return Err(CoreError::CorruptData("invalid LZX main symbol".to_owned()));
                    }
                    br.skip_bits(bits);

                    if sym < 256 {
                        out.push(u8::try_from(sym).unwrap_or(0));
                    } else {
                        let m = sym - 256;
                        let len_hdr = m & 7;
                        let pos_slot = m >> 3;
                        let match_len = if len_hdr == 7 {
                            let le = len_table
                                .get(br.peek_bits(16) as usize)
                                .copied()
                                .unwrap_or(0);
                            let lbits = usize::from(le & 0x1F);
                            if lbits == 0 {
                                return Err(CoreError::CorruptData(
                                    "invalid LZX length symbol".to_owned(),
                                ));
                            }
                            br.skip_bits(lbits);
                            usize::from(le >> 5) + 9
                        } else {
                            len_hdr + 2
                        };

                        let offset = if pos_slot == 0 {
                            r0
                        } else if pos_slot == 1 {
                            std::mem::swap(&mut r1, &mut r0);
                            r0
                        } else if pos_slot == 2 {
                            std::mem::swap(&mut r2, &mut r0);
                            r0
                        } else {
                            let extra_bits = lzx_position_extra_bits(pos_slot);
                            let base = lzx_position_base(pos_slot);
                            let verbatim_part = if extra_bits >= 3
                                && let Some(at) = &aligned_table
                            {
                                let hi = br.read_bits(extra_bits - 3) as usize;
                                let ae = at.get(br.peek_bits(7) as usize).copied().unwrap_or(0);
                                let abits = usize::from(ae & 0x1F);
                                if abits == 0 {
                                    return Err(CoreError::CorruptData(
                                        "invalid LZX aligned symbol".to_owned(),
                                    ));
                                }
                                br.skip_bits(abits);
                                (hi << 3) | usize::from(ae >> 5)
                            } else {
                                br.read_bits(extra_bits) as usize
                            };
                            let off = base + verbatim_part - 2;
                            r2 = r1;
                            r1 = r0;
                            r0 = off;
                            off
                        };
                        let produced = out.len().saturating_sub(chunk_start);
                        if offset == 0 || offset > produced {
                            return Err(CoreError::CorruptData("LZX offset OOB".to_owned()));
                        }
                        let rem = block_end.saturating_sub(out.len());
                        for _ in 0..match_len.min(rem) {
                            let idx = out.len() - offset;
                            out.push(out.get(idx).copied().unwrap_or(0));
                        }
                    }
                }
            }
            _ => {
                return Err(CoreError::CorruptData(format!(
                    "unsupported LZX block type {block_type}"
                )));
            }
        }
    }
    Ok(())
}

fn read_lzx_huffman_lengths(
    br: &mut BitReader16<'_>,
    lengths: &mut [u8],
    start: usize,
    end: usize,
) -> Result<(), CoreError> {
    let mut pre = [0u8; 20];
    for p in &mut pre {
        *p = u8::try_from(br.read_bits(4)).unwrap_or(0);
    }
    let pre_table = build_canonical_table(&pre, 15)?;
    let mut i = start;
    while i < end {
        let e = pre_table
            .get(br.peek_bits(15) as usize)
            .copied()
            .unwrap_or(0);
        let sym = e >> 5;
        let bits = usize::from(e & 0x1F);
        if bits == 0 {
            return Err(CoreError::CorruptData(
                "invalid LZX pretree code".to_owned(),
            ));
        }
        br.skip_bits(bits);
        match sym {
            17 => {
                let run = (br.read_bits(4) as usize) + 4;
                for _ in 0..run {
                    if let Some(s) = lengths.get_mut(i) {
                        *s = 0;
                    }
                    i += 1;
                }
            }
            18 => {
                let run = (br.read_bits(5) as usize) + 20;
                for _ in 0..run {
                    if let Some(s) = lengths.get_mut(i) {
                        *s = 0;
                    }
                    i += 1;
                }
            }
            19 => {
                let run = (br.read_bits(1) as usize) + 4;
                let e2 = pre_table
                    .get(br.peek_bits(15) as usize)
                    .copied()
                    .unwrap_or(0);
                let b2 = usize::from(e2 & 0x1F);
                if b2 == 0 {
                    return Err(CoreError::CorruptData(
                        "invalid LZX pretree delta code".to_owned(),
                    ));
                }
                br.skip_bits(b2);
                let delta = u8::try_from(e2 >> 5).unwrap_or(0);
                if delta > 16 {
                    return Err(CoreError::CorruptData(
                        "LZX pretree delta out of range".to_owned(),
                    ));
                }
                let prev = lengths.get(i).copied().unwrap_or(0);
                let val = (17 + prev).saturating_sub(delta) % 17;
                for _ in 0..run {
                    if let Some(s) = lengths.get_mut(i) {
                        *s = val;
                    }
                    i += 1;
                }
            }
            d => {
                let prev = lengths.get(i).copied().unwrap_or(0);
                let val = (17 + prev).saturating_sub(u8::try_from(d).unwrap_or(0)) % 17;
                if let Some(s) = lengths.get_mut(i) {
                    *s = val;
                }
                i += 1;
            }
        }
    }
    Ok(())
}

const fn lzx_position_extra_bits(slot: usize) -> usize {
    if slot < 4 { 0 } else { (slot - 2) / 2 }
}

const fn lzx_position_base(slot: usize) -> usize {
    match slot {
        0 => 0,
        1 => 1,
        2 => 2,
        3 => 3,
        _ => {
            let e = (slot - 2) / 2;
            (2 | (slot & 1)) << e
        }
    }
}
