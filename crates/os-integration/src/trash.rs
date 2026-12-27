//! Native OS Trash / Recycle Bin implementation replacing archived `trash` crate.
//!
//! - macOS: `NSFileManager::trashItemAtURL:resultingItemURL:error:` (`objc2-foundation`)
//! - Linux: FreeDesktop.org Trash spec v1.0 (`$XDG_DATA_HOME/Trash/{files,info}`)
//! - Windows: COM `IFileOperation::DeleteItem` (`FOF_ALLOWUNDO`) with `SHFileOperationW` fallback

use std::path::Path;

use rsrar_core::CoreError;

/// Moves `path` to the OS Trash / Recycle Bin safely without permanent unlink.
///
/// Uses `symlink_metadata` so symlinks themselves are trashed without dereferencing targets.
pub fn move_to_trash(path: &Path) -> Result<(), CoreError> {
    if path.symlink_metadata().is_err() {
        return Err(CoreError::NotFound(path.display().to_string()));
    }
    #[cfg(target_os = "macos")]
    {
        move_to_trash_macos(path)
    }
    #[cfg(target_os = "linux")]
    {
        move_to_trash_linux(path)
    }
    #[cfg(target_os = "windows")]
    {
        move_to_trash_windows(path)
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = path;
        Err(CoreError::Unsupported(
            "native trash backend unavailable on this target".to_owned(),
        ))
    }
}

/// Encodes a path as double-NUL-terminated UTF-16LE (required by Win32 `SHFILEOPSTRUCTW`).
pub fn encode_double_nul_utf16(path: &str) -> Vec<u16> {
    let mut out: Vec<u16> = path.encode_utf16().collect();
    out.push(0);
    out.push(0);
    out
}

/// Canonicalizes only the parent directory so symlinks retain their own path.
#[cfg(any(target_os = "macos", target_os = "linux", target_os = "windows"))]
fn absolute_without_following_leaf(path: &Path) -> std::path::PathBuf {
    let Some(name) = path.file_name() else {
        return path.to_path_buf();
    };
    let parent = path.parent().filter(|p| !p.as_os_str().is_empty());
    match parent {
        Some(p) => p
            .canonicalize()
            .unwrap_or_else(|_| p.to_path_buf())
            .join(name),
        None => std::env::current_dir().map_or_else(|_| path.to_path_buf(), |cwd| cwd.join(name)),
    }
}

