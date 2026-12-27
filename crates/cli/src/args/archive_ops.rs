//! CLI argument structs for `extract` and `compress` subcommands.

use std::path::PathBuf;

use clap::Args;
use rsrar_core::{CompressOpts, ExtractOpts, OverwritePolicy, SecretSource, SmartExtractMode};

use super::{CliIoPriority, CliOverwrite, CliSandbox};
use crate::serializer::{parse_format_flag, parse_method_flag, parse_size_flag};

#[derive(Debug, Args)]
pub struct ExtractArgs {
    /// Destination directory
    #[arg(
        short = 'd',
        short_alias = 'C',
        long = "output-dir",
        default_value = ".",
        env = "RSRAR_OUTPUT_DIR"
    )]
    pub output_dir: PathBuf,

    /// Force Smart Extract subfolder creation
    #[arg(long = "smart-extract", conflicts_with_all = ["no_smart_extract", "here"])]
    pub smart_extract: bool,

    /// Disable Smart Extract (extract directly into output dir)
    #[arg(long = "no-smart-extract")]
    pub no_smart_extract: bool,

    /// Shorthand for --no-smart-extract
    #[arg(long = "here")]
    pub here: bool,

    /// Strip N leading path components
    #[arg(long = "strip-components", default_value_t = 0)]
    pub strip_components: u32,

    /// Conflict policy
    #[arg(
        short = 'o',
        long = "overwrite",
        value_enum,
        env = "RSRAR_OVERWRITE",
        conflicts_with_all = ["yes", "no_clobber"]
    )]
    pub overwrite: Option<CliOverwrite>,

    /// Always overwrite existing files
    #[arg(short = 'y', long = "yes", conflicts_with = "no_clobber")]
    pub yes: bool,

    /// Skip existing files
    #[arg(short = 'n', long = "no-clobber")]
    pub no_clobber: bool,

    /// Include only matching glob patterns
    #[arg(short = 'g', long = "include")]
    pub include: Vec<String>,

    /// Exclude matching glob patterns
    #[arg(short = 'x', long = "exclude")]
    pub exclude: Vec<String>,

    /// Max worker threads (0 = all logical cores)
    #[arg(
        short = 'T',
        short_alias = 'j',
        long = "threads",
        default_value_t = 0,
        env = "RSRAR_THREADS"
    )]
    pub threads: u32,

    /// Memory quota (e.g., 512MiB, 2GiB)
    #[arg(long = "limit-mem", env = "RSRAR_LIMIT_MEM")]
    pub limit_mem: Option<String>,

    /// I/O bandwidth limit (e.g., 50MiB, 100M)
    #[arg(long = "limit-io", env = "RSRAR_LIMIT_IO")]
    pub limit_io: Option<String>,

    /// Legacy filename encoding (`utf-8`, `cp866`, `windows-1251`, `shift-jis`, `gbk`)
    #[arg(short = 'E', long = "encoding", env = "RSRAR_ENCODING")]
    pub encoding: Option<String>,

    /// Read password from stdin
    #[arg(long = "password-stdin")]
    pub password_stdin: bool,

    /// Read password from open Unix file descriptor
    #[arg(long = "password-fd")]
    pub password_fd: Option<u32>,

    /// Read password from file
    #[arg(long = "password-file", env = "RSRAR_PASSWORD_FILE")]
    pub password_file: Option<PathBuf>,

    /// Optional 2FA keyfile for `.rsrar` containers
    #[arg(short = 'k', long = "keyfile", env = "RSRAR_KEYFILE")]
    pub keyfile: Option<PathBuf>,

    /// Worker sandbox mode
    #[arg(long = "sandbox", value_enum, default_value_t = CliSandbox::Auto, env = "RSRAR_SANDBOX")]
    pub sandbox: CliSandbox,

    /// Disable MOTW / Quarantine propagation
    #[arg(long = "no-preserve-motw")]
    pub no_preserve_motw: bool,

    /// Move source archive to OS Trash after successful extraction
    #[arg(long = "trash-source")]
    pub trash_source: bool,

    /// Do not skip OS junk files (`.DS_Store`, `Thumbs.db`, `__MACOSX/`)
    #[arg(long = "include-os-junk")]
    pub include_os_junk: bool,

    /// Allow symlinks pointing outside extraction root
    #[arg(long = "allow-unsafe-links")]
    pub allow_unsafe_links: bool,

    /// I/O scheduler priority
    #[arg(long = "io-priority", value_enum, default_value_t = CliIoPriority::Normal)]
    pub io_priority: CliIoPriority,

    /// Archive path(s) (use `-` for stdin)
    #[arg(required = true)]
    pub archives: Vec<PathBuf>,

    /// Optional inner entry globs after `--`
    #[arg(last = true)]
    pub inner_paths: Vec<String>,
}

