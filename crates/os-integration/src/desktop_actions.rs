//! Desktop context-menu, file associations, MIME XML, and shell integration (macOS / Windows / Linux).

use std::path::{Path, PathBuf};

use rsrar_core::CoreError;

/// Canonical list of archive file extensions associated with `rsrar`.
pub const ASSOCIATED_EXTENSIONS: &[&str] = &[
    "rsrar", "rar", "7z", "zip", "tar", "zst", "tzst", "gz", "tgz", "xz", "txz", "bz2", "tbz2",
    "lz4", "br", "iso", "udf", "dmg", "wim", "cab",
];

/// Generated desktop integration artifact (file path + content).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DesktopActionFile {
    pub target_path: PathBuf,
    pub contents: String,
}

/// Generates FreeDesktop MIME XML registering `*.rsrar` (`application/x-rsrar-vault`).
pub fn rsrar_mime_xml() -> &'static str {
    r#"<?xml version="1.0" encoding="UTF-8"?>
<mime-info xmlns="http://www.freedesktop.org/standards/shared-mime-info">
  <mime-type type="application/x-rsrar-vault">
    <comment>rsrar Encrypted AEAD Archive Vault</comment>
    <glob pattern="*.rsrar"/>
    <magic priority="80">
      <match type="string" offset="0" value="RSRAR\x01\x00\x00"/>
    </magic>
  </mime-type>
</mime-info>
"#
}

/// Quotes an executable path for FreeDesktop `.desktop` / `.nemo_action` `Exec=` lines.
fn quote_desktop_exec(exec_gui: &str) -> String {
    let escaped = exec_gui.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{escaped}\"")
}

/// Generates the standard FreeDesktop `.desktop` launcher entry.
pub fn desktop_entry(exec_gui: &str) -> String {
    let exec = quote_desktop_exec(exec_gui);
    format!(
        "[Desktop Entry]\n\
        Name=rsrar\n\
        GenericName=Archive Manager\n\
        Comment=Cross-platform pure-Rust archive manager\n\
        Exec={exec} %U\n\
        Icon=rsrar\n\
        Terminal=false\n\
        Type=Application\n\
        Categories=Utility;Archiving;Compression;\n\
        MimeType=application/zip;application/x-7z-compressed;application/vnd.rar;application/x-rar-compressed;application/x-tar;application/gzip;application/zstd;application/x-zstd-compressed-tar;application/x-compressed-tar;application/x-xz;application/x-xz-compressed-tar;application/x-bzip2;application/x-rsrar-vault;application/x-iso9660-image;application/vnd.ms-cab-compressed;\n"
    )
}

/// Generates KDE Plasma 6 Dolphin Service Menu (`rsrar.desktop`).
pub fn kde_dolphin_service_menu(exec_gui: &str) -> String {
    let exec = quote_desktop_exec(exec_gui);
    format!(
        "[Desktop Entry]\n\
        Type=Service\n\
        MimeType=application/zip;application/x-7z-compressed;application/vnd.rar;application/x-tar;application/zstd;application/x-zstd-compressed-tar;application/x-rsrar-vault;\n\
        Actions=ExtractHere;ExtractSubdir;TestArchive;\n\
        X-KDE-Submenu=rsrar\n\n\
        [Desktop Action ExtractHere]\n\
        Name=Extract Here\n\
        Exec={exec} --quick-extract %U\n\n\
        [Desktop Action ExtractSubdir]\n\
        Name=Extract to Subfolder\n\
        Exec={exec} --quick-extract --smart-extract=always %U\n\n\
        [Desktop Action TestArchive]\n\
        Name=Test Archive Integrity\n\
        Exec={exec} --test %U\n"
    )
}

/// Generates Cinnamon Nemo `.nemo_action` definition.
pub fn nemo_action(exec_gui: &str) -> String {
    let exec = quote_desktop_exec(exec_gui);
    format!(
        "[Nemo Action]\n\
        Name=Extract with rsrar\n\
        Comment=Smart extract selected archive(s)\n\
        Exec={exec} --quick-extract %F\n\
        Selection=notnone\n\
        Extensions=zip;7z;rar;tar;gz;zst;xz;bz2;lz4;rsrar;\n"
    )
}

