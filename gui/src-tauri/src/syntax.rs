//! Pure-Rust server-side syntax highlighting (`syntect 5.3.0` with `fancy-regex`, zero C `onig`)
//! and safe image metadata / EXIF parser (`JPEG APP1`, `PNG IHDR`, `GIF`, `WebP`).

use std::sync::LazyLock;

use serde::{Deserialize, Serialize};
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::html::{IncludeBackground, styled_line_to_highlighted_html};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;

static SYNTAX_SET: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
static THEME_SET: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);

/// Syntax-highlighted HTML fragment returned to Quick Look.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HighlightedCodeDto {
    pub html: String,
    pub language: String,
    pub line_count: usize,
}

/// Key/value metadata or EXIF tag displayed next to an image preview.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExifTagDto {
    pub tag: String,
    pub value: String,
}

/// Highlights source code using `syntect` purely in Rust.
pub fn highlight_code(file_name: &str, code: &str, dark_mode: bool) -> HighlightedCodeDto {
    let ext = std::path::Path::new(file_name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("");
    let syntax = SYNTAX_SET
        .find_syntax_by_extension(ext)
        .or_else(|| SYNTAX_SET.find_syntax_by_first_line(code))
        .unwrap_or_else(|| SYNTAX_SET.find_syntax_plain_text());
    let theme_name = if dark_mode {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    };
    let theme = THEME_SET
        .themes
        .get(theme_name)
        .or_else(|| THEME_SET.themes.values().next());
    let mut line_count = 0usize;
    let mut html = String::with_capacity(code.len().saturating_mul(2).saturating_add(64));
    html.push_str("<div class=\"syntect-code\">");

    if let Some(t) = theme {
        let mut highlighter = HighlightLines::new(syntax, t);
        for line in LinesWithEndings::from(code) {
            line_count = line_count.saturating_add(1);
            let rendered = highlighter
                .highlight_line(line, &SYNTAX_SET)
                .ok()
                .and_then(|ranges| {
                    styled_line_to_highlighted_html(&ranges, IncludeBackground::No).ok()
                })
                .map_or_else(
                    || escape_html(line.trim_end_matches(['\r', '\n'])),
                    |s| s.replace(['\r', '\n'], ""),
                );
            push_code_line(&mut html, line_count, &rendered);
        }
    } else {
        for line in code.lines() {
            line_count = line_count.saturating_add(1);
            push_code_line(&mut html, line_count, &escape_html(line));
        }
    }
    html.push_str("</div>");
    HighlightedCodeDto {
        html,
        language: syntax.name.clone(),
        line_count,
    }
}

fn push_code_line(out: &mut String, line_no: usize, inner_html: &str) {
    use std::fmt::Write;
    let _ = write!(
        out,
        "<div class=\"syntect-line\"><span class=\"syntect-ln\">{line_no}</span><span class=\"syntect-src\">{}</span></div>",
        if inner_html.is_empty() {
            " "
        } else {
            inner_html
        }
    );
}

fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Parses dimensions and EXIF tags from PNG, JPEG, GIF, or WebP bytes in pure safe Rust.
pub fn inspect_image_metadata(bytes: &[u8]) -> Vec<ExifTagDto> {
    let mut tags = Vec::new();
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") && bytes.len() >= 26 {
        let w = read_be_u32(bytes, 16);
        let h = read_be_u32(bytes, 20);
        let bit_depth = bytes.get(24).copied().unwrap_or(0);
        let color_type = bytes.get(25).copied().unwrap_or(0);
        tags.push(tag("Format", "PNG"));
        tags.push(tag("Dimensions", format!("{w} × {h} px")));
        tags.push(tag("Bit Depth", bit_depth.to_string()));
        tags.push(tag(
            "Color Type",
            match color_type {
                0 => "Grayscale",
                2 => "RGB",
                3 => "Indexed",
                4 => "Grayscale + Alpha",
                6 => "RGBA",
                _ => "Other",
            },
        ));
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        let w = read_le_u16(bytes, 6);
        let h = read_le_u16(bytes, 8);
        tags.push(tag("Format", "GIF"));
        tags.push(tag("Dimensions", format!("{w} × {h} px")));
    } else if bytes.len() >= 30 && bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
        tags.push(tag("Format", "WebP"));
        match bytes.get(12..16) {
            Some(b"VP8X") => {
                let w = (u32::from(bytes.get(24).copied().unwrap_or(0))
                    | (u32::from(bytes.get(25).copied().unwrap_or(0)) << 8)
                    | (u32::from(bytes.get(26).copied().unwrap_or(0)) << 16))
                    + 1;
                let h = (u32::from(bytes.get(27).copied().unwrap_or(0))
                    | (u32::from(bytes.get(28).copied().unwrap_or(0)) << 8)
                    | (u32::from(bytes.get(29).copied().unwrap_or(0)) << 16))
                    + 1;
                tags.push(tag("Dimensions", format!("{w} × {h} px")));
            }
            Some(b"VP8 ") if bytes.get(23..26) == Some(&[0x9D, 0x01, 0x2A]) => {
                let w = read_le_u16(bytes, 26) & 0x3FFF;
                let h = read_le_u16(bytes, 28) & 0x3FFF;
                tags.push(tag("Dimensions", format!("{w} × {h} px")));
            }
            Some(b"VP8L") if bytes.get(20) == Some(&0x2F) => {
                let bits = read_u32(bytes, 21, true);
                let w = (bits & 0x3FFF) + 1;
                let h = ((bits >> 14) & 0x3FFF) + 1;
                tags.push(tag("Dimensions", format!("{w} × {h} px")));
            }
            _ => {}
        }
    } else if bytes.starts_with(&[0xFF, 0xD8]) {
        tags.push(tag("Format", "JPEG"));
        parse_jpeg_exif(bytes, &mut tags);
    }
    tags
}

