//! CLI argument structs for `list`, `test`, `info`, `cat`, `convert`, `diff`, `remote`,
//! `completions`, and `config`.

use std::path::PathBuf;

use clap::Args;

use super::CompletionShell;

#[derive(Debug, Args)]
pub struct ListArgs {
    /// Display as Unicode tree
    #[arg(long)]
    pub tree: bool,
    /// Display flat paths only (default when piped)
    #[arg(long)]
    pub flat: bool,
    /// Filename encoding override
    #[arg(short = 'E', long)]
    pub encoding: Option<String>,
    #[arg(long = "password-stdin")]
    pub password_stdin: bool,
    #[arg(long = "password-file")]
    pub password_file: Option<PathBuf>,
    #[arg(short = 'k', long)]
    pub keyfile: Option<PathBuf>,
    pub archive: String,
}

#[derive(Debug, Args)]
pub struct TestArgs {
    #[arg(long = "password-stdin")]
    pub password_stdin: bool,
    #[arg(long = "password-file")]
    pub password_file: Option<PathBuf>,
    #[arg(short = 'k', long)]
    pub keyfile: Option<PathBuf>,
    #[arg(required = true)]
    pub archives: Vec<PathBuf>,
}

#[derive(Debug, Args)]
pub struct InfoArgs {
    #[arg(long = "password-stdin")]
    pub password_stdin: bool,
    #[arg(long = "password-file")]
    pub password_file: Option<PathBuf>,
    #[arg(short = 'k', long)]
    pub keyfile: Option<PathBuf>,
    pub archive: String,
}

#[derive(Debug, Args)]
pub struct CatArgs {
    /// Allow dumping raw binary bytes to an interactive TTY
    #[arg(long)]
    pub raw: bool,
    #[arg(long = "password-stdin")]
    pub password_stdin: bool,
    #[arg(long = "password-file")]
    pub password_file: Option<PathBuf>,
    #[arg(short = 'k', long)]
    pub keyfile: Option<PathBuf>,
    pub archive: String,
    #[arg(required = true)]
    pub paths: Vec<String>,
}

#[derive(Debug, Args)]
pub struct ConvertArgs {
    #[arg(long = "to")]
    pub to_format: String,
    #[arg(short = 'd', long = "output-dir")]
    pub output_dir: Option<PathBuf>,
    #[arg(long = "trash-source")]
    pub trash_source: bool,
    #[arg(required = true)]
    pub inputs: Vec<PathBuf>,
}

#[derive(Debug, Args)]
pub struct DiffArgs {
    /// Compare file contents with BLAKE3 instead of metadata/CRC32
    #[arg(long)]
    pub deep: bool,
    pub archive_a: PathBuf,
    pub archive_b: PathBuf,
}

#[derive(Debug, Args)]
pub struct RemoteArgs {
    /// Sub-action (`l`, `x`, `i`, `cat`)
    pub action: String,
    pub url: String,
    #[arg(short = 'd', long = "output-dir", default_value = ".")]
    pub output_dir: PathBuf,
    pub inner_paths: Vec<String>,
}

#[derive(Debug, Args)]
pub struct CompletionsArgs {
    #[arg(value_enum)]
    pub shell: CompletionShell,
    /// Emit alias for `rr`
    #[arg(long)]
    pub alias: Option<String>,
    /// Optional directory to generate man pages into
    #[arg(long)]
    pub man: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct ConfigArgs {
    /// Action (`show`, `path`, `check`, `check-update`, `install-desktop-actions`, `register-associations`)
    #[arg(default_value = "show")]
    pub action: String,
}

#[derive(Debug, Args)]
pub struct UpdateArgs {
    /// Release channel (`stable` or `beta`)
    #[arg(long, default_value = "stable")]
    pub channel: String,
    /// Optional custom updater manifest URL (`latest.json`)
    #[arg(long)]
    pub endpoint: Option<String>,
}