/// Generates a minimal `nautilus-python` extension for GNOME Files.
pub fn nautilus_python_extension(exec_gui: &str) -> String {
    let py_exec = exec_gui.replace('\\', "\\\\").replace('\'', "\\'");
    format!(
        "import subprocess\n\
        from gi.repository import Nautilus, GObject\n\n\
        class RsrarMenuProvider(GObject.GObject, Nautilus.MenuProvider):\n\
            def get_file_items(self, files):\n\
                paths = [f.get_location().get_path() for f in files if f.get_location()]\n\
                if not paths:\n\
                    return []\n\
                item = Nautilus.MenuItem(name='Rsrar::Extract', label='Extract with rsrar')\n\
                item.connect('activate', lambda *_: subprocess.Popen(['{py_exec}', '--quick-extract', *paths]))\n\
                return [item]\n"
    )
}

/// Builds the full list of Linux desktop action files rooted under `home_dir`.
pub fn plan_linux_desktop_actions(home_dir: &Path, exec_gui: &str) -> Vec<DesktopActionFile> {
    vec![
        DesktopActionFile {
            target_path: home_dir.join(".local/share/mime/packages/rsrar.xml"),
            contents: rsrar_mime_xml().to_owned(),
        },
        DesktopActionFile {
            target_path: home_dir.join(".local/share/applications/dev.rsrar.desktop.desktop"),
            contents: desktop_entry(exec_gui),
        },
        DesktopActionFile {
            target_path: home_dir.join(".local/share/kio/servicemenus/rsrar.desktop"),
            contents: kde_dolphin_service_menu(exec_gui),
        },
        DesktopActionFile {
            target_path: home_dir.join(".local/share/nemo/actions/rsrar.nemo_action"),
            contents: nemo_action(exec_gui),
        },
        DesktopActionFile {
            target_path: home_dir.join(".local/share/nautilus-python/extensions/rsrar_menu.py"),
            contents: nautilus_python_extension(exec_gui),
        },
    ]
}

/// Writes generated Linux desktop action files to disk under `home_dir`.
pub fn install_desktop_actions(home_dir: &Path, exec_gui: &str) -> Result<Vec<PathBuf>, CoreError> {
    let mut written = Vec::new();
    for item in plan_linux_desktop_actions(home_dir, exec_gui) {
        if let Some(parent) = item.target_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&item.target_path, &item.contents)?;
        written.push(item.target_path);
    }
    Ok(written)
}

