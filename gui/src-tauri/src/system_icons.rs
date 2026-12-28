//! Native OS file & folder icon provider cached in memory and served over `rsrar-preview://`.

use crate::state::AppState;

/// Pre-warms frequently seen OS file & folder icons at startup so browsing stays cache-hit fast.
pub fn prewarm_common_icons(state: &AppState) {
    const COMMON_KEYS: &[&str] = &[
        "dir", "file", "rar", "zip", "7z", "tar", "gz", "zst", "xz", "rs", "toml", "json", "yaml",
        "yml", "md", "txt", "png", "jpg", "svg", "csv", "ts", "tsx", "js", "css", "html", "py",
        "pdf", "lock",
    ];
    for &key in COMMON_KEYS {
        let _ = get_system_icon_png(state, key);
    }
}

const APP_ICON_PNG: &[u8] = include_bytes!("../icons/128x128@2x.png");

/// Sets the macOS Dock icon explicitly so unbundled release runs never show a generic folder icon.
#[cfg(target_os = "macos")]
pub fn apply_macos_dock_icon() {
    use objc2::AnyThread;
    use objc2_app_kit::{NSApplication, NSImage};
    use objc2_foundation::NSData;

    let Some(mtm) = objc2::MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    let data = NSData::with_bytes(APP_ICON_PNG);
    if let Some(img) = NSImage::initWithData(NSImage::alloc(), &data) {
        #[allow(unsafe_code)]
        // SAFETY: `app` is the live main-thread `NSApplication` singleton and `img` is a valid `NSImage`.
        unsafe {
            app.setApplicationIconImage(Some(&img));
        }
    }
}

/// Returns a PNG-encoded system icon for `"app"`, `"dir"`, or a lowercase file extension (e.g. `"rar"`, `"zip"`, `"rs"`).
pub fn get_system_icon_png(state: &AppState, key: &str) -> Option<Vec<u8>> {
    if key == "app" {
        return Some(APP_ICON_PNG.to_vec());
    }
    if let Some(cached) = state.icon_cache.lock().get(key).cloned() {
        return Some(cached);
    }
    let bytes = fetch_os_icon_png(key)?;
    state
        .icon_cache
        .lock()
        .insert(key.to_owned(), bytes.clone());
    Some(bytes)
}

/// Encodes an 8-bit RGBA image buffer into a valid PNG byte vector using pure-Rust zlib and CRC32.
#[cfg(any(target_os = "windows", test))]
fn encode_rgba_png(width: u32, height: u32, rgba: &[u8]) -> Option<Vec<u8>> {
    use std::io::Write;

    use flate2::Compression;
    use flate2::write::ZlibEncoder;

    let row_len = (width as usize).checked_mul(4)?;
    let expected = row_len.checked_mul(height as usize)?;
    if width == 0 || height == 0 || rgba.len() != expected {
        return None;
    }

    let mut raw = Vec::with_capacity(expected.saturating_add(height as usize));
    for row in rgba.chunks_exact(row_len) {
        raw.push(0); // PNG filter type 0 (None)
        raw.extend_from_slice(row);
    }

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::fast());
    encoder.write_all(&raw).ok()?;
    let idat = encoder.finish().ok()?;

    let mut out = Vec::with_capacity(idat.len().saturating_add(64));
    out.extend_from_slice(b"\x89PNG\r\n\x1a\n");

    let mut ihdr = [0u8; 13];
    ihdr[0..4].copy_from_slice(&width.to_be_bytes());
    ihdr[4..8].copy_from_slice(&height.to_be_bytes());
    ihdr[8] = 8; // bit depth
    ihdr[9] = 6; // color type RGBA
    ihdr[10] = 0; // compression method
    ihdr[11] = 0; // filter method
    ihdr[12] = 0; // interlace method
    write_png_chunk(&mut out, *b"IHDR", &ihdr);
    write_png_chunk(&mut out, *b"IDAT", &idat);
    write_png_chunk(&mut out, *b"IEND", &[]);
    Some(out)
}

#[cfg(any(target_os = "windows", test))]
fn write_png_chunk(out: &mut Vec<u8>, chunk_type: [u8; 4], data: &[u8]) {
    let len = u32::try_from(data.len()).unwrap_or(0);
    out.extend_from_slice(&len.to_be_bytes());
    let crc_start = out.len();
    out.extend_from_slice(&chunk_type);
    out.extend_from_slice(data);
    let crc = crc32fast::hash(out.get(crc_start..).unwrap_or(&[]));
    out.extend_from_slice(&crc.to_be_bytes());
}

