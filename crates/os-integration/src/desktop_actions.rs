//! Desktop context-menu, MIME XML, and shell integration generators (Linux / macOS / Windows).

use std::path::{Path, PathBuf};

use rsrar_core::CoreError;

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

/// Generates the standard FreeDesktop `.desktop` launcher entry.
pub fn desktop_entry(exec_gui: &str) -> String {
    format!(
        "[Desktop Entry]\n\
        Name=rsrar\n\
        GenericName=Archive Manager\n\
        Comment=Cross-platform pure-Rust archive manager\n\
        Exec={exec_gui} %U\n\
        Icon=rsrar\n\
        Terminal=false\n\
        Type=Application\n\
        Categories=Utility;Archiving;Compression;\n\
        MimeType=application/zip;application/x-7z-compressed;application/vnd.rar;application/zstd;application/x-zstd-compressed-tar;application/x-compressed-tar;application/x-xz-compressed-tar;application/x-rsrar-vault;\n"
    )
}

/// Generates KDE Plasma 6 Dolphin Service Menu (`rsrar.desktop`).
pub fn kde_dolphin_service_menu(exec_gui: &str) -> String {
    format!(
        "[Desktop Entry]\n\
        Type=Service\n\
        MimeType=application/zip;application/x-7z-compressed;application/vnd.rar;application/x-tar;application/zstd;application/x-zstd-compressed-tar;application/x-rsrar-vault;\n\
        Actions=ExtractHere;ExtractSubdir;TestArchive;\n\
        X-KDE-Submenu=rsrar\n\n\
        [Desktop Action ExtractHere]\n\
        Name=Extract Here\n\
        Exec={exec_gui} --quick-extract %U\n\n\
        [Desktop Action ExtractSubdir]\n\
        Name=Extract to Subfolder\n\
        Exec={exec_gui} --quick-extract --smart %U\n\n\
        [Desktop Action TestArchive]\n\
        Name=Test Archive Integrity\n\
        Exec={exec_gui} --test %U\n"
    )
}

/// Generates Cinnamon Nemo `.nemo_action` definition.
pub fn nemo_action(exec_gui: &str) -> String {
    format!(
        "[Nemo Action]\n\
        Name=Extract with rsrar\n\
        Comment=Smart extract selected archive(s)\n\
        Exec={exec_gui} --quick-extract %F\n\
        Selection=notnone\n\
        Extensions=zip;7z;rar;tar;gz;zst;xz;bz2;lz4;rsrar;\n"
    )
}

/// Generates a minimal `nautilus-python` extension for GNOME Files.
pub fn nautilus_python_extension(exec_gui: &str) -> String {
    format!(
        "import subprocess\n\
        from gi.repository import Nautilus, GObject\n\n\
        class RsrarMenuProvider(GObject.GObject, Nautilus.MenuProvider):\n\
            def get_file_items(self, files):\n\
                paths = [f.get_location().get_path() for f in files if f.get_location()]\n\
                if not paths:\n\
                    return []\n\
                item = Nautilus.MenuItem(name='Rsrar::Extract', label='Extract with rsrar')\n\
                item.connect('activate', lambda *_: subprocess.Popen(['{exec_gui}', '--quick-extract', *paths]))\n\
                return [item]\n"
    )
}

/// Generates XFCE Thunar `uca.xml` custom action snippet.
pub fn thunar_uca_snippet(exec_gui: &str) -> String {
    format!(
        "<action>\n  <name>Extract with rsrar</name>\n  <command>{exec_gui} --quick-extract %F</command>\n  <description>Smart extract with rsrar</description>\n  <patterns>*.zip;*.7z;*.rar;*.tar.*;*.zst;*.rsrar</patterns>\n  <other-files/>\n</action>\n"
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

/// Writes generated desktop action files to disk under `home_dir`.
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
