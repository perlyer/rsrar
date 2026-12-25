//! Cascade filename encoding auto-detection (`UTF-8`, `CP866` vs `Windows-1251`, CJK, OEM)
//! and instant zero-I/O encoding switching.

use chardetng::{EncodingDetector as ChardetDetector, Iso2022JpDetection, Utf8Detection};
use serde::{Deserialize, Serialize};
use yore::CodePage;
use yore::code_pages::{CP437, CP850, CP852, CP866};

/// Supported filename decoding tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum EncodingId {
    #[default]
    Utf8,
    Cp866,
    Windows1251,
    ShiftJis,
    Gbk,
    Big5,
    EucKr,
    Windows1252,
    Cp437,
    Cp850,
    Cp852,
}

impl EncodingId {
    /// Canonical lowercase wire/select identifier matching frontend `<option value="...">`.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Utf8 => "utf-8",
            Self::Cp866 => "cp866",
            Self::Windows1251 => "windows-1251",
            Self::ShiftJis => "shift-jis",
            Self::Gbk => "gbk",
            Self::Big5 => "big5",
            Self::EucKr => "euc-kr",
            Self::Windows1252 => "windows-1252",
            Self::Cp437 => "cp437",
            Self::Cp850 => "cp850",
            Self::Cp852 => "cp852",
        }
    }

    /// Canonical user-facing label.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Utf8 => "UTF-8",
            Self::Cp866 => "CP866 (DOS Cyrillic)",
            Self::Windows1251 => "Windows-1251",
            Self::ShiftJis => "Shift-JIS",
            Self::Gbk => "GBK",
            Self::Big5 => "Big5",
            Self::EucKr => "EUC-KR",
            Self::Windows1252 => "Windows-1252",
            Self::Cp437 => "CP437 (DOS Latin)",
            Self::Cp850 => "CP850",
            Self::Cp852 => "CP852",
        }
    }

    /// Parses an encoding label (case-insensitive).
    pub fn from_label(s: &str) -> Option<Self> {
        let lower = s.trim().to_ascii_lowercase();
        match lower.as_str() {
            "utf-8" | "utf8" => Some(Self::Utf8),
            "cp866" | "ibm866" | "dos" | "cp866 (dos cyrillic)" => Some(Self::Cp866),
            "windows-1251" | "win-1251" | "cp1251" | "1251" => Some(Self::Windows1251),
            "shift-jis" | "shift_jis" | "sjis" | "cp932" => Some(Self::ShiftJis),
            "gbk" | "gb18030" | "gb2312" | "cp936" => Some(Self::Gbk),
            "big5" | "cp950" => Some(Self::Big5),
            "euc-kr" | "euckr" | "cp949" => Some(Self::EucKr),
            "windows-1252" | "win-1252" | "cp1252" | "latin1" => Some(Self::Windows1252),
            "cp437" | "ibm437" | "cp437 (dos latin)" => Some(Self::Cp437),
            "cp850" | "ibm850" => Some(Self::Cp850),
            "cp852" | "ibm852" => Some(Self::Cp852),
            _ => None,
        }
    }

    /// Returns all selectable encodings.
    pub const fn all() -> &'static [Self] {
        &[
            Self::Utf8,
            Self::Cp866,
            Self::Windows1251,
            Self::ShiftJis,
            Self::Gbk,
            Self::Big5,
            Self::EucKr,
            Self::Windows1252,
            Self::Cp437,
            Self::Cp850,
            Self::Cp852,
        ]
    }
}

/// Live preview item for the encoding dropdown menu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EncodingPreviewItem {
    pub id: EncodingId,
    pub label: String,
    pub sample: String,
}

