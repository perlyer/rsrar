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

/// Returns a PNG-encoded system icon for `"app"`, `"dir"`, or a lowercase file extension (e.g. `"rar"`, `"zip"`, `"rs"`).
pub fn get_system_icon_png(state: &AppState, key: &str) -> Option<Vec<u8>> {
    if key == "app" {
        return Some(include_bytes!("../icons/128x128@2x.png").to_vec());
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

#[cfg(not(target_os = "macos"))]
fn fetch_os_icon_png(_key: &str) -> Option<Vec<u8>> {
    None
}