fn tag(k: &str, v: impl Into<String>) -> ExifTagDto {
    ExifTagDto {
        tag: k.to_owned(),
        value: v.into(),
    }
}

fn parse_jpeg_exif(bytes: &[u8], out: &mut Vec<ExifTagDto>) {
    let mut pos = 2usize;
    while bytes.get(pos) == Some(&0xFF) {
        // Skip JPEG 0xFF fill bytes before marker.
        while bytes.get(pos) == Some(&0xFF) {
            pos += 1;
        }
        let Some(&marker) = bytes.get(pos) else {
            break;
        };
        pos += 1;
        if marker == 0xD9 || marker == 0xDA {
            break;
        }
        // Standalone restart markers (0xD0..=0xD7) and TEM (0x01) carry no length field.
        if (0xD0..=0xD7).contains(&marker) || marker == 0x01 || marker == 0x00 {
            continue;
        }
        let seg_len = usize::from(read_be_u16(bytes, pos));
        if seg_len < 2 || pos + seg_len > bytes.len() {
            break;
        }
        let seg = bytes.get(pos + 2..pos + seg_len).unwrap_or(&[]);
        if marker == 0xE1 && seg.starts_with(b"Exif\0\0") {
            let tiff = seg.get(6..).unwrap_or(&[]);
            parse_tiff_exif(tiff, out);
        } else if (marker == 0xC0 || marker == 0xC2) && seg.len() >= 5 {
            let h = read_be_u16(seg, 1);
            let w = read_be_u16(seg, 3);
            out.push(tag("Dimensions", format!("{w} × {h} px")));
        }
        pos += seg_len;
    }
}

fn parse_tiff_exif(tiff: &[u8], out: &mut Vec<ExifTagDto>) {
    let le = match tiff.get(0..2) {
        Some(b"II") => true,
        Some(b"MM") => false,
        _ => return,
    };
    let ifd0_off = read_u32(tiff, 4, le) as usize;
    parse_ifd(tiff, ifd0_off, le, false, out);
}

fn parse_ifd(tiff: &[u8], off: usize, le: bool, is_exif_sub: bool, out: &mut Vec<ExifTagDto>) {
    let count = usize::from(read_u16(tiff, off, le));
    let mut pos = off + 2;
    for _ in 0..count.min(128) {
        if pos + 12 > tiff.len() {
            break;
        }
        let tag_id = read_u16(tiff, pos, le);
        let field_type = read_u16(tiff, pos + 2, le);
        let value_count = read_u32(tiff, pos + 4, le) as usize;
        let val_bytes = tiff.get(pos + 8..pos + 12).unwrap_or(&[]);
        let val_off = read_u32(tiff, pos + 8, le) as usize;

        if !is_exif_sub && tag_id == 0x8769 {
            parse_ifd(tiff, val_off, le, true, out);
        } else {
            let name = match (is_exif_sub, tag_id) {
                (false, 0x010F) => Some("Make"),
                (false, 0x0110) => Some("Model"),
                (false, 0x0112) => Some("Orientation"),
                (false, 0x0131) => Some("Software"),
                (false, 0x0132) => Some("DateTime"),
                (true, 0x829A) => Some("ExposureTime"),
                (true, 0x829D) => Some("FNumber"),
                (true, 0x8827) => Some("ISOSpeedRatings"),
                (true, 0xA002) => Some("PixelXDimension"),
                (true, 0xA003) => Some("PixelYDimension"),
                _ => None,
            };
            if let Some(label) = name {
                let formatted = match field_type {
                    2 => {
                        // ASCII string
                        let src = if value_count <= 4 {
                            val_bytes.get(..value_count).unwrap_or(&[])
                        } else {
                            tiff.get(val_off..val_off.saturating_add(value_count))
                                .unwrap_or(&[])
                        };
                        String::from_utf8_lossy(src)
                            .trim_end_matches('\0')
                            .trim()
                            .to_owned()
                    }
                    3 => read_u16(val_bytes, 0, le).to_string(),
                    4 => read_u32(val_bytes, 0, le).to_string(),
                    5 => {
                        let num = read_u32(tiff, val_off, le);
                        let den = read_u32(tiff, val_off + 4, le);
                        if den == 0 {
                            format!("{num}")
                        } else if tag_id == 0x829D {
                            format!("f/{:.1}", f64::from(num) / f64::from(den))
                        } else {
                            format!("{num}/{den}")
                        }
                    }
                    _ => String::new(),
                };
                if !formatted.is_empty() {
                    out.push(tag(label, formatted));
                }
            }
        }
        pos += 12;
    }
}

