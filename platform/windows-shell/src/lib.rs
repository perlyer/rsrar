//! Self-contained Win32 Explorer shell extension (`IExplorerCommand` + classic `IContextMenu`
//! + `IClassFactory` DLL exports) and framed named-pipe IPC protocol.

mod ipc;
#[cfg(target_os = "windows")]
mod win32_com;

pub use ipc::{
    PipeCommandFrame, decode_pipe_frame, deduplicate_multivolume_paths, encode_pipe_frame,
    ipc_pipe_name,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShellVerb {
    ExtractHere,
    ExtractToSubfolder,
    ExtractDialog,
    Compress7z,
    CompressTarZst,
    CompressZip,
    TestIntegrity,
}

impl ShellVerb {
    /// All sub-commands shown inside the cascading `rsrar` submenu.
    pub const ALL: [Self; 7] = [
        Self::ExtractHere,
        Self::ExtractToSubfolder,
        Self::ExtractDialog,
        Self::Compress7z,
        Self::CompressTarZst,
        Self::CompressZip,
        Self::TestIntegrity,
    ];

    /// Stable canonical verb identifier sent over the named pipe.
    pub const fn canonical_name(self) -> &'static str {
        match self {
            Self::ExtractHere => "extract_here",
            Self::ExtractToSubfolder => "extract_to_subfolder",
            Self::ExtractDialog => "extract_dialog",
            Self::Compress7z => "compress_7z",
            Self::CompressTarZst => "compress_tar_zst",
            Self::CompressZip => "compress_zip",
            Self::TestIntegrity => "test_integrity",
        }
    }

    /// Display title rendered inside Explorer.
    pub const fn title(self) -> &'static str {
        match self {
            Self::ExtractHere => "Извлечь здесь",
            Self::ExtractToSubfolder => "Извлечь в папку",
            Self::ExtractDialog => "Извлечь файлы...",
            Self::Compress7z => "Добавить в .7z",
            Self::CompressTarZst => "Добавить в .tar.zst",
            Self::CompressZip => "Добавить в .zip",
            Self::TestIntegrity => "Проверить архив",
        }
    }

    /// Builds `rsrar-gui.exe` arguments (never invoking `cmd.exe`).
    pub fn build_gui_launch_args(self, paths: &[String]) -> Vec<String> {
        let mut args = Vec::with_capacity(paths.len() + 3);
        match self {
            Self::ExtractHere => args.push("--quick-extract".to_owned()),
            Self::ExtractToSubfolder => {
                args.push("--quick-extract".to_owned());
                args.push("--smart-extract=always".to_owned());
            }
            Self::ExtractDialog => args.push("--extract-dialog".to_owned()),
            Self::Compress7z => {
                args.push("--quick-compress".to_owned());
                args.push("--format=7z".to_owned());
            }
            Self::CompressTarZst => {
                args.push("--quick-compress".to_owned());
                args.push("--format=tar.zst".to_owned());
            }
            Self::CompressZip => {
                args.push("--quick-compress".to_owned());
                args.push("--format=zip".to_owned());
            }
            Self::TestIntegrity => args.push("--test".to_owned()),
        }
        args.extend(paths.iter().cloned());
        args
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deduplicates_rar_7z_and_zip_multivolume_sets() {
        let input = vec![
            r"C:\Downloads\game.part01.rar".to_owned(),
            r"C:\Downloads\game.part02.rar".to_owned(),
            r"C:\Downloads\backup.7z.001".to_owned(),
            r"C:\Downloads\backup.7z.002".to_owned(),
            r"C:\Downloads\photos.z01".to_owned(),
            r"C:\Downloads\photos.zip".to_owned(),
        ];
        let dedup = deduplicate_multivolume_paths(&input);
        assert_eq!(dedup.len(), 3);
        assert_eq!(dedup[0], r"C:\Downloads\game.part01.rar");
        assert_eq!(dedup[1], r"C:\Downloads\backup.7z.001");
        assert_eq!(dedup[2], r"C:\Downloads\photos.z01");
    }

    #[test]
    fn pipe_frame_roundtrips_cleanly() {
        let frame = PipeCommandFrame {
            verb: ShellVerb::ExtractHere.canonical_name().to_owned(),
            paths: vec![
                r"D:\Архивы\test.7z".to_owned(),
                r"D:\Архивы\second.tar.zst".to_owned(),
            ],
        };
        let encoded = encode_pipe_frame(&frame);
        let decoded = decode_pipe_frame(&encoded).unwrap();
        assert_eq!(decoded, frame);
    }

    #[test]
    fn builds_direct_gui_args_without_shell() {
        let args = ShellVerb::CompressTarZst.build_gui_launch_args(&[r"C:\src".to_owned()]);
        assert_eq!(
            args,
            vec!["--quick-compress", "--format=tar.zst", r"C:\src"]
        );
    }
}
