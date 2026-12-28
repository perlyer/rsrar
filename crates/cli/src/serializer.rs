//! Bidirectional `OperationPlan <-> CLI tokens` serializer ensuring 100% GUI/CLI parity.

use rsrar_core::{
    ArchiveFormatId, CompressOpts, CompressionMethod, ExtractOpts, IoPriority, OperationKind,
    OperationPlan, OverwritePolicy, SandboxMode, SecretSource, ShellDialect, SmartExtractMode,
};

/// Escapes a single argument safely for the target shell dialect.
pub fn quote_arg(arg: &str, dialect: ShellDialect) -> String {
    let is_safe = !arg.is_empty()
        && arg.chars().all(|c| {
            c.is_ascii_alphanumeric()
                || matches!(c, '-' | '_' | '.' | '/' | ':' | '+')
                || (c == '=' && dialect != ShellDialect::Cmd)
        });
    if is_safe {
        return arg.to_owned();
    }
    match dialect {
        ShellDialect::Posix => format!("'{}'", arg.replace('\'', "'\\''")),
        ShellDialect::PowerShell => format!("'{}'", arg.replace('\'', "''")),
        ShellDialect::Cmd => quote_cmd_arg(arg),
    }
}

fn quote_cmd_arg(arg: &str) -> String {
    let mut out = String::with_capacity(arg.len() + 4);
    out.push('"');
    let mut backslashes = 0usize;
    for ch in arg.chars() {
        if ch == '\\' {
            backslashes += 1;
        } else if ch == '"' {
            // CommandLineToArgvW: double all preceding backslashes and escape the quote.
            for _ in 0..=(backslashes * 2) {
                out.push('\\');
            }
            out.push('"');
            backslashes = 0;
        } else {
            for _ in 0..backslashes {
                out.push('\\');
            }
            backslashes = 0;
            if ch == '%' {
                out.push_str("%%");
            } else {
                out.push(ch);
            }
        }
    }
    // Trailing backslashes before the closing quote must be doubled.
    for _ in 0..(backslashes * 2) {
        out.push('\\');
    }
    out.push('"');
    out
}

/// Formats a byte count into compact human-friendly units (`100M`, `4G`, `64K`).
pub fn format_size_flag(bytes: u64) -> String {
    const GIB: u64 = 1024 * 1024 * 1024;
    const MIB: u64 = 1024 * 1024;
    const KIB: u64 = 1024;
    if bytes > 0 && bytes.is_multiple_of(GIB) {
        format!("{}GiB", bytes / GIB)
    } else if bytes > 0 && bytes.is_multiple_of(MIB) {
        format!("{}MiB", bytes / MIB)
    } else if bytes > 0 && bytes.is_multiple_of(KIB) {
        format!("{}KiB", bytes / KIB)
    } else {
        bytes.to_string()
    }
}

/// Parses a human-friendly size string (`64K`, `100M`, `4GiB`, `512`).
pub fn parse_size_flag(s: &str) -> Option<u64> {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return None;
    }
    let lower = trimmed.to_ascii_lowercase();
    let (num_str, mult) = if let Some(n) = lower
        .strip_suffix("gib")
        .or_else(|| lower.strip_suffix('g'))
    {
        (n, 1024u64 * 1024 * 1024)
    } else if let Some(n) = lower
        .strip_suffix("mib")
        .or_else(|| lower.strip_suffix('m'))
    {
        (n, 1024u64 * 1024)
    } else if let Some(n) = lower
        .strip_suffix("kib")
        .or_else(|| lower.strip_suffix('k'))
    {
        (n, 1024u64)
    } else if let Some(n) = lower.strip_suffix("gb") {
        (n, 1_000_000_000u64)
    } else if let Some(n) = lower.strip_suffix("mb") {
        (n, 1_000_000u64)
    } else if let Some(n) = lower.strip_suffix("kb") {
        (n, 1_000u64)
    } else if let Some(n) = lower.strip_suffix('b') {
        (n, 1u64)
    } else {
        (lower.as_str(), 1u64)
    };
    num_str.trim().parse::<u64>().ok()?.checked_mul(mult)
}

