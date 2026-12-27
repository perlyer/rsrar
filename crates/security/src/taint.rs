//! Cross-platform Mark-of-the-Web / Quarantine provenance reading and propagation.

use std::fs::File;
use std::path::Path;

use rsrar_core::TaintOrigin;

/// Reads any OS quarantine or origin metadata attached to `archive_path`.
#[must_use]
pub fn read_taint_origin(archive_path: &Path) -> Option<TaintOrigin> {
    #[cfg(target_os = "macos")]
    {
        if let Ok(Some(bytes)) = xattr::get(archive_path, "com.apple.quarantine") {
            let text = String::from_utf8_lossy(&bytes).into_owned();
            return Some(TaintOrigin {
                zone_id: 3,
                host_url: None,
                referrer_url: None,
                macos_quarantine: Some(text),
            });
        }
        None
    }
    #[cfg(target_os = "linux")]
    {
        let origin = xattr::get(archive_path, "user.xdg.origin.url")
            .ok()
            .flatten()
            .map(|b| String::from_utf8_lossy(&b).into_owned());
        let referrer = xattr::get(archive_path, "user.xdg.referrer.url")
            .ok()
            .flatten()
            .map(|b| String::from_utf8_lossy(&b).into_owned());
        if origin.is_some() || referrer.is_some() {
            Some(TaintOrigin {
                zone_id: 3,
                host_url: origin,
                referrer_url: referrer,
                macos_quarantine: None,
            })
        } else {
            None
        }
    }
    #[cfg(target_os = "windows")]
    {
        let mut ads_path = archive_path.as_os_str().to_os_string();
        ads_path.push(":Zone.Identifier");
        let text = std::fs::read_to_string(Path::new(&ads_path)).ok()?;
        let mut zone_id = 0u8;
        let mut host_url = None;
        let mut referrer_url = None;
        for line in text.lines() {
            let trimmed = line.trim();
            if let Some(v) = trimmed.strip_prefix("ZoneId=") {
                zone_id = v.parse::<u8>().unwrap_or(3);
            } else if let Some(v) = trimmed.strip_prefix("HostUrl=") {
                host_url = Some(v.to_owned());
            } else if let Some(v) = trimmed.strip_prefix("ReferrerUrl=") {
                referrer_url = Some(v.to_owned());
            }
        }
        if zone_id >= 3 || host_url.is_some() {
            Some(TaintOrigin {
                zone_id: zone_id.max(3),
                host_url,
                referrer_url,
                macos_quarantine: None,
            })
        } else {
            None
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = archive_path;
        None
    }
}

/// Stamps `origin` directly onto an already-open destination temp file handle
/// **before** applying `Read-Only` attributes and **before** atomic `rename`.
///
/// Returns `Ok(true)` if applied, `Ok(false)` if filesystem lacks xattr/ADS support.
///
/// # Errors
/// Returns an `std::io::Error` only on unexpected non-ENOTSUP failures.
pub fn stamp_taint_on_file(
    file: &File,
    temp_path_hint: &Path,
    origin: &TaintOrigin,
) -> std::io::Result<bool> {
    #[cfg(target_os = "macos")]
    {
        use xattr::FileExt;
        let q = origin
            .macos_quarantine
            .as_deref()
            .unwrap_or("0081;00000000;rsrar;");
        match file.set_xattr("com.apple.quarantine", q.as_bytes()) {
            Ok(()) => Ok(true),
            Err(e) if is_unsupported_xattr(&e) => Ok(false),
            Err(e) => match xattr::set(temp_path_hint, "com.apple.quarantine", q.as_bytes()) {
                Ok(()) => Ok(true),
                Err(e2) if is_unsupported_xattr(&e2) => Ok(false),
                Err(_) => Err(e),
            },
        }
    }
    #[cfg(target_os = "linux")]
    {
        use xattr::FileExt;
        let mut applied = false;
        if let Some(host) = &origin.host_url {
            match file.set_xattr("user.xdg.origin.url", host.as_bytes()) {
                Ok(()) => applied = true,
                Err(e) if is_unsupported_xattr(&e) => return Ok(false),
                Err(e) => {
                    match xattr::set(temp_path_hint, "user.xdg.origin.url", host.as_bytes()) {
                        Ok(()) => applied = true,
                        Err(e2) if is_unsupported_xattr(&e2) => return Ok(false),
                        Err(_) => return Err(e),
                    }
                }
            }
        }
        if let Some(ref_url) = &origin.referrer_url {
            match file.set_xattr("user.xdg.referrer.url", ref_url.as_bytes()) {
                Ok(()) => applied = true,
                Err(e) if is_unsupported_xattr(&e) => return Ok(false),
                Err(e) => {
                    match xattr::set(temp_path_hint, "user.xdg.referrer.url", ref_url.as_bytes()) {
                        Ok(()) => applied = true,
                        Err(e2) if is_unsupported_xattr(&e2) => return Ok(false),
                        Err(_) => return Err(e),
                    }
                }
            }
        }
        Ok(applied)
    }
    #[cfg(target_os = "windows")]
    {
        use std::fmt::Write as _;
        let _ = file;
        let mut body = format!("[ZoneTransfer]\r\nZoneId={}\r\n", origin.zone_id.max(3));
        if let Some(ref_url) = &origin.referrer_url {
            let _ = write!(body, "ReferrerUrl={ref_url}\r\n");
        }
        if let Some(host) = &origin.host_url {
            let _ = write!(body, "HostUrl={host}\r\n");
        }
        let mut ads_path = temp_path_hint.as_os_str().to_os_string();
        ads_path.push(":Zone.Identifier");
        match std::fs::write(Path::new(&ads_path), body) {
            Ok(()) => Ok(true),
            Err(e) if e.kind() == std::io::ErrorKind::Unsupported => Ok(false),
            Err(e) => Err(e),
        }
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = (file, temp_path_hint, origin);
        Ok(false)
    }
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn is_unsupported_xattr(err: &std::io::Error) -> bool {
    err.raw_os_error()
        .is_some_and(|code| code == libc::ENOTSUP || code == libc::EOPNOTSUPP)
}
