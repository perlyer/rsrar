//! Zero-tolerance canonical archive path sanitizer.

use std::path::{Path, PathBuf};

use rsrar_core::{CoreError, SecurityViolation};
use unicode_normalization::UnicodeNormalization;

/// Maximum permitted directory nesting depth to prevent stack/path exhaustion.
pub const MAX_PATH_DEPTH: usize = 128;

/// Validated relative path guaranteed free of traversal, control chars, BiDi overrides,
/// drive/UNC prefixes, NTFS ADS colons, and reserved DOS device names.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SafeRelativePath {
    components: Vec<String>,
}

impl SafeRelativePath {
    /// Returns the validated path components.
    #[must_use]
    pub fn components(&self) -> &[String] {
        &self.components
    }

    /// Returns `true` if normalization produced an empty path (e.g., `.` or `/`).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.components.is_empty()
    }

    /// Returns the normalized POSIX-style string (`a/b/c`).
    #[must_use]
    pub fn as_posix(&self) -> String {
        self.components.join("/")
    }

    /// Converts to a relative [`PathBuf`].
    #[must_use]
    pub fn to_path_buf(&self) -> PathBuf {
        let mut pb = PathBuf::new();
        for seg in &self.components {
            pb.push(seg);
        }
        pb
    }

    /// Returns the parent directory components and final file name.
    #[must_use]
    pub fn split_parent_and_name(&self) -> Option<(&[String], &str)> {
        let (last, parent) = self.components.split_last()?;
        Some((parent, last.as_str()))
    }

    /// Strips leading path segments (`--strip-components`).
    #[must_use]
    pub fn strip_prefix_components(&self, count: usize) -> Option<Self> {
        if count >= self.components.len() {
            return None;
        }
        self.components.get(count..).map(|slice| Self {
            components: slice.to_vec(),
        })
    }

    /// Checks whether joining a relative target from this symlink path stays inside root.
    #[must_use]
    pub fn resolves_within_root(&self, target: &str) -> bool {
        if target.is_empty() || target.starts_with('/') || target.starts_with('\\') {
            return false;
        }
        if has_control_or_bidi(target) || has_windows_drive_or_unc(target) {
            return false;
        }
        // Start depth at the parent directory of this symlink.
        let mut depth = self.components.len().saturating_sub(1);
        for raw_seg in target.split(['/', '\\']) {
            if raw_seg.is_empty() || raw_seg == "." {
                continue;
            }
            if raw_seg.contains(':') {
                return false;
            }
            if raw_seg == ".." {
                if depth == 0 {
                    return false;
                }
                depth -= 1;
            } else {
                depth += 1;
                if depth > MAX_PATH_DEPTH {
                    return false;
                }
            }
        }
        true
    }

    /// Reconstructs a `SafeRelativePath` from an existing relative `Path` (internal helper).
    #[must_use]
    pub fn from_parent_and_name(parent: &[String], name: &str) -> Self {
        let mut components = Vec::with_capacity(parent.len() + 1);
        components.extend(parent.iter().cloned());
        components.push(name.to_owned());
        Self { components }
    }

    /// Returns a display hint for a [`Path`].
    #[must_use]
    pub fn join_under(&self, root: &Path) -> PathBuf {
        let mut out = root.to_path_buf();
        for seg in &self.components {
            out.push(seg);
        }
        out
    }
}