impl ExtractArgs {
    pub fn into_opts(&self) -> ExtractOpts {
        let smart_extract = if self.no_smart_extract || self.here {
            SmartExtractMode::Never
        } else if self.smart_extract {
            SmartExtractMode::Always
        } else {
            SmartExtractMode::Auto
        };
        let overwrite = if self.yes {
            OverwritePolicy::Always
        } else if self.no_clobber {
            OverwritePolicy::Skip
        } else {
            self.overwrite.map_or(OverwritePolicy::Prompt, Into::into)
        };
        let secret_source = if self.password_stdin {
            SecretSource::Stdin
        } else if let Some(fd) = self.password_fd {
            SecretSource::Fd(fd)
        } else if let Some(p) = &self.password_file {
            SecretSource::File(p.clone())
        } else {
            SecretSource::None
        };
        ExtractOpts {
            output_dir: self.output_dir.clone(),
            smart_extract,
            strip_components: self.strip_components,
            overwrite,
            include_globs: self.include.clone(),
            exclude_globs: self.exclude.clone(),
            threads: self.threads,
            limit_mem_bytes: self.limit_mem.as_deref().and_then(parse_size_flag),
            limit_io_bps: self.limit_io.as_deref().and_then(parse_size_flag),
            encoding: self.encoding.clone(),
            secret_source,
            keyfile: self.keyfile.clone(),
            sandbox: self.sandbox.into(),
            preserve_motw: !self.no_preserve_motw,
            trash_source: self.trash_source,
            skip_os_junk: !self.include_os_junk,
            allow_unsafe_links: self.allow_unsafe_links,
            io_priority: self.io_priority.into(),
        }
    }
}

#[derive(Debug, Args)]
pub struct CompressArgs {
    /// Explicit archive format (`7z`, `zip`, `tar.zst`, `tar.xz`, `tar.gz`, `tar.zst.rsrar`, ...)
    #[arg(short = 'f', long = "format")]
    pub format: Option<String>,

    /// Compression level (0 = Store, 1..22)
    #[arg(short = 'l', long = "level", env = "RSRAR_LEVEL")]
    pub level: Option<u8>,

    /// Explicit compression method (`store`, `deflate`, `bzip2`, `lzma`, `lzma2`, `zstd`, `lz4`, `brotli`, `ppmd`)
    #[arg(short = 'm', long = "method")]
    pub method: Option<String>,

    /// Dictionary size (`64MiB`)
    #[arg(long = "dict")]
    pub dict: Option<String>,

    /// Solid block size (`64MiB`, `4GiB`)
    #[arg(long = "solid")]
    pub solid: Option<String>,

    /// Multi-volume split size (`100M`, `4G`)
    #[arg(long = "split")]
    pub split: Option<String>,

    /// Disable Smart Compression (do not auto-store compressed media/high-entropy blobs)
    #[arg(long = "no-smart-compress")]
    pub no_smart_compress: bool,

    /// Respect `.gitignore` and `.ignore` rules
    #[arg(long = "gitignore")]
    pub gitignore: bool,

    /// Exclude hidden dotfiles
    #[arg(long = "no-hidden")]
    pub no_hidden: bool,

    /// Include only matching globs
    #[arg(short = 'g', long = "include")]
    pub include: Vec<String>,

    /// Exclude matching globs
    #[arg(short = 'x', long = "exclude")]
    pub exclude: Vec<String>,