/// Generates a macOS Finder Quick Action (`~/Library/Services/<name>.workflow`) files pair.
pub fn plan_macos_quick_actions(home_dir: &Path, exec_gui: &str) -> Vec<DesktopActionFile> {
    let services = home_dir.join("Library").join("Services");
    let escaped_exec = exec_gui.replace('\'', "'\\''");
    let mut out = Vec::new();

    for (wf_name, menu_title, flag) in [
        (
            "Extract with rsrar.workflow",
            "Extract with rsrar",
            " --quick-extract",
        ),
        ("Open in rsrar.workflow", "Open in rsrar", ""),
    ] {
        let base = services.join(wf_name).join("Contents");
        let info_plist = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
            <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
            <plist version=\"1.0\">\n\
            <dict>\n\
              <key>NSServices</key>\n\
              <array>\n\
                <dict>\n\
                  <key>NSMenuItem</key>\n\
                  <dict><key>default</key><string>{menu_title}</string></dict>\n\
                  <key>NSMessage</key><string>runWorkflowAsService</string>\n\
                  <key>NSRequiredContext</key>\n\
                  <dict><key>NSApplicationIdentifier</key><string>com.apple.finder</string></dict>\n\
                  <key>NSSendFileTypes</key>\n\
                  <array><string>public.item</string></array>\n\
                </dict>\n\
              </array>\n\
            </dict>\n\
            </plist>\n"
        );
        let cmd =
            format!("for f in \"$@\"; do '{escaped_exec}'{flag} \"$f\" >/dev/null 2>&1 & done");
        let cmd_xml = cmd
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;")
            .replace('"', "&quot;");
        let wflow = format!(
            "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
            <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
            <plist version=\"1.0\">\n\
            <dict>\n\
              <key>AMApplicationBuild</key><string>523</string>\n\
              <key>AMApplicationVersion</key><string>2.10</string>\n\
              <key>AMDocumentVersion</key><string>2</string>\n\
              <key>actions</key>\n\
              <array>\n\
                <dict>\n\
                  <key>action</key>\n\
                  <dict>\n\
                    <key>ActionBundlePath</key><string>/System/Library/Automator/Run Shell Script.action</string>\n\
                    <key>ActionName</key><string>Run Shell Script</string>\n\
                    <key>ActionParameters</key>\n\
                    <dict>\n\
                      <key>COMMAND_STRING</key><string>{cmd_xml}</string>\n\
                      <key>CheckedForUserDefaultShell</key><true/>\n\
                      <key>inputMethod</key><integer>1</integer>\n\
                      <key>shell</key><string>/bin/sh</string>\n\
                      <key>source</key><string></string>\n\
                    </dict>\n\
                  </dict>\n\
                </dict>\n\
              </array>\n\
              <key>connectors</key><dict/>\n\
              <key>workflowMetaData</key>\n\
              <dict>\n\
                <key>workflowTypeIdentifier</key><string>com.apple.Automator.servicesMenu</string>\n\
              </dict>\n\
            </dict>\n\
            </plist>\n"
        );
        out.push(DesktopActionFile {
            target_path: base.join("Info.plist"),
            contents: info_plist,
        });
        out.push(DesktopActionFile {
            target_path: base.join("document.wflow"),
            contents: wflow,
        });
    }
    out
}

/// Installs OS-native context menu entries for the current user (Finder Quick Actions on macOS,
/// Explorer `HKCU` verbs on Windows, FreeDesktop/Dolphin/Nautilus/Nemo actions on Linux).
pub fn install_os_context_menus(
    home_dir: &Path,
    exec_gui: &str,
) -> Result<Vec<PathBuf>, CoreError> {
    #[cfg(target_os = "macos")]
    {
        let mut written = Vec::new();
        for item in plan_macos_quick_actions(home_dir, exec_gui) {
            if let Some(parent) = item.target_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            std::fs::write(&item.target_path, &item.contents)?;
            written.push(item.target_path);
        }
        let _ = std::process::Command::new("/System/Library/CoreServices/pbs")
            .arg("-update")
            .status();
        Ok(written)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = home_dir;
        let open_cmd = format!("\"{exec_gui}\" \"%1\"");
        let extract_cmd = format!("\"{exec_gui}\" --quick-extract \"%1\"");
        let mut registered = Vec::new();
        for ext in ASSOCIATED_EXTENSIONS {
            let key_base =
                format!(r"HKCU\Software\Classes\SystemFileAssociations\.{ext}\shell\rsrar.extract");
            run_reg_add(&key_base, None, "Extract with rsrar")?;
            run_reg_add(&format!(r"{key_base}\command"), None, &extract_cmd)?;
            registered.push(PathBuf::from(key_base));
        }
        let star_key = r"HKCU\Software\Classes\*\shell\rsrar.open";
        run_reg_add(star_key, None, "Open in rsrar")?;
        run_reg_add(&format!(r"{star_key}\command"), None, &open_cmd)?;
        registered.push(PathBuf::from(star_key));
        Ok(registered)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let written = install_desktop_actions(home_dir, exec_gui)?;
        let _ = std::process::Command::new("update-mime-database")
            .arg(home_dir.join(".local/share/mime"))
            .status();
        let _ = std::process::Command::new("update-desktop-database")
            .arg(home_dir.join(".local/share/applications"))
            .status();
        Ok(written)
    }
}