/// Converts an [`OperationPlan`] into exact CLI tokens (secrets always become `--password-stdin`).
pub fn serialize_plan_to_tokens(plan: &OperationPlan) -> Vec<String> {
    let mut t = vec!["rsrar".to_owned()];
    match &plan.operation {
        OperationKind::Extract {
            archives,
            inner_paths,
            options,
        } => {
            t.push("extract".to_owned());
            push_extract_opts(&mut t, options);
            for a in archives {
                let s = a.to_string_lossy();
                if s.starts_with('-') && s != "-" {
                    t.push(format!("./{s}"));
                } else {
                    t.push(s.into_owned());
                }
            }
            if !inner_paths.is_empty() {
                t.push("--".to_owned());
                t.extend(inner_paths.iter().cloned());
            }
        }
        OperationKind::Compress {
            inputs,
            output,
            options,
        } => {
            t.push("compress".to_owned());
            push_compress_opts(&mut t, options);
            let out_s = output.to_string_lossy().into_owned();
            let needs_sep = (out_s.starts_with('-') && out_s != "-")
                || inputs.iter().any(|p| {
                    let s = p.to_string_lossy();
                    s.starts_with('-') && s != "-"
                });
            if needs_sep {
                t.push("--".to_owned());
            }
            t.push(out_s);
            for inp in inputs {
                t.push(inp.to_string_lossy().into_owned());
            }
        }
        OperationKind::Test { archives } => {
            t.push("test".to_owned());
            if archives.iter().any(|a| {
                let s = a.to_string_lossy();
                s.starts_with('-') && s != "-"
            }) {
                t.push("--".to_owned());
            }
            for a in archives {
                let s = a.to_string_lossy();
                if s.starts_with('-') && s != "-" {
                    t.push(format!("./{s}"));
                } else {
                    t.push(s.into_owned());
                }
            }
        }
    }
    t
}

/// Renders an [`OperationPlan`] as a copy-pasteable shell command line.
pub fn serialize_plan_to_string(plan: &OperationPlan, dialect: ShellDialect) -> String {
    serialize_plan_to_tokens(plan)
        .into_iter()
        .map(|tok| quote_arg(&tok, dialect))
        .collect::<Vec<_>>()
        .join(" ")
}

fn push_extract_opts(t: &mut Vec<String>, opts: &ExtractOpts) {
    if opts.output_dir.as_path() != std::path::Path::new(".") {
        t.push("--output-dir".to_owned());
        t.push(opts.output_dir.to_string_lossy().into_owned());
    }
    match opts.smart_extract {
        SmartExtractMode::Auto => {}
        SmartExtractMode::Always => t.push("--smart-extract".to_owned()),
        SmartExtractMode::Never => t.push("--no-smart-extract".to_owned()),
    }
    if opts.strip_components > 0 {
        t.push("--strip-components".to_owned());
        t.push(opts.strip_components.to_string());
    }
    if opts.overwrite != OverwritePolicy::Prompt {
        t.push("--overwrite".to_owned());
        t.push(overwrite_str(opts.overwrite).to_owned());
    }
    for g in &opts.include_globs {
        t.push("--include".to_owned());
        t.push(g.clone());
    }
    for g in &opts.exclude_globs {
        t.push("--exclude".to_owned());
        t.push(g.clone());
    }
    if opts.threads > 0 {
        t.push("--threads".to_owned());
        t.push(opts.threads.to_string());
    }
    if let Some(m) = opts.limit_mem_bytes {
        t.push("--limit-mem".to_owned());
        t.push(format_size_flag(m));
    }
    if let Some(io_bps) = opts.limit_io_bps {
        t.push("--limit-io".to_owned());
        t.push(format_size_flag(io_bps));
    }
    if let Some(enc) = &opts.encoding {
        t.push("--encoding".to_owned());
        t.push(enc.clone());
    }
    push_secret_source(t, &opts.secret_source);
    if let Some(kf) = &opts.keyfile {
        t.push("--keyfile".to_owned());
        t.push(kf.to_string_lossy().into_owned());
    }
    if opts.sandbox != SandboxMode::Auto {
        t.push("--sandbox".to_owned());
        t.push(sandbox_str(opts.sandbox).to_owned());
    }
    if !opts.preserve_motw {
        t.push("--no-preserve-motw".to_owned());
    }
    if opts.trash_source {
        t.push("--trash-source".to_owned());
    }
    if !opts.skip_os_junk {
        t.push("--include-os-junk".to_owned());
    }
    if opts.allow_unsafe_links {
        t.push("--allow-unsafe-links".to_owned());
    }
    if opts.io_priority != IoPriority::Normal {
        t.push("--io-priority".to_owned());
        t.push(io_priority_str(opts.io_priority).to_owned());
    }
}