fn is_bidi_char(c: char) -> bool {
    matches!(c, '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

fn has_control_or_bidi(s: &str) -> bool {
    s.chars().any(is_control_char) || s.chars().any(is_bidi_char)
}

fn is_control_char(c: char) -> bool {
    let code = c as u32;
    code < 0x20 || (0x7F..=0x9F).contains(&code)
}

fn has_windows_drive_or_unc(s: &str) -> bool {
    if s.starts_with(r"\\?\")
        || s.starts_with(r"\\.\")
        || s.starts_with(r"\\")
        || s.starts_with("//")
    {
        return true;
    }
    let bytes = s.as_bytes();
    matches!(
        (bytes.first(), bytes.get(1)),
        (Some(letter), Some(b':')) if letter.is_ascii_alphabetic()
    )
}

fn is_reserved_dos_device(segment: &str) -> bool {
    // Strip trailing dots/spaces both before and after splitting extension (blocks "NUL.txt", "aux .txt").
    let trimmed = segment.trim_end_matches(['.', ' ']);
    let stem = trimmed
        .split('.')
        .next()
        .unwrap_or(trimmed)
        .trim_end_matches(' ');
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON"
            | "PRN"
            | "AUX"
            | "NUL"
            | "CONIN$"
            | "CONOUT$"
            | "COM1"
            | "COM2"
            | "COM3"
            | "COM4"
            | "COM5"
            | "COM6"
            | "COM7"
            | "COM8"
            | "COM9"
            | "LPT1"
            | "LPT2"
            | "LPT3"
            | "LPT4"
            | "LPT5"
            | "LPT6"
            | "LPT7"
            | "LPT8"
            | "LPT9"
    )
}

/// Validates and normalizes an untrusted archive entry path according to ADR 0003.
///
/// # Errors
/// Returns [`CoreError::Security`] on any traversal, spoofing, device, or ADS violation.
pub fn sanitize_archive_path(raw_decoded: &str) -> Result<SafeRelativePath, CoreError> {
    if raw_decoded.chars().any(is_control_char) {
        return Err(SecurityViolation::ControlCharInPath {
            path: raw_decoded.escape_debug().to_string(),
        }
        .into());
    }

    if raw_decoded.chars().any(is_bidi_char) {
        return Err(SecurityViolation::BidiSpoofing {
            path: raw_decoded.escape_debug().to_string(),
        }
        .into());
    }

    let normalized: String = raw_decoded.nfc().collect();

    if has_windows_drive_or_unc(&normalized) {
        return Err(SecurityViolation::ForbiddenPrefix { path: normalized }.into());
    }

    let mut stack: Vec<String> = Vec::new();
    for raw_seg in normalized.split(['/', '\\']) {
        if raw_seg.is_empty() || raw_seg == "." {
            continue;
        }
        if raw_seg == ".." {
            if stack.pop().is_none() {
                return Err(SecurityViolation::PathTraversal { path: normalized }.into());
            }
            continue;
        }
        if raw_seg.contains(':') {
            return Err(SecurityViolation::AlternateDataStream { path: normalized }.into());
        }
        if is_reserved_dos_device(raw_seg) {
            return Err(SecurityViolation::ReservedDeviceName {
                name: raw_seg.to_owned(),
            }
            .into());
        }
        // Prevent Win32 trailing dot/space silent truncation collisions ("folder. " -> "folder").
        let clean = if raw_seg.ends_with(['.', ' ']) {
            let trimmed = raw_seg.trim_end_matches(['.', ' ']);
            if trimmed.is_empty() {
                return Err(SecurityViolation::PathTraversal { path: normalized }.into());
            }
            format!("{trimmed}_")
        } else {
            raw_seg.to_owned()
        };
        stack.push(clean);
        if stack.len() > MAX_PATH_DEPTH {
            return Err(SecurityViolation::PathDepthExceeded {
                depth: stack.len(),
                limit: MAX_PATH_DEPTH,
            }
            .into());
        }
    }

    Ok(SafeRelativePath { components: stack })
}

/// Returns `true` if `path` represents OS metadata junk (`__MACOSX`, `.DS_Store`, `Thumbs.db`).
#[must_use]
pub fn is_os_junk_path(path: &str) -> bool {
    let mut parts = path.split(['/', '\\']).filter(|s| !s.is_empty());
    let Some(first) = parts.next() else {
        return false;
    };
    if first == "__MACOSX" {
        return true;
    }
    let last = path
        .split(['/', '\\'])
        .rfind(|s| !s.is_empty())
        .unwrap_or(first);
    matches!(last, ".DS_Store" | "Thumbs.db" | "desktop.ini") || last.starts_with("._")
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn accepts_normal_paths() {
        let p = sanitize_archive_path("project/src/main.rs").unwrap();
        assert_eq!(p.as_posix(), "project/src/main.rs");

        let p2 = sanitize_archive_path("./a/b/../c.txt").unwrap();
        assert_eq!(p2.as_posix(), "a/c.txt");

        let p3 = sanitize_archive_path("dir/file. ").unwrap();
        assert_eq!(p3.as_posix(), "dir/file_");
    }

    #[test]
    fn blocks_traversal_and_backslashes() {
        for bad in [
            "../evil.sh",
            "a/../../evil.sh",
            r"foo\..\..\bar",
            r"..\..\windows\system32\cmd.exe",
        ] {
            let err = sanitize_archive_path(bad).unwrap_err();
            assert!(matches!(
                err,
                CoreError::Security(SecurityViolation::PathTraversal { .. })
            ));
        }
    }

    #[test]
    fn blocks_control_bidi_unc_ads_and_dos_devices() {
        assert!(matches!(
            sanitize_archive_path("a\0b.txt"),
            Err(CoreError::Security(
                SecurityViolation::ControlCharInPath { .. }
            ))
        ));
        assert!(matches!(
            sanitize_archive_path("invoice_\u{202E}fdp.exe"),
            Err(CoreError::Security(SecurityViolation::BidiSpoofing { .. }))
        ));
        assert!(matches!(
            sanitize_archive_path(r"\\?\C:\Windows\evil.dll"),
            Err(CoreError::Security(
                SecurityViolation::ForbiddenPrefix { .. }
            ))
        ));
        assert!(matches!(
            sanitize_archive_path("C:/Users/me/file.txt"),
            Err(CoreError::Security(
                SecurityViolation::ForbiddenPrefix { .. }
            ))
        ));
        assert!(matches!(
            sanitize_archive_path("file.txt:Zone.Identifier"),
            Err(CoreError::Security(
                SecurityViolation::AlternateDataStream { .. }
            ))
        ));
        for dev in ["NUL.txt", "CON", "COM1.tar.gz", "lpt9.log", "aux .txt"] {
            assert!(matches!(
                sanitize_archive_path(dev),
                Err(CoreError::Security(
                    SecurityViolation::ReservedDeviceName { .. }
                ))
            ));
        }
    }

    #[test]
    fn symlink_root_containment() {
        let link = sanitize_archive_path("a/b/link").unwrap();
        assert!(link.resolves_within_root("../file.txt"));
        assert!(link.resolves_within_root("../../in_root.txt"));
        assert!(link.resolves_within_root("sub/target.txt"));
        assert!(!link.resolves_within_root("../../../escape.txt"));
        assert!(!link.resolves_within_root("/etc/passwd"));
        assert!(!link.resolves_within_root(r"C:\secret"));
        assert!(!link.resolves_within_root(r"\\server\share\evil"));
    }

    #[test]
    fn blocks_del_and_c1_control_chars() {
        for bad in ["foo\x7fbar.txt", "foo\u{0085}bar.txt", "foo\u{009B}bar.txt"] {
            assert!(matches!(
                sanitize_archive_path(bad),
                Err(CoreError::Security(
                    SecurityViolation::ControlCharInPath { .. }
                ))
            ));
        }
    }

    proptest! {
        #[test]
        fn sanitizer_never_emits_unsafe_components(input in ".*") {
            if let Ok(safe) = sanitize_archive_path(&input) {
                prop_assert!(safe.components().len() <= MAX_PATH_DEPTH);
                for seg in safe.components() {
                    prop_assert!(!seg.is_empty());
                    prop_assert_ne!(seg, "..");
                    prop_assert_ne!(seg, ".");
                    prop_assert!(!seg.contains('/'));
                    prop_assert!(!seg.contains('\\'));
                    prop_assert!(!seg.contains(':'));
                    prop_assert!(!seg.contains('\0'));
                    prop_assert!(!is_reserved_dos_device(seg));
                }
            }
        }
    }
}