/// Decodes raw archive filename bytes using `encoding` with lossy replacement on invalid sequences.
pub fn decode_name(raw: &[u8], encoding: EncodingId) -> String {
    match encoding {
        EncodingId::Utf8 => String::from_utf8_lossy(raw).into_owned(),
        EncodingId::Cp866 => CP866.decode_lossy(raw).into_owned(),
        EncodingId::Cp437 => CP437.decode_lossy(raw).into_owned(),
        EncodingId::Cp850 => CP850.decode_lossy(raw).into_owned(),
        EncodingId::Cp852 => CP852.decode_lossy(raw).into_owned(),
        EncodingId::Windows1251 => encoding_rs::WINDOWS_1251.decode(raw).0.into_owned(),
        EncodingId::ShiftJis => encoding_rs::SHIFT_JIS.decode(raw).0.into_owned(),
        EncodingId::Gbk => encoding_rs::GB18030.decode(raw).0.into_owned(),
        EncodingId::Big5 => encoding_rs::BIG5.decode(raw).0.into_owned(),
        EncodingId::EucKr => encoding_rs::EUC_KR.decode(raw).0.into_owned(),
        EncodingId::Windows1252 => encoding_rs::WINDOWS_1252.decode(raw).0.into_owned(),
    }
}

/// Detects the most likely encoding across a sample of non-ASCII raw filename byte slices.
pub fn detect_encoding(samples: &[&[u8]]) -> EncodingId {
    if samples.is_empty() {
        return EncodingId::Utf8;
    }

    // 1. Strict SIMD UTF-8 validation.
    if samples
        .iter()
        .all(|s| simdutf8::basic::from_utf8(s).is_ok())
    {
        return EncodingId::Utf8;
    }

    // 2. Specialized Cyrillic CP866 vs Windows-1251 scorer (handles short DOS filenames accurately).
    let mut cp866_score = 0i64;
    let mut win1251_score = 0i64;
    let mut total_high = 0i64;
    for s in samples {
        for &b in *s {
            if b < 0x80 {
                continue;
            }
            total_high += 1;
            // CP866 Russian letters: А-Я (0x80..=0x9F), а-п (0xA0..=0xAF), р-я (0xE0..=0xEF), Ё/ё (0xF0..=0xF1)
            if matches!(b, 0x80..=0xAF | 0xE0..=0xF1) {
                cp866_score += 2;
            } else if matches!(b, 0xB0..=0xDF) {
                // Box-drawing characters in CP866 are rare in real filenames.
                cp866_score -= 1;
            }
            // Windows-1251 Russian letters: 0xC0..=0xFF, Ё(0xA8), ё(0xB8)
            if matches!(b, 0xC0..=0xFF | 0xA8 | 0xB8) {
                win1251_score += 2;
            } else if matches!(b, 0x80..=0xA7 | 0xA9..=0xB7 | 0xB9..=0xBF) {
                win1251_score -= 1;
            }
        }
    }

    // Run `chardetng` as well to catch CJK encodings (`Shift-JIS`, `GBK`, `Big5`, `EUC-KR`).
    let mut det = ChardetDetector::new(Iso2022JpDetection::Deny);
    for s in samples {
        det.feed(s, false);
    }
    det.feed(&[], true);
    let guessed = det.guess(None, Utf8Detection::Allow);

    if guessed == encoding_rs::SHIFT_JIS {
        return EncodingId::ShiftJis;
    }
    if guessed == encoding_rs::GBK || guessed == encoding_rs::GB18030 {
        return EncodingId::Gbk;
    }
    if guessed == encoding_rs::BIG5 {
        return EncodingId::Big5;
    }
    if guessed == encoding_rs::EUC_KR {
        return EncodingId::EucKr;
    }

    if total_high > 0 {
        if cp866_score > win1251_score && cp866_score > total_high {
            return EncodingId::Cp866;
        }
        if win1251_score > cp866_score && win1251_score > total_high {
            return EncodingId::Windows1251;
        }
    }

    if guessed == encoding_rs::WINDOWS_1251 {
        EncodingId::Windows1251
    } else if guessed == encoding_rs::WINDOWS_1252 {
        EncodingId::Windows1252
    } else if cp866_score > 0 {
        EncodingId::Cp866
    } else {
        EncodingId::Utf8
    }
}

/// Builds live preview strings across every candidate encoding for the UI dropdown.
pub fn build_encoding_previews(sample: &[u8]) -> Vec<EncodingPreviewItem> {
    EncodingId::all()
        .iter()
        .map(|&id| EncodingPreviewItem {
            id,
            label: id.label().to_owned(),
            sample: decode_name(sample, id),
        })
        .collect()
}