fn push_compress_opts(t: &mut Vec<String>, opts: &CompressOpts) {
    if let Some(fmt) = opts.format {
        t.push("--format".to_owned());
        t.push(fmt.default_extension().to_owned());
    }
    if let Some(lv) = opts.level {
        t.push("--level".to_owned());
        t.push(lv.to_string());
    }
    if let Some(method) = opts.method {
        t.push("--method".to_owned());
        t.push(method_str(method).to_owned());
    }
    if let Some(d) = opts.dict_bytes {
        t.push("--dict".to_owned());
        t.push(format_size_flag(d));
    }
    if let Some(s) = opts.solid_bytes {
        t.push("--solid".to_owned());
        t.push(format_size_flag(s));
    }
    if let Some(sp) = opts.split_bytes {
        t.push("--split".to_owned());
        t.push(format_size_flag(sp));
    }
    if !opts.smart_compress {
        t.push("--no-smart-compress".to_owned());
    }
    if opts.respect_gitignore {
        t.push("--gitignore".to_owned());
    }
    if !opts.include_hidden {
        t.push("--no-hidden".to_owned());
    }
    for g in &opts.include_globs {
        t.push("--include".to_owned());
        t.push(g.clone());
    }
    for g in &opts.exclude_globs {
        t.push("--exclude".to_owned());
        t.push(g.clone());
    }
    if opts.threads > 0 {
        t.push("--threads".to_owned());
        t.push(opts.threads.to_string());
    }
    if let Some(m) = opts.limit_mem_bytes {
        t.push("--limit-mem".to_owned());
        t.push(format_size_flag(m));
    }
    if let Some(io_bps) = opts.limit_io_bps {
        t.push("--limit-io".to_owned());
        t.push(format_size_flag(io_bps));
    }
    if opts.encrypt {
        t.push("--encrypt".to_owned());
    }
    if !opts.encrypt_headers {
        t.push("--no-encrypt-headers".to_owned());
    }
    push_secret_source(t, &opts.secret_source);
    if let Some(kf) = &opts.keyfile {
        t.push("--keyfile".to_owned());
        t.push(kf.to_string_lossy().into_owned());
    }
    if opts.preserve_symlinks {
        t.push("--preserve-symlinks".to_owned());
    }
    if !opts.preserve_permissions {
        t.push("--no-preserve-permissions".to_owned());
    }
    if opts.trash_source {
        t.push("--trash-source".to_owned());
    }
    if let Some(comment) = &opts.comment {
        t.push("--comment".to_owned());
        t.push(comment.clone());
    }
    if opts.io_priority != IoPriority::Normal {
        t.push("--io-priority".to_owned());
        t.push(io_priority_str(opts.io_priority).to_owned());
    }
}

fn push_secret_source(t: &mut Vec<String>, src: &SecretSource) {
    match src {
        SecretSource::None => {}
        SecretSource::Stdin | SecretSource::EnvVar(_) | SecretSource::Interactive => {
            // Invariant: NEVER emit plaintext passwords into generated CLI commands!
            t.push("--password-stdin".to_owned());
        }
        SecretSource::Fd(fd) => {
            t.push("--password-fd".to_owned());
            t.push(fd.to_string());
        }
        SecretSource::File(p) => {
            t.push("--password-file".to_owned());
            t.push(p.to_string_lossy().into_owned());
        }
    }
}

const fn overwrite_str(p: OverwritePolicy) -> &'static str {
    match p {
        OverwritePolicy::Prompt => "prompt",
        OverwritePolicy::Always => "always",
        OverwritePolicy::Skip => "skip",
        OverwritePolicy::Rename => "rename",
        OverwritePolicy::Newer => "newer",
        OverwritePolicy::Fail => "fail",
    }
}

const fn sandbox_str(s: SandboxMode) -> &'static str {
    match s {
        SandboxMode::Auto => "auto",
        SandboxMode::Always => "always",
        SandboxMode::Strict => "strict",
    }
}

