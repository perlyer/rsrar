//! Pure-Rust XPRESS Huffman chunk decoder, canonical table builder, and simple encoder.

use rsrar_core::CoreError;

const XPRESS_SYMS: usize = 512;
const XPRESS_MAX_BITS: usize = 15;

/// Decompresses a single WIM XPRESS Huffman chunk into `out`.
pub fn decompress_xpress_chunk(
    src: &[u8],
    expected_len: usize,
    out: &mut Vec<u8>,
) -> Result<(), CoreError> {
    if src.len() < 256 {
        return Err(CoreError::CorruptData(
            "truncated XPRESS Huffman table".to_owned(),
        ));
    }
    let mut lengths = [0u8; XPRESS_SYMS];
    for (i, &b) in src.get(0..256).unwrap_or(&[]).iter().enumerate() {
        if let Some(s) = lengths.get_mut(i * 2) {
            *s = b & 0x0F;
        }
        if let Some(s) = lengths.get_mut(i * 2 + 1) {
            *s = b >> 4;
        }
    }

    let table = build_canonical_table(&lengths, XPRESS_MAX_BITS)?;
    let mut br = BitReader16::new(src.get(256..).unwrap_or(&[]));
    let chunk_start = out.len();
    let target = chunk_start.saturating_add(expected_len);

    while out.len() < target {
        let peek = br.peek_bits(XPRESS_MAX_BITS);
        let entry = table.get(peek as usize).copied().unwrap_or(0);
        let sym = usize::from(entry >> 5);
        let bits = usize::from(entry & 0x1F);
        if bits == 0 {
            return Err(CoreError::CorruptData(
                "invalid XPRESS Huffman code".to_owned(),
            ));
        }
        br.skip_bits(bits);

        match sym.cmp(&256) {
            std::cmp::Ordering::Less => out.push(u8::try_from(sym).unwrap_or(0)),
            // Early EOF symbol inside XPRESS chunk.
            std::cmp::Ordering::Equal => break,
            std::cmp::Ordering::Greater => {
                let match_sym = sym - 256;
                let mut len = match_sym & 0x0F;
                let off_bits = match_sym >> 4;
                if len == 15 {
                    let extra = br.read_byte()?;
                    if extra == 255 {
                        len = usize::from(br.read_le_u16()?);
                        if len == 0 {
                            len = br.read_le_u32()? as usize;
                        }
                    } else {
                        len = usize::from(extra) + 15;
                    }
                }
                len = len.saturating_add(3);
                let offset = (1usize << off_bits).saturating_add(br.read_bits(off_bits) as usize);
                let produced = out.len().saturating_sub(chunk_start);
                if offset == 0 || offset > produced {
                    return Err(CoreError::CorruptData(format!(
                        "XPRESS match offset {offset} out of range ({produced})"
                    )));
                }
                let remaining = target.saturating_sub(out.len());
                for _ in 0..len.min(remaining) {
                    let idx = out.len() - offset;
                    let byte = out.get(idx).copied().unwrap_or(0);
                    out.push(byte);
                }
            }
        }
    }
    Ok(())
}

/// Builds a compact canonical MSB-first Huffman lookup table (`(sym << 5) | bit_len`).
pub(super) fn build_canonical_table(
    lengths: &[u8],
    max_bits: usize,
) -> Result<Vec<u16>, CoreError> {
    let table_len = 1usize << max_bits;
    let mut table = vec![0u16; table_len];
    let mut pos = 0usize;
    for bit_len in 1..=max_bits {
        let span = 1usize << (max_bits - bit_len);
        for (sym, &l) in lengths.iter().enumerate() {
            if usize::from(l) == bit_len {
                if pos.saturating_add(span) > table_len {
                    return Err(CoreError::CorruptData("Huffman tree overflow".to_owned()));
                }
                let encoded =
                    (u16::try_from(sym).unwrap_or(0) << 5) | u16::try_from(bit_len).unwrap_or(0);
                if let Some(slot) = table.get_mut(pos..pos + span) {
                    slot.fill(encoded);
                }
                pos += span;
            }
        }
    }
    Ok(table)
}

/// MSB-first 16-bit-word bitstream reader matching MS-XCA / MS-WIM LZX layout.
/// Uses a 64-bit accumulator so `peek_bits(24)` never overwrites buffered bits.
pub(super) struct BitReader16<'a> {
    pub(super) src: &'a [u8],
    pub(super) pos: usize,
    pub(super) bitbuf: u64,
    pub(super) bitcount: usize,
}

impl<'a> BitReader16<'a> {
    pub(super) fn new(src: &'a [u8]) -> Self {
        let mut r = Self {
            src,
            pos: 0,
            bitbuf: 0,
            bitcount: 0,
        };
        r.ensure(16);
        r
    }