#[cfg(target_os = "macos")]
fn move_to_trash_macos(path: &Path) -> Result<(), CoreError> {
    use objc2_foundation::{NSFileManager, NSString, NSURL};

    let abs = absolute_without_following_leaf(path);
    let path_str = abs
        .to_str()
        .ok_or_else(|| CoreError::InvalidArgument("non-UTF8 path for Trash".to_owned()))?;
    let ns_path = NSString::from_str(path_str);
    let url = NSURL::fileURLWithPath(&ns_path);
    let fm = NSFileManager::defaultManager();
    fm.trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|e| CoreError::Io(std::io::Error::other(format!("NSFileManager trash: {e}"))))?;
    Ok(())
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code, clippy::upper_case_acronyms)]
fn move_to_trash_windows(path: &Path) -> Result<(), CoreError> {
    use std::ffi::c_void;
    use std::ptr;

    type HRESULT = i32;
    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const CLSCTX_ALL: u32 = 0x17;
    const FO_DELETE: u32 = 3;
    const FOF_SILENT: u32 = 0x0004;
    const FOF_NOCONFIRMATION: u32 = 0x0010;
    const FOF_ALLOWUNDO: u32 = 0x0040;
    const FOF_NOERRORUI: u32 = 0x0400;
    const FOFX_ADDUNDORECORD: u32 = 0x2000_0000;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct GUID {
        data1: u32,
        data2: u16,
        data3: u16,
        data4: [u8; 8],
    }
    static CLSID_FILE_OPERATION: GUID = GUID {
        data1: 0x3AD0_5575,
        data2: 0x8857,
        data3: 0x4850,
        data4: [0x92, 0x77, 0x11, 0xB8, 0x5B, 0xDB, 0x8E, 0x09],
    };
    static IID_IFILE_OPERATION: GUID = GUID {
        data1: 0x947A_AB5F,
        data2: 0x0A5C,
        data3: 0x4C13,
        data4: [0xB4, 0xD6, 0x4B, 0xF7, 0x83, 0x6F, 0xC9, 0xF8],
    };
    static IID_ISHELL_ITEM: GUID = GUID {
        data1: 0x4382_6D1E,
        data2: 0xE718,
        data3: 0x42EE,
        data4: [0xBC, 0x55, 0xA1, 0xE2, 0x61, 0xC3, 0x7B, 0xFE],
    };

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct IUnknownVtbl {
        _qi: *const c_void,
        _add_ref: *const c_void,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct IFileOperationVtbl {
        base: IUnknownVtbl,
        _advise: *const c_void,
        _unadvise: *const c_void,
        set_operation_flags: unsafe extern "system" fn(*mut c_void, u32) -> HRESULT,
        _set_progress_message: *const c_void,
        _set_progress_dialog: *const c_void,
        _set_properties: *const c_void,
        _set_owner_window: *const c_void,
        _apply_properties_to_item: *const c_void,
        _apply_properties_to_items: *const c_void,
        _rename_item: *const c_void,
        _rename_items: *const c_void,
        _move_item: *const c_void,
        _move_items: *const c_void,
        _copy_item: *const c_void,
        _copy_items: *const c_void,
        delete_item: unsafe extern "system" fn(*mut c_void, *mut c_void, *mut c_void) -> HRESULT,
        _delete_items: *const c_void,
        _new_item: *const c_void,
        perform_operations: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    }

    #[repr(C)]
    struct SHFILEOPSTRUCTW {
        hwnd: *mut c_void,
        w_func: u32,
        p_from: *const u16,
        p_to: *const u16,
        f_flags: u16,
        f_any_ops_aborted: i32,
        h_name_mappings: *mut c_void,
        lpsz_progress_title: *const u16,
    }

    // SAFETY: Standard Win32 ole32 COM initialization and activation FFI declarations.
    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(reserved: *mut c_void, init: u32) -> HRESULT;
        fn CoUninitialize();
        fn CoCreateInstance(
            rclsid: *const GUID,
            outer: *mut c_void,
            ctx: u32,
            riid: *const GUID,
            out: *mut *mut c_void,
        ) -> HRESULT;
    }
    // SAFETY: Standard Win32 shell32 Recycle Bin shell item FFI declarations.
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHCreateItemFromParsingName(
            path: *const u16,
            pbc: *mut c_void,
            riid: *const GUID,
            out: *mut *mut c_void,
        ) -> HRESULT;
        fn SHFileOperationW(op: *mut SHFILEOPSTRUCTW) -> i32;
    }

    let abs = absolute_without_following_leaf(path);
    let abs_str = abs.to_string_lossy();
    let stripped = if let Some(unc) = abs_str.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else if let Some(rest) = abs_str.strip_prefix(r"\\?\") {
        rest.to_owned()
    } else {
        abs_str.into_owned()
    };
    let wide = encode_double_nul_utf16(&stripped);

    // SAFETY: Standard COM IFileOperation deletion with FOF_ALLOWUNDO (Recycle Bin).
    unsafe {
        let co_hr = CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED);
        let mut fop: *mut c_void = ptr::null_mut();
        let mut ok = false;
        if CoCreateInstance(
            &raw const CLSID_FILE_OPERATION,
            ptr::null_mut(),
            CLSCTX_ALL,
            &raw const IID_IFILE_OPERATION,
            &raw mut fop,
        ) >= 0
            && !fop.is_null()
        {
            let mut item: *mut c_void = ptr::null_mut();
            if SHCreateItemFromParsingName(
                wide.as_ptr(),
                ptr::null_mut(),
                &raw const IID_ISHELL_ITEM,
                &raw mut item,
            ) >= 0
                && !item.is_null()
            {
                let vtbl = *(*(fop.cast::<*const IFileOperationVtbl>()));
                let flags = FOF_ALLOWUNDO
                    | FOF_NOCONFIRMATION
                    | FOF_NOERRORUI
                    | FOF_SILENT
                    | FOFX_ADDUNDORECORD;
                if (vtbl.set_operation_flags)(fop, flags) >= 0
                    && (vtbl.delete_item)(fop, item, ptr::null_mut()) >= 0
                    && (vtbl.perform_operations)(fop) >= 0
                {
                    ok = true;
                }
                let ivtbl = *(*(item.cast::<*const IUnknownVtbl>()));
                (ivtbl.release)(item);
            }
            let vtbl = *(*(fop.cast::<*const IFileOperationVtbl>()));
            (vtbl.base.release)(fop);
        }
        if co_hr >= 0 {
            CoUninitialize();
        }
        if ok {
            return Ok(());
        }

        // Fallback: SHFileOperationW with FOF_ALLOWUNDO.
        let mut op = SHFILEOPSTRUCTW {
            hwnd: ptr::null_mut(),
            w_func: FO_DELETE,
            p_from: wide.as_ptr(),
            p_to: ptr::null(),
            f_flags: u16::try_from(FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT)
                .unwrap_or(0x0040),
            f_any_ops_aborted: 0,
            h_name_mappings: ptr::null_mut(),
            lpsz_progress_title: ptr::null(),
        };
        let rc = SHFileOperationW(&raw mut op);
        if rc == 0 && op.f_any_ops_aborted == 0 {
            Ok(())
        } else {
            Err(CoreError::Io(std::io::Error::other(format!(
                "SHFileOperationW failed with code {rc} (aborted={})",
                op.f_any_ops_aborted
            ))))
        }
    }
}

