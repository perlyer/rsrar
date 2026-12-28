//! Clap v4 CLI argument tree and `OperationPlan` conversion for `rsrar` (alias `rr`).

mod archive_ops;
mod utility_ops;

pub use archive_ops::{CompressArgs, ExtractArgs};
pub use utility_ops::{
    CatArgs, CompletionsArgs, ConfigArgs, ConvertArgs, DiffArgs, InfoArgs, ListArgs, RemoteArgs,
    TestArgs, UpdateArgs,
};

use std::path::PathBuf;

use clap::{Args, Parser, Subcommand, ValueEnum};
use rsrar_core::{
    IoPriority, OperationKind, OperationPlan, OverwritePolicy, SandboxMode, SecretSource,
};

/// Shared secret-input CLI flags flattened into subcommands that accept encrypted archives.
#[derive(Debug, Clone, Default, Args)]
pub struct SecretInputArgs {
    /// Read password from stdin
    #[arg(long = "password-stdin", conflicts_with_all = ["password_fd", "password_file"])]
    pub password_stdin: bool,

    /// Read password from open Unix file descriptor
    #[arg(long = "password-fd", conflicts_with_all = ["password_stdin", "password_file"])]
    pub password_fd: Option<u32>,

    /// Read password from file
    #[arg(long = "password-file", env = "RSRAR_PASSWORD_FILE", conflicts_with_all = ["password_stdin", "password_fd"])]
    pub password_file: Option<PathBuf>,

    /// Optional 2FA keyfile for `.rsrar` containers
    #[arg(short = 'k', long = "keyfile", env = "RSRAR_KEYFILE")]
    pub keyfile: Option<PathBuf>,
}

impl SecretInputArgs {
    /// Converts parsed CLI flags into a [`SecretSource`].
    #[must_use]
    pub fn to_secret_source(&self) -> SecretSource {
        if self.password_stdin {
            SecretSource::Stdin
        } else if let Some(fd) = self.password_fd {
            SecretSource::Fd(fd)
        } else if let Some(p) = &self.password_file {
            SecretSource::File(p.clone())
        } else {
            SecretSource::None
        }
    }
}

/// Cross-platform pure-Rust archive manager (`rsrar`).
#[derive(Debug, Parser)]
#[command(
    name = "rsrar",
    version,
    about = "Fast, pure-Rust, zero-trust archive manager",
    long_about = None,
    disable_colored_help = false
)]
pub struct Cli {
    /// Suppress non-error informational output
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    pub quiet: u8,

    /// Increase diagnostic verbosity
    #[arg(short, long, global = true, action = clap::ArgAction::Count)]
    pub verbose: u8,

    /// Color output mode
    #[arg(long, global = true, value_enum, default_value_t = ColorWhen::Auto, env = "RSRAR_COLOR")]
    pub color: ColorWhen,

    /// Emit final summary as JSON
    #[arg(long, global = true)]
    pub json: bool,

    /// Stream machine-readable NDJSON progress events
    #[arg(long, global = true)]
    pub ndjson: bool,

    /// Intentionally rejected plaintext password flag (prevents `ps aux` leaks)
    #[arg(long = "password", global = true, hide = true)]
    pub rejected_password: Option<String>,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum ColorWhen {
    Auto,
    Always,
    Never,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliOverwrite {
    Prompt,
    Always,
    Skip,
    Rename,
    Newer,
    Fail,
}

impl From<CliOverwrite> for OverwritePolicy {
    fn from(v: CliOverwrite) -> Self {
        match v {
            CliOverwrite::Prompt => Self::Prompt,
            CliOverwrite::Always => Self::Always,
            CliOverwrite::Skip => Self::Skip,
            CliOverwrite::Rename => Self::Rename,
            CliOverwrite::Newer => Self::Newer,
            CliOverwrite::Fail => Self::Fail,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliSandbox {
    Auto,
    Always,
    Strict,
}

impl From<CliSandbox> for SandboxMode {
    fn from(v: CliSandbox) -> Self {
        match v {
            CliSandbox::Auto => Self::Auto,
            CliSandbox::Always => Self::Always,
            CliSandbox::Strict => Self::Strict,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CliIoPriority {
    Idle,
    Low,
    Normal,
    High,
}

impl From<CliIoPriority> for IoPriority {
    fn from(v: CliIoPriority) -> Self {
        match v {
            CliIoPriority::Idle => Self::Idle,
            CliIoPriority::Low => Self::Low,
            CliIoPriority::Normal => Self::Normal,
            CliIoPriority::High => Self::High,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum CompletionShell {
    Bash,
    Zsh,
    Fish,
    Powershell,
    Nushell,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Extract one or more archives (supports Smart Extract)
    #[command(visible_aliases = ["x", "d"])]
    Extract(ExtractArgs),

    /// Create a new archive or chained stream (`.tar.zst`, `.7z`, `.zip`, `.tar.zst.rsrar`)
    #[command(visible_aliases = ["a", "pack", "c"])]
    Compress(CompressArgs),

    /// List entries inside an archive or remote URL
    #[command(visible_aliases = ["l", "ls"])]
    List(ListArgs),

    /// Test archive integrity and checksums
    #[command(visible_alias = "t")]
    Test(TestArgs),

    /// Display container metadata, codecs, and encryption status
    #[command(visible_alias = "i")]
    Info(InfoArgs),

    /// Stream an entry directly to stdout without writing temp files
    #[command(visible_aliases = ["view", "p"])]
    Cat(CatArgs),

    /// Batch convert archives to another format
    #[command(visible_alias = "conv")]
    Convert(ConvertArgs),

    /// Compare two archives structurally or by BLAKE3 hash
    Diff(DiffArgs),

    /// Remote HTTP/HTTPS/S3 byte-range operations
    Remote(RemoteArgs),

    /// Generate shell completion scripts or man pages
    Completions(CompletionsArgs),

    /// Show config, verify external engines, or install desktop context menus
    Config(ConfigArgs),

    /// Check for newer rsrar releases on GitHub Releases
    #[command(visible_aliases = ["self-update", "check-update"])]
    Update(UpdateArgs),
}

impl Cli {
    /// Converts supported CLI commands into a shared [`OperationPlan`].
    pub fn into_operation_plan(&self) -> Option<OperationPlan> {
        let operation = match &self.command {
            Commands::Extract(a) => OperationKind::Extract {
                archives: a.archives.clone(),
                inner_paths: a.inner_paths.clone(),
                options: a.into_opts(),
            },
            Commands::Compress(a) => OperationKind::Compress {
                inputs: a.inputs.clone(),
                output: a.output.clone(),
                options: a.into_opts(),
            },
            Commands::Test(a) => OperationKind::Test {
                archives: a.archives.clone(),
            },
            _ => return None,
        };
        Some(OperationPlan { operation })
    }
}