const fn io_priority_str(p: IoPriority) -> &'static str {
    match p {
        IoPriority::Idle => "idle",
        IoPriority::Low => "low",
        IoPriority::Normal => "normal",
        IoPriority::High => "high",
    }
}

const fn method_str(m: CompressionMethod) -> &'static str {
    match m {
        CompressionMethod::Store => "store",
        CompressionMethod::Deflate => "deflate",
        CompressionMethod::Deflate64 => "deflate64",
        CompressionMethod::Bzip2 => "bzip2",
        CompressionMethod::Lzma => "lzma",
        CompressionMethod::Lzma2 => "lzma2",
        CompressionMethod::Zstd => "zstd",
        CompressionMethod::Lz4 => "lz4",
        CompressionMethod::Brotli => "brotli",
        CompressionMethod::Ppmd => "ppmd",
        CompressionMethod::Lzfse => "lzfse",
        CompressionMethod::Xpress => "xpress",
        CompressionMethod::Lzx => "lzx",
        CompressionMethod::Rar => "rar",
        CompressionMethod::Aead => "aead",
        CompressionMethod::Lzms => "lzms",
        CompressionMethod::Unknown => "unknown",
    }
}

/// Parses a compression method flag (`-m zstd`) into [`CompressionMethod`].
pub fn parse_method_flag(s: &str) -> Option<CompressionMethod> {
    match s.trim().to_ascii_lowercase().as_str() {
        "store" | "copy" => Some(CompressionMethod::Store),
        "deflate" => Some(CompressionMethod::Deflate),
        "deflate64" => Some(CompressionMethod::Deflate64),
        "bzip2" | "bz2" => Some(CompressionMethod::Bzip2),
        "lzma" => Some(CompressionMethod::Lzma),
        "lzma2" | "xz" => Some(CompressionMethod::Lzma2),
        "zstd" | "zst" => Some(CompressionMethod::Zstd),
        "lz4" => Some(CompressionMethod::Lz4),
        "brotli" | "br" => Some(CompressionMethod::Brotli),
        "ppmd" => Some(CompressionMethod::Ppmd),
        "lzfse" => Some(CompressionMethod::Lzfse),
        "xpress" => Some(CompressionMethod::Xpress),
        "lzx" => Some(CompressionMethod::Lzx),
        "rar" => Some(CompressionMethod::Rar),
        "aead" => Some(CompressionMethod::Aead),
        "lzms" => Some(CompressionMethod::Lzms),
        _ => None,
    }
}

/// Parses a format string flag (`-f tar.zst.rsrar`) into [`ArchiveFormatId`].
pub fn parse_format_flag(s: &str) -> Option<ArchiveFormatId> {
    let lower = s.trim().trim_start_matches('.').to_ascii_lowercase();
    match lower.as_str() {
        "zip" => Some(ArchiveFormatId::Zip),
        "7z" | "sevenz" => Some(ArchiveFormatId::SevenZ),
        "tar" => Some(ArchiveFormatId::Tar),
        "gz" | "gzip" => Some(ArchiveFormatId::Gzip),
        "zst" | "zstd" => Some(ArchiveFormatId::Zstd),
        "xz" => Some(ArchiveFormatId::Xz),
        "bz2" | "bzip2" => Some(ArchiveFormatId::Bzip2),
        "lz4" => Some(ArchiveFormatId::Lz4),
        "br" | "brotli" => Some(ArchiveFormatId::Brotli),
        "tar.gz" | "tgz" => Some(ArchiveFormatId::TarGzip),
        "tar.zst" | "tzst" => Some(ArchiveFormatId::TarZstd),
        "tar.xz" | "txz" => Some(ArchiveFormatId::TarXz),
        "tar.bz2" | "tbz2" => Some(ArchiveFormatId::TarBzip2),
        "tar.lz4" => Some(ArchiveFormatId::TarLz4),
        "tar.br" => Some(ArchiveFormatId::TarBrotli),
        "rsrar" => Some(ArchiveFormatId::RsrarVault),
        "tar.zst.rsrar" | "zst.rsrar" => Some(ArchiveFormatId::TarZstdRsrar),
        "tar.gz.rsrar" | "gz.rsrar" => Some(ArchiveFormatId::TarGzipRsrar),
        "rar" => Some(ArchiveFormatId::Rar5),
        _ => None,
    }
}