    /// Max worker threads (0 = all logical cores)
    #[arg(short = 'T', short_alias = 'j', long = "threads", default_value_t = 0)]
    pub threads: u32,

    /// Memory quota (e.g., 512MiB, 2GiB)
    #[arg(long = "limit-mem", env = "RSRAR_LIMIT_MEM")]
    pub limit_mem: Option<String>,

    /// I/O bandwidth limit (e.g., 50MiB, 100M)
    #[arg(long = "limit-io", env = "RSRAR_LIMIT_IO")]
    pub limit_io: Option<String>,

    /// Enable archive encryption
    #[arg(short = 'e', long = "encrypt")]
    pub encrypt: bool,

    /// Explicitly enable header encryption (default)
    #[arg(long = "encrypt-headers", conflicts_with = "no_encrypt_headers")]
    pub encrypt_headers: bool,

    /// Disable header encryption (where optional)
    #[arg(long = "no-encrypt-headers")]
    pub no_encrypt_headers: bool,

    /// Read password from stdin
    #[arg(long = "password-stdin")]
    pub password_stdin: bool,

    /// Read password from open Unix file descriptor
    #[arg(long = "password-fd")]
    pub password_fd: Option<u32>,

    /// Read password from file
    #[arg(long = "password-file", env = "RSRAR_PASSWORD_FILE")]
    pub password_file: Option<PathBuf>,

    /// Optional 2FA keyfile for `.rsrar` containers
    #[arg(short = 'k', long = "keyfile", env = "RSRAR_KEYFILE")]
    pub keyfile: Option<PathBuf>,

    /// Store symlinks as symlink entries instead of dereferencing
    #[arg(long = "preserve-symlinks")]
    pub preserve_symlinks: bool,

    /// Do not preserve Unix file permissions inside the archive
    #[arg(long = "no-preserve-permissions")]
    pub no_preserve_permissions: bool,

    /// Optional archive comment
    #[arg(long = "comment")]
    pub comment: Option<String>,

    /// Move input files to OS Trash after successful creation
    #[arg(long = "trash-source")]
    pub trash_source: bool,

    /// I/O scheduler priority
    #[arg(long = "io-priority", value_enum, default_value_t = CliIoPriority::Normal)]
    pub io_priority: CliIoPriority,

    /// Output archive path (use `-` for stdout)
    pub output: PathBuf,

    /// Input files or directories (use `-` for stdin)
    #[arg(required = true)]
    pub inputs: Vec<PathBuf>,
}

impl CompressArgs {
    pub fn into_opts(&self) -> CompressOpts {
        let secret_source = if self.password_stdin {
            SecretSource::Stdin
        } else if let Some(fd) = self.password_fd {
            SecretSource::Fd(fd)
        } else if let Some(p) = &self.password_file {
            SecretSource::File(p.clone())
        } else {
            SecretSource::None
        };
        CompressOpts {
            format: self.format.as_deref().and_then(parse_format_flag),
            level: self.level,
            method: self.method.as_deref().and_then(parse_method_flag),
            dict_bytes: self.dict.as_deref().and_then(parse_size_flag),
            solid_bytes: self.solid.as_deref().and_then(parse_size_flag),
            split_bytes: self.split.as_deref().and_then(parse_size_flag),
            smart_compress: !self.no_smart_compress,
            respect_gitignore: self.gitignore,
            include_hidden: !self.no_hidden,
            include_globs: self.include.clone(),
            exclude_globs: self.exclude.clone(),
            threads: self.threads,
            limit_mem_bytes: self.limit_mem.as_deref().and_then(parse_size_flag),
            limit_io_bps: self.limit_io.as_deref().and_then(parse_size_flag),
            encrypt: self.encrypt,
            encrypt_headers: !self.no_encrypt_headers || self.encrypt_headers,
            secret_source,
            keyfile: self.keyfile.clone(),
            preserve_symlinks: self.preserve_symlinks,
            preserve_permissions: !self.no_preserve_permissions,
            trash_source: self.trash_source,
            comment: self.comment.clone(),
            io_priority: self.io_priority.into(),
        }
    }
}