/// Builds FreeDesktop `.trashinfo` metadata content (also testable on macOS/Windows).
pub fn format_freedesktop_trashinfo(abs_path: &Path, iso_datetime: &str) -> String {
    let encoded = percent_encode_path(&abs_path.to_string_lossy());
    format!("[Trash Info]\nPath={encoded}\nDeletionDate={iso_datetime}\n")
}

fn percent_encode_path(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for b in input.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'/' | b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            use std::fmt::Write;
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

#[cfg(target_os = "linux")]
fn move_to_trash_linux(path: &Path) -> Result<(), CoreError> {
    use std::io::Write;
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(std::path::PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME").map(|h| std::path::PathBuf::from(h).join(".local/share"))
        })
        .ok_or_else(|| CoreError::Io(std::io::Error::other("HOME/XDG_DATA_HOME unset")))?;

    let files_dir = data_home.join("Trash/files");
    let info_dir = data_home.join("Trash/info");
    std::fs::create_dir_all(&files_dir)?;
    std::fs::create_dir_all(&info_dir)?;

    let abs = absolute_without_following_leaf(path);
    let base_name = abs.file_name().and_then(|s| s.to_str()).unwrap_or("item");
    let now = time::OffsetDateTime::now_utc();
    let dt = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        now.year(),
        u8::from(now.month()),
        now.day(),
        now.hour(),
        now.minute(),
        now.second()
    );
    let trashinfo = format_freedesktop_trashinfo(&abs, &dt);

    // Atomically reserve a unique `.trashinfo` file with `create_new(true)` to prevent TOCTOU races.
    let mut dest_name = base_name.to_owned();
    let mut counter = 2u32;
    let info_path = loop {
        let candidate_info = info_dir.join(format!("{dest_name}.trashinfo"));
        let candidate_dst = files_dir.join(&dest_name);
        if candidate_dst.symlink_metadata().is_ok() {
            dest_name = format!("{base_name}.{counter}");
            counter = counter.saturating_add(1);
            continue;
        }
        match std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&candidate_info)
        {
            Ok(mut f) => {
                if let Err(e) = f.write_all(trashinfo.as_bytes()) {
                    let _ = std::fs::remove_file(&candidate_info);
                    return Err(e.into());
                }
                break candidate_info;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                dest_name = format!("{base_name}.{counter}");
                counter = counter.saturating_add(1);
            }
            Err(e) => return Err(e.into()),
        }
    };
    let dst_path = files_dir.join(&dest_name);
    if let Err(err) = std::fs::rename(&abs, &dst_path) {
        if err.raw_os_error() == Some(libc::EXDEV) {
            let lmd = abs.symlink_metadata()?;
            let copy_res = if lmd.file_type().is_symlink() {
                let target = std::fs::read_link(&abs)?;
                std::os::unix::fs::symlink(&target, &dst_path)
                    .and_then(|()| std::fs::remove_file(&abs))
            } else if lmd.is_dir() {
                copy_dir_recursive(&abs, &dst_path).and_then(|()| std::fs::remove_dir_all(&abs))
            } else {
                std::fs::copy(&abs, &dst_path)
                    .map(|_| ())
                    .and_then(|()| std::fs::remove_file(&abs))
            };
            if let Err(e) = copy_res {
                let _ = std::fs::remove_file(&info_path);
                let _ = std::fs::remove_file(&dst_path);
                let _ = std::fs::remove_dir_all(&dst_path);
                return Err(e.into());
            }
        } else {
            let _ = std::fs::remove_file(&info_path);
            return Err(err.into());
        }
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let target = dst.join(entry.file_name());
        let ft = entry.file_type()?;
        if ft.is_symlink() {
            let link_target = std::fs::read_link(entry.path())?;
            std::os::unix::fs::symlink(link_target, target)?;
        } else if ft.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn formats_freedesktop_trashinfo_properly() {
        let info = format_freedesktop_trashinfo(
            Path::new("/home/user/My File.zip"),
            "2026-12-25T12:00:00",
        );
        assert!(info.contains("[Trash Info]"));
        assert!(info.contains("Path=/home/user/My%20File.zip"));
        assert!(info.contains("DeletionDate=2026-12-25T12:00:00"));
    }

    #[test]
    fn encodes_double_nul_utf16_for_shfileoperationw() {
        let wide = encode_double_nul_utf16(r"C:\Temp\a.zip");
        assert!(wide.ends_with(&[0, 0]));
        assert_eq!(
            String::from_utf16(&wide[..wide.len() - 2]).unwrap(),
            r"C:\Temp\a.zip"
        );
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_moves_temp_file_to_trash() {
        let td = tempfile::tempdir().unwrap();
        let file = td.path().join("rsrar_trash_smoke.txt");
        std::fs::write(&file, b"bye").unwrap();
        move_to_trash(&file).unwrap();
        assert!(!file.exists());
    }
}