#[cfg(target_os = "macos")]
fn fetch_os_icon_png(key: &str) -> Option<Vec<u8>> {
    use objc2::AnyThread;
    use objc2_app_kit::{
        NSBitmapImageFileType, NSBitmapImageRep, NSCalibratedRGBColorSpace, NSGraphicsContext,
        NSWorkspace,
    };
    use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

    const ICON_PX: isize = 64;
    const ICON_F64: f64 = 64.0;

    let ws = NSWorkspace::sharedWorkspace();
    let icon = if key == "dir" {
        // Use `/Users` (real directory, not symlink `/tmp`) so Finder does not stamp a link arrow.
        let p = NSString::from_str("/Users");
        ws.iconForFile(&p)
    } else {
        let ext = if key == "file" { "" } else { key };
        let s = NSString::from_str(ext);
        #[allow(deprecated)]
        ws.iconForFileType(&s)
    };

    let alloc = NSBitmapImageRep::alloc();
    // SAFETY: Passing null `planes` instructs AppKit to allocate and own the 64x64x4 RGBA buffer internally.
    #[allow(unsafe_code)]
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            alloc,
            std::ptr::null_mut(),
            ICON_PX,
            ICON_PX,
            8,
            4,
            true,
            false,
            NSCalibratedRGBColorSpace,
            ICON_PX * 4,
            32,
        )
    }?;

    let ctx = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&ctx));
    icon.drawInRect(NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(ICON_F64, ICON_F64),
    ));
    NSGraphicsContext::restoreGraphicsState_class();

    let props = NSDictionary::new();
    // SAFETY: `props` is an empty `NSDictionary` with no invalid property values for PNG encoding.
    #[allow(unsafe_code)]
    let png =
        unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &props) }?;
    Some(png.to_vec())
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code, clippy::upper_case_acronyms, clippy::struct_field_names)]
fn fetch_os_icon_png(key: &str) -> Option<Vec<u8>> {
    use std::ffi::c_void;
    use std::mem::{size_of, zeroed};
    use std::ptr;

    const COINIT_APARTMENTTHREADED: u32 = 0x2;
    const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x10;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
    const SHGFI_ICON: u32 = 0x0000_0100;
    const SHGFI_LARGEICON: u32 = 0x0000_0000;
    const SHGFI_USEFILEATTRIBUTES: u32 = 0x0000_0010;
    const BI_RGB: u32 = 0;
    const DIB_RGB_COLORS: u32 = 0;

    #[repr(C)]
    struct ShFileInfoW {
        h_icon: *mut c_void,
        i_icon: i32,
        dw_attributes: u32,
        sz_display_name: [u16; 260],
        sz_type_name: [u16; 80],
    }

    #[repr(C)]
    struct IconInfo {
        f_icon: i32,
        x_hotspot: u32,
        y_hotspot: u32,
        hbm_mask: *mut c_void,
        hbm_color: *mut c_void,
    }

    #[repr(C)]
    struct Bitmap {
        bm_type: i32,
        bm_width: i32,
        bm_height: i32,
        bm_width_bytes: i32,
        bm_planes: u16,
        bm_bits_pixel: u16,
        bm_bits: *mut c_void,
    }

    #[repr(C)]
    struct BitmapInfoHeader {
        bi_size: u32,
        bi_width: i32,
        bi_height: i32,
        bi_planes: u16,
        bi_bit_count: u16,
        bi_compression: u32,
        bi_size_image: u32,
        bi_x_pels_per_meter: i32,
        bi_y_pels_per_meter: i32,
        bi_clr_used: u32,
        bi_clr_important: u32,
    }

    #[repr(C)]
    struct BitmapInfo {
        bmi_header: BitmapInfoHeader,
        bmi_colors: [u32; 3],
    }

    #[link(name = "ole32")]
    unsafe extern "system" {
        fn CoInitializeEx(pv_reserved: *mut c_void, dw_co_init: u32) -> i32;
        fn CoUninitialize();
    }
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHGetFileInfoW(
            psz_path: *const u16,
            dw_file_attributes: u32,
            psfi: *mut ShFileInfoW,
            cb_file_info: u32,
            u_flags: u32,
        ) -> usize;
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn DestroyIcon(h_icon: *mut c_void) -> i32;
        fn GetIconInfo(h_icon: *mut c_void, piconinfo: *mut IconInfo) -> i32;
        fn GetDC(h_wnd: *mut c_void) -> *mut c_void;
        fn ReleaseDC(h_wnd: *mut c_void, h_dc: *mut c_void) -> i32;
    }
    #[link(name = "gdi32")]
    unsafe extern "system" {
        fn GetObjectW(h_obj: *mut c_void, c: i32, pv: *mut c_void) -> i32;
        fn GetDIBits(
            hdc: *mut c_void,
            hbm: *mut c_void,
            start: u32,
            c_lines: u32,
            lpv_bits: *mut c_void,
            lpbmi: *mut BitmapInfo,
            usage: u32,
        ) -> i32;
        fn DeleteObject(ho: *mut c_void) -> i32;
    }

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: Matches a successful `CoInitializeEx` on this thread.
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    struct IconGuard(*mut c_void);
    impl Drop for IconGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: Destroys valid `HICON` returned by `SHGetFileInfoW`.
                let _ = unsafe { DestroyIcon(self.0) };
            }
        }
    }

    struct GdiObjGuard(*mut c_void);
    impl Drop for GdiObjGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: Deletes valid `HBITMAP` returned by `GetIconInfo`.
                let _ = unsafe { DeleteObject(self.0) };
            }
        }
    }

    struct DcGuard(*mut c_void);
    impl Drop for DcGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: Releases screen DC acquired via `GetDC(null_mut())`.
                let _ = unsafe { ReleaseDC(ptr::null_mut(), self.0) };
            }
        }
    }

    // SAFETY: Initialize COM STA if not already initialized on this thread; `ComGuard` balances it.
    let hr = unsafe { CoInitializeEx(ptr::null_mut(), COINIT_APARTMENTTHREADED) };
    let _com = ComGuard(hr == 0 || hr == 1);

    let (sample_path, attrs) = if key == "dir" {
        ("folder".to_owned(), FILE_ATTRIBUTE_DIRECTORY)
    } else if key == "file" {
        ("file".to_owned(), FILE_ATTRIBUTE_NORMAL)
    } else {
        (format!("file.{key}"), FILE_ATTRIBUTE_NORMAL)
    };
    let path_w: Vec<u16> = sample_path
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();

    // SAFETY: `ShFileInfoW` is a plain C struct; zero-initialization is valid.
    let mut shfi: ShFileInfoW = unsafe { zeroed() };
    let cb = u32::try_from(size_of::<ShFileInfoW>()).unwrap_or(0);
    // SAFETY: `path_w` is NUL-terminated UTF-16 and `shfi` has exact struct size `cb`.
    let res = unsafe {
        SHGetFileInfoW(
            path_w.as_ptr(),
            attrs,
            &raw mut shfi,
            cb,
            SHGFI_ICON | SHGFI_LARGEICON | SHGFI_USEFILEATTRIBUTES,
        )
    };
    if res == 0 || shfi.h_icon.is_null() {
        return None;
    }
    let _icon_guard = IconGuard(shfi.h_icon);

    // SAFETY: `IconInfo` is a plain C struct; zero-initialization is valid.
    let mut icon_info: IconInfo = unsafe { zeroed() };
    // SAFETY: `shfi.h_icon` is a live `HICON` handle owned by `_icon_guard`.
    if unsafe { GetIconInfo(shfi.h_icon, &raw mut icon_info) } == 0 {
        return None;
    }
    let _mask_guard = GdiObjGuard(icon_info.hbm_mask);
    let _color_guard = GdiObjGuard(icon_info.hbm_color);
    if icon_info.hbm_color.is_null() {
        return None;
    }

    // SAFETY: `Bitmap` is a plain C struct; zero-initialization is valid.
    let mut bmp: Bitmap = unsafe { zeroed() };
    let bmp_sz = i32::try_from(size_of::<Bitmap>()).unwrap_or(0);
    // SAFETY: `icon_info.hbm_color` is a valid non-null `HBITMAP`.
    if unsafe { GetObjectW(icon_info.hbm_color, bmp_sz, (&raw mut bmp).cast()) } == 0 {
        return None;
    }
    let width = bmp.bm_width;
    let height = bmp.bm_height;
    if width <= 0 || height <= 0 || width > 512 || height > 512 {
        return None;
    }

    let w_u32 = u32::try_from(width).ok()?;
    let h_u32 = u32::try_from(height).ok()?;
    let pixel_count = (w_u32 as usize).checked_mul(h_u32 as usize)?;

    // SAFETY: Acquires the primary screen DC, balanced by `DcGuard`.
    let hdc = unsafe { GetDC(ptr::null_mut()) };
    if hdc.is_null() {
        return None;
    }
    let _dc_guard = DcGuard(hdc);

    let make_bmi = || BitmapInfo {
        bmi_header: BitmapInfoHeader {
            bi_size: u32::try_from(size_of::<BitmapInfoHeader>()).unwrap_or(40),
            bi_width: width,
            bi_height: -height, // top-down DIB
            bi_planes: 1,
            bi_bit_count: 32,
            bi_compression: BI_RGB,
            bi_size_image: 0,
            bi_x_pels_per_meter: 0,
            bi_y_pels_per_meter: 0,
            bi_clr_used: 0,
            bi_clr_important: 0,
        },
        bmi_colors: [0; 3],
    };

    let mut color_bits = vec![0u32; pixel_count];
    let mut bmi = make_bmi();
    // SAFETY: `color_bits` holds `width * height * 4` bytes matching the 32-bit top-down DIB header.
    let copied = unsafe {
        GetDIBits(
            hdc,
            icon_info.hbm_color,
            0,
            h_u32,
            color_bits.as_mut_ptr().cast(),
            &raw mut bmi,
            DIB_RGB_COLORS,
        )
    };
    if copied == 0 {
        return None;
    }

    let has_alpha = color_bits.iter().any(|&p| (p >> 24) != 0);
    if !has_alpha && !icon_info.hbm_mask.is_null() {
        let mut mask_bits = vec![0u32; pixel_count];
        let mut mask_bmi = make_bmi();
        // SAFETY: `mask_bits` holds `width * height * 4` bytes; GDI expands the 1bpp mask into 32bpp.
        let mask_copied = unsafe {
            GetDIBits(
                hdc,
                icon_info.hbm_mask,
                0,
                h_u32,
                mask_bits.as_mut_ptr().cast(),
                &raw mut mask_bmi,
                DIB_RGB_COLORS,
            )
        };
        if mask_copied != 0 {
            for (px, &m) in color_bits.iter_mut().zip(mask_bits.iter()) {
                if m.trailing_zeros() >= 24 {
                    *px |= 0xFF00_0000;
                } else {
                    *px = 0;
                }
            }
        } else {
            for px in &mut color_bits {
                *px |= 0xFF00_0000;
            }
        }
    } else if !has_alpha {
        for px in &mut color_bits {
            *px |= 0xFF00_0000;
        }
    }

    let mut rgba = Vec::with_capacity(pixel_count.saturating_mul(4));
    for px in color_bits {
        let [b, g, r, a] = px.to_le_bytes();
        rgba.extend_from_slice(&[r, g, b, a]);
    }
    encode_rgba_png(w_u32, h_u32, &rgba)
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn fetch_os_icon_png(_key: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_rgba_png_structure() {
        let rgba: [u8; 16] = [
            255, 0, 0, 255, // red
            0, 255, 0, 255, // green
            0, 0, 255, 255, // blue
            255, 255, 255, 0, // transparent
        ];
        let png = encode_rgba_png(2, 2, &rgba).unwrap();
        assert_eq!(&png[0..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[12..16], b"IHDR");
        assert_eq!(&png[png.len() - 8..png.len() - 4], b"IEND");
        assert!(encode_rgba_png(0, 2, &rgba).is_none());
        assert!(encode_rgba_png(2, 2, &rgba[..4]).is_none());
    }

    #[test]
    fn bounded_icon_cache_caps_at_512_entries() {
        let mut cache = crate::state::BoundedIconCache::default();
        for i in 0..700 {
            cache.insert(format!("ext{i}"), vec![1, 2, 3]);
        }
        assert_eq!(cache.len(), crate::state::MAX_ICON_CACHE_ENTRIES);
        assert!(cache.get("ext0").is_none());
        assert!(cache.get("ext699").is_some());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn fetches_native_macos_dir_and_zip_icons() {
        let dir_png = fetch_os_icon_png("dir").unwrap();
        assert_eq!(&dir_png[0..8], b"\x89PNG\r\n\x1a\n");
        let zip_png = fetch_os_icon_png("zip").unwrap();
        assert_eq!(&zip_png[0..8], b"\x89PNG\r\n\x1a\n");
    }
}
