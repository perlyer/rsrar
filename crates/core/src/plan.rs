//! Shared operation plan types ensuring 100% parity between GUI, Scheduler, and CLI.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::model::{ArchiveFormatId, CompressionMethod};

/// Conflict handling policy when destination files already exist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OverwritePolicy {
    #[default]
    Prompt,
    Always,
    Skip,
    Rename,
    Newer,
    Fail,
}

/// Smart Extract root directory strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SmartExtractMode {
    #[default]
    Auto,
    Always,
    Never,
}

/// OS sandbox execution policy for archive parsers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SandboxMode {
    #[default]
    Auto,
    Always,
    Strict,
}

/// Disk/CPU I/O priority class.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IoPriority {
    Idle,
    Low,
    #[default]
    Normal,
    High,
}

/// Target shell dialect for `GUI -> CLI` command generation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ShellDialect {
    #[default]
    Posix,
    PowerShell,
    Cmd,
}

/// How passwords are supplied (never plain text in CLI flags!).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretSource {
    None,
    Stdin,
    Fd(u32),
    File(PathBuf),
    EnvVar(String),
    Interactive,
}

/// Options for archive extraction.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtractOpts {
    pub output_dir: PathBuf,
    pub smart_extract: SmartExtractMode,
    pub strip_components: u32,
    pub overwrite: OverwritePolicy,
    pub include_globs: Vec<String>,
    pub exclude_globs: Vec<String>,
    pub threads: u32,
    pub limit_mem_bytes: Option<u64>,
    pub limit_io_bps: Option<u64>,
    pub encoding: Option<String>,
    pub secret_source: SecretSource,
    pub keyfile: Option<PathBuf>,
    pub sandbox: SandboxMode,
    pub preserve_motw: bool,
    pub trash_source: bool,
    pub skip_os_junk: bool,
    pub allow_unsafe_links: bool,
    pub io_priority: IoPriority,
}

impl Default for ExtractOpts {
    fn default() -> Self {
        Self {
            output_dir: PathBuf::from("."),
            smart_extract: SmartExtractMode::Auto,
            strip_components: 0,
            overwrite: OverwritePolicy::Prompt,
            include_globs: Vec::new(),
            exclude_globs: Vec::new(),
            threads: 0,
            limit_mem_bytes: None,
            limit_io_bps: None,
            encoding: None,
            secret_source: SecretSource::None,
            keyfile: None,
            sandbox: SandboxMode::Auto,
            preserve_motw: true,
            trash_source: false,
            skip_os_junk: true,
            allow_unsafe_links: false,
            io_priority: IoPriority::Normal,
        }
    }
}

/// Options for archive creation / compression.
#[allow(clippy::struct_excessive_bools)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompressOpts {
    pub format: Option<ArchiveFormatId>,
    pub level: Option<u8>,
    pub method: Option<CompressionMethod>,
    pub dict_bytes: Option<u64>,
    pub solid_bytes: Option<u64>,
    pub split_bytes: Option<u64>,
    pub smart_compress: bool,
    pub respect_gitignore: bool,
    pub include_hidden: bool,
    pub include_globs: Vec<String>,
    pub exclude_globs: Vec<String>,
    pub threads: u32,
    pub limit_mem_bytes: Option<u64>,
    pub limit_io_bps: Option<u64>,
    pub encrypt: bool,
    pub encrypt_headers: bool,
    pub secret_source: SecretSource,
    pub keyfile: Option<PathBuf>,
    pub preserve_symlinks: bool,
    pub preserve_permissions: bool,
    pub trash_source: bool,
    pub comment: Option<String>,
    pub io_priority: IoPriority,
}

impl Default for CompressOpts {
    fn default() -> Self {
        Self {
            format: None,
            level: None,
            method: None,
            dict_bytes: None,
            solid_bytes: None,
            split_bytes: None,
            smart_compress: true,
            respect_gitignore: false,
            include_hidden: true,
            include_globs: Vec::new(),
            exclude_globs: Vec::new(),
            threads: 0,
            limit_mem_bytes: None,
            limit_io_bps: None,
            encrypt: false,
            encrypt_headers: true,
            secret_source: SecretSource::None,
            keyfile: None,
            preserve_symlinks: false,
            preserve_permissions: true,
            trash_source: false,
            comment: None,
            io_priority: IoPriority::Normal,
        }
    }
}

/// Kind of planned archive operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OperationKind {
    Extract {
        archives: Vec<PathBuf>,
        inner_paths: Vec<String>,
        options: ExtractOpts,
    },
    Compress {
        inputs: Vec<PathBuf>,
        output: PathBuf,
        options: CompressOpts,
    },
    Test {
        archives: Vec<PathBuf>,
    },
}

/// Serializable SSOT plan shared across GUI, Scheduler, and CLI serializer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OperationPlan {
    pub operation: OperationKind,
}