fn read_u16(b: &[u8], off: usize, le: bool) -> u16 {
    let pair = [
        b.get(off).copied().unwrap_or(0),
        b.get(off + 1).copied().unwrap_or(0),
    ];
    if le {
        u16::from_le_bytes(pair)
    } else {
        u16::from_be_bytes(pair)
    }
}

fn read_u32(b: &[u8], off: usize, le: bool) -> u32 {
    let arr = [
        b.get(off).copied().unwrap_or(0),
        b.get(off + 1).copied().unwrap_or(0),
        b.get(off + 2).copied().unwrap_or(0),
        b.get(off + 3).copied().unwrap_or(0),
    ];
    if le {
        u32::from_le_bytes(arr)
    } else {
        u32::from_be_bytes(arr)
    }
}

fn read_be_u16(b: &[u8], off: usize) -> u16 {
    read_u16(b, off, false)
}
fn read_be_u32(b: &[u8], off: usize) -> u32 {
    read_u32(b, off, false)
}
fn read_le_u16(b: &[u8], off: usize) -> u16 {
    read_u16(b, off, true)
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn syntect_highlights_rust_source() {
        let out = highlight_code("main.rs", "fn main() { let x = 42; }", true);
        assert_eq!(out.language, "Rust");
        assert!(out.html.contains("style="));
        assert!(!out.html.contains("background-color"));
        assert!(out.html.contains("syntect-ln"));
        assert!(out.html.contains("fn"));
        assert_eq!(out.line_count, 1);
    }

    #[test]
    fn parses_png_ihdr_dimensions() {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&1920u32.to_be_bytes());
        png.extend_from_slice(&1080u32.to_be_bytes());
        png.push(8); // bit depth
        png.push(6); // RGBA
        let tags = inspect_image_metadata(&png);
        assert!(tags.iter().any(|t| t.tag == "Format" && t.value == "PNG"));
        assert!(
            tags.iter()
                .any(|t| t.tag == "Dimensions" && t.value == "1920 × 1080 px")
        );
        assert!(
            tags.iter()
                .any(|t| t.tag == "Color Type" && t.value == "RGBA")
        );
    }

    #[test]
    fn parses_jpeg_app1_exif_make_and_model() {
        let mut tiff = Vec::new();
        tiff.extend_from_slice(b"II");
        tiff.extend_from_slice(&42u16.to_le_bytes());
        tiff.extend_from_slice(&8u32.to_le_bytes()); // IFD0 offset
        tiff.extend_from_slice(&1u16.to_le_bytes()); // 1 entry
        // Tag 0x010F Make, ASCII (2), count 5, offset 26
        tiff.extend_from_slice(&0x010Fu16.to_le_bytes());
        tiff.extend_from_slice(&2u16.to_le_bytes());
        tiff.extend_from_slice(&5u32.to_le_bytes());
        tiff.extend_from_slice(&26u32.to_le_bytes());
        tiff.extend_from_slice(&0u32.to_le_bytes()); // next IFD
        tiff.extend_from_slice(b"Sony\0");

        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend_from_slice(&tiff);
        let mut jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        jpeg.extend_from_slice(&u16::try_from(app1.len() + 2).unwrap().to_be_bytes());
        jpeg.extend_from_slice(&app1);
        jpeg.extend_from_slice(&[0xFF, 0xD9]);

        let tags = inspect_image_metadata(&jpeg);
        assert!(tags.iter().any(|t| t.tag == "Format" && t.value == "JPEG"));
        assert!(tags.iter().any(|t| t.tag == "Make" && t.value == "Sony"));
    }
}