/// Registers `rsrar` (`bundle_id` / `exec_gui`) as the default OS handler for all supported
/// archive formats (`.rar`, `.7z`, `.zip`, `.tar.zst`, `.rsrar`, `.iso`, etc.).
///
/// Returns the number of archive content types / extensions registered.
pub fn register_default_file_associations(
    bundle_id: &str,
    exec_gui: &str,
    home_dir: Option<&Path>,
) -> Result<usize, CoreError> {
    #[cfg(target_os = "macos")]
    {
        let _ = (exec_gui, home_dir);
        register_macos_uti_defaults(bundle_id)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = (bundle_id, home_dir);
        register_windows_progid_defaults(exec_gui)
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = bundle_id;
        Ok(register_linux_xdg_defaults(exec_gui, home_dir))
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn register_macos_uti_defaults(bundle_id: &str) -> Result<usize, CoreError> {
    use std::ffi::c_void;

    // SAFETY: Standard Apple CoreFoundation C ABI declarations present on all macOS versions.
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithBytes(
            alloc: *const c_void,
            bytes: *const u8,
            num_bytes: isize,
            encoding: u32,
            is_external: u8,
        ) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }

    // SAFETY: Standard Apple CoreServices LaunchServices C ABI declaration on macOS.
    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn LSSetDefaultRoleHandlerForContentType(
            in_content_type: *const c_void,
            in_role: u32,
            in_handler_bundle_id: *const c_void,
        ) -> i32;
    }

    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    // kLSRolesViewer (0x0000_0002) | kLSRolesEditor (0x0000_0004)
    const K_LS_ROLES_VIEWER_EDITOR: u32 = 0x0000_0006;

    const UTIS: &[&str] = &[
        "dev.rsrar.vault",
        "com.rarlab.rar-archive",
        "org.7-zip.7-zip-archive",
        "public.zip-archive",
        "public.tar-archive",
        "org.gnu.gnu-zip-archive",
        "org.gnu.gnu-zip-tar-archive",
        "org.tukaani.xz-archive",
        "public.bzip2-archive",
        "com.github.facebook.zstd",
        "public.iso-image",
        "com.apple.disk-image-udif",
        "com.microsoft.cab",
        "public.archive",
    ];

    let bundle_len = isize::try_from(bundle_id.len()).unwrap_or(0);
    #[allow(unsafe_code)]
    // SAFETY: Passing valid UTF-8 byte slice pointer and exact byte length to CoreFoundation.
    let cf_bundle = unsafe {
        CFStringCreateWithBytes(
            std::ptr::null(),
            bundle_id.as_ptr(),
            bundle_len,
            K_CF_STRING_ENCODING_UTF8,
            0,
        )
    };
    if cf_bundle.is_null() {
        return Err(CoreError::Internal(
            "CFStringCreateWithBytes failed".to_owned(),
        ));
    }

    let mut applied = 0usize;
    for uti in UTIS {
        let len = isize::try_from(uti.len()).unwrap_or(0);
        #[allow(unsafe_code)]
        // SAFETY: Valid UTF-8 UTI string passed to CFStringCreateWithBytes and LaunchServices;
        // `cf_uti` is immediately released via `CFRelease`.
        unsafe {
            let cf_uti = CFStringCreateWithBytes(
                std::ptr::null(),
                uti.as_ptr(),
                len,
                K_CF_STRING_ENCODING_UTF8,
                0,
            );
            if !cf_uti.is_null() {
                let status = LSSetDefaultRoleHandlerForContentType(
                    cf_uti,
                    K_LS_ROLES_VIEWER_EDITOR,
                    cf_bundle,
                );
                if status == 0 {
                    applied += 1;
                }
                CFRelease(cf_uti);
            }
        }
    }
    #[allow(unsafe_code)]
    // SAFETY: `cf_bundle` is non-null and owned by this function.
    unsafe {
        CFRelease(cf_bundle);
    }
    Ok(applied)
}

#[cfg(target_os = "windows")]
fn run_reg_add(key: &str, value_name: Option<&str>, data: &str) -> Result<(), CoreError> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let mut cmd = std::process::Command::new("reg");
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.args(["add", key]);
    if let Some(vn) = value_name {
        cmd.args(["/v", vn]);
    } else {
        cmd.arg("/ve");
    }
    cmd.args(["/t", "REG_SZ", "/d", data, "/f"]);
    let status = cmd.status()?;
    if !status.success() {
        return Err(CoreError::Io(std::io::Error::other(format!(
            "reg add failed for {key}"
        ))));
    }
    Ok(())
}