    fn ensure(&mut self, n: usize) {
        while self.bitcount < n && self.pos < self.src.len() && self.bitcount <= 48 {
            let lo = self.src.get(self.pos).copied().unwrap_or(0);
            let hi = self.src.get(self.pos + 1).copied().unwrap_or(0);
            let word = u64::from(u16::from_le_bytes([lo, hi]));
            let shift = 48usize.saturating_sub(self.bitcount);
            self.bitbuf |= word << shift;
            self.pos = self
                .pos
                .saturating_add(if self.pos + 1 < self.src.len() { 2 } else { 1 });
            self.bitcount += 16;
        }
    }

    pub(super) fn peek_bits(&mut self, n: usize) -> u32 {
        if n == 0 {
            return 0;
        }
        self.ensure(n);
        u32::try_from(self.bitbuf >> (64 - n)).unwrap_or(0)
    }

    pub(super) fn skip_bits(&mut self, n: usize) {
        if n == 0 {
            return;
        }
        self.ensure(n);
        self.bitbuf <<= n;
        self.bitcount = self.bitcount.saturating_sub(n);
    }

    pub(super) fn read_bits(&mut self, n: usize) -> u32 {
        let v = self.peek_bits(n);
        self.skip_bits(n);
        v
    }

    pub(super) fn read_byte(&mut self) -> Result<u8, CoreError> {
        let b =
            self.src.get(self.pos).copied().ok_or_else(|| {
                CoreError::CorruptData("unexpected EOF in XPRESS byte".to_owned())
            })?;
        self.pos += 1;
        Ok(b)
    }

    pub(super) fn read_le_u16(&mut self) -> Result<u16, CoreError> {
        let s = self
            .src
            .get(self.pos..self.pos + 2)
            .ok_or_else(|| CoreError::CorruptData("unexpected EOF in XPRESS u16".to_owned()))?;
        self.pos += 2;
        Ok(u16::from_le_bytes([
            s.first().copied().unwrap_or(0),
            s.get(1).copied().unwrap_or(0),
        ]))
    }

    pub(super) fn read_le_u32(&mut self) -> Result<u32, CoreError> {
        let s = self
            .src
            .get(self.pos..self.pos + 4)
            .ok_or_else(|| CoreError::CorruptData("unexpected EOF in XPRESS u32".to_owned()))?;
        self.pos += 4;
        let arr: [u8; 4] = s
            .try_into()
            .map_err(|_| CoreError::CorruptData("truncated XPRESS u32".to_owned()))?;
        Ok(u32::from_le_bytes(arr))
    }

    pub(super) fn align_to_16(&mut self) {
        let skip = self.bitcount % 16;
        if skip > 0 {
            self.skip_bits(skip);
        } else {
            self.skip_bits(16);
        }
        // Rewind unconsumed full 16-bit words back into `pos` so raw byte reads stay aligned.
        let buffered_bytes = (self.bitcount / 16) * 2;
        self.pos = self.pos.saturating_sub(buffered_bytes);
        self.bitbuf = 0;
        self.bitcount = 0;
    }
}

/// Encodes a byte slice as a valid WIM XPRESS Huffman chunk using a fixed 8-bit literal tree
/// plus one EOF symbol (`256`, 9 bits), making XPRESS unit tests 100% self-contained.
pub fn encode_xpress_chunk_simple(data: &[u8]) -> Vec<u8> {
    // 255 literals of length 8 + 1 literal (255) of length 9 + EOF (256) of length 9 => Kraft sum = 1.0
    let mut lengths = [0u8; XPRESS_SYMS];
    for l in lengths.iter_mut().take(255) {
        *l = 8;
    }
    if let Some(s) = lengths.get_mut(255) {
        *s = 9;
    }
    if let Some(s) = lengths.get_mut(256) {
        *s = 9;
    }

    let mut out = Vec::with_capacity(256 + data.len() + 8);
    for i in 0..256 {
        let lo = lengths.get(i * 2).copied().unwrap_or(0);
        let hi = lengths.get(i * 2 + 1).copied().unwrap_or(0);
        out.push(lo | (hi << 4));
    }

    let mut bitbuf = 0u32;
    let mut bitcount = 0usize;
    let mut push_bits = |code: u32, len: usize| {
        bitbuf |= code << (32 - bitcount - len);
        bitcount += len;
        while bitcount >= 16 {
            let word = u16::try_from(bitbuf >> 16).unwrap_or(0);
            out.extend_from_slice(&word.to_le_bytes());
            bitbuf <<= 16;
            bitcount -= 16;
        }
    };

    for &b in data {
        if b < 255 {
            push_bits(u32::from(b), 8);
        } else {
            push_bits(0x1FE, 9); // symbol 255
        }
    }
    push_bits(0x1FF, 9); // EOF symbol 256
    if bitcount > 0 {
        let word = u16::try_from(bitbuf >> 16).unwrap_or(0);
        out.extend_from_slice(&word.to_le_bytes());
    }
    out
}