#[cfg(target_os = "windows")]
fn register_windows_progid_defaults(exec_gui: &str) -> Result<usize, CoreError> {
    let prog_id = "dev.rsrar.archive";
    let prog_key = format!(r"HKCU\Software\Classes\{prog_id}");
    run_reg_add(&prog_key, None, "rsrar Archive")?;
    run_reg_add(
        &format!(r"{prog_key}\DefaultIcon"),
        None,
        &format!("\"{exec_gui}\",0"),
    )?;
    run_reg_add(
        &format!(r"{prog_key}\shell\open\command"),
        None,
        &format!("\"{exec_gui}\" \"%1\""),
    )?;

    let mut count = 0usize;
    for ext in ASSOCIATED_EXTENSIONS {
        let ext_key = format!(r"HKCU\Software\Classes\.{ext}");
        if run_reg_add(&ext_key, None, prog_id).is_ok()
            && run_reg_add(&format!(r"{ext_key}\OpenWithProgids"), Some(prog_id), "").is_ok()
        {
            count += 1;
        }
    }
    notify_windows_shell_assoc_changed();
    Ok(count)
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn notify_windows_shell_assoc_changed() {
    use std::ffi::c_void;
    const SHCNE_ASSOCCHANGED: i32 = 0x0800_0000;
    const SHCNF_IDLIST: u32 = 0x0000;
    #[link(name = "shell32")]
    unsafe extern "system" {
        fn SHChangeNotify(
            w_event_id: i32,
            u_flags: u32,
            dw_item1: *const c_void,
            dw_item2: *const c_void,
        );
    }
    // SAFETY: Notifies Windows Explorer that file associations changed; both item pointers are null.
    unsafe {
        SHChangeNotify(
            SHCNE_ASSOCCHANGED,
            SHCNF_IDLIST,
            std::ptr::null(),
            std::ptr::null(),
        );
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn register_linux_xdg_defaults(exec_gui: &str, home_dir: Option<&Path>) -> usize {
    const MIMES: &[&str] = &[
        "application/x-rsrar-vault",
        "application/vnd.rar",
        "application/x-rar-compressed",
        "application/x-7z-compressed",
        "application/zip",
        "application/x-tar",
        "application/gzip",
        "application/x-compressed-tar",
        "application/zstd",
        "application/x-zstd-compressed-tar",
        "application/x-xz",
        "application/x-xz-compressed-tar",
        "application/x-bzip2",
        "application/x-iso9660-image",
        "application/vnd.ms-cab-compressed",
    ];
    if let Some(home) = home_dir {
        let _ = install_desktop_actions(home, exec_gui);
        let _ = std::process::Command::new("update-mime-database")
            .arg(home.join(".local/share/mime"))
            .status();
        let _ = std::process::Command::new("update-desktop-database")
            .arg(home.join(".local/share/applications"))
            .status();
    }
    let mut count = 0usize;
    for mime in MIMES {
        if std::process::Command::new("xdg-mime")
            .args(["default", "dev.rsrar.desktop.desktop", mime])
            .status()
            .is_ok_and(|s| s.success())
        {
            count += 1;
        }
    }
    count
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn plans_linux_and_macos_desktop_integrations() {
        let td = tempfile::tempdir().unwrap();
        let linux_files = plan_linux_desktop_actions(td.path(), "/usr/bin/rsrar-gui");
        assert_eq!(linux_files.len(), 5);

        let mac_files = plan_macos_quick_actions(
            td.path(),
            "/Applications/rsrar.app/Contents/MacOS/rsrar-gui",
        );
        assert_eq!(mac_files.len(), 4);
        assert!(
            mac_files
                .iter()
                .any(|f| f.contents.contains("--quick-extract"))
        );
        assert!(
            mac_files
                .iter()
                .filter(|f| f.target_path.extension().and_then(|s| s.to_str()) == Some("wflow"))
                .all(|f| f.contents.contains("&amp;") && f.contents.contains("&gt;"))
        );
        assert_ne!(ASSOCIATED_EXTENSIONS.len(), 0);
    }
}
