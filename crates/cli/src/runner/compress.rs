//! `rsrar compress` command execution with Smart Compression and split volumes.

use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

use globset::GlobSet;
use ignore::WalkBuilder;
use rsrar_core::{ArchiveFormatId, CancelToken, CoreError, ExitCode, ProgressSink, WriteEntryMeta};
use rsrar_crypto::{Argon2Params, SecretPassword};
use rsrar_formats::{
    CreateArchiveParams, SplitVolumeWriter, create_archive, detect_from_extension,
};
use rsrar_os_integration::move_to_trash;
use rsrar_scheduler::{CompressionAdvice, TransactionalFile, analyze_for_compression};

use super::progress::CliProgress;
use super::{build_globset, load_keyfile, load_password};
use crate::args::{Cli, CompressArgs};

pub(super) fn cmd_compress(
    cli: &Cli,
    args: &CompressArgs,
    env_pw: Option<SecretPassword>,
    cancel: &CancelToken,
) -> Result<ExitCode, CoreError> {
    let t0 = Instant::now();
    let opts = args.into_opts();
    let out_str = args.output.to_string_lossy();
    let fmt = opts
        .format
        .or_else(|| detect_from_extension(&out_str))
        .unwrap_or(ArchiveFormatId::TarZstd);
    let pw = load_password(
        args.password_stdin,
        args.password_fd,
        args.password_file.as_deref(),
        env_pw,
    )?;
    let kf = load_keyfile(args.keyfile.as_deref())?;
    let inc = build_globset(&opts.include_globs)?;
    let exc = build_globset(&opts.exclude_globs)?;
    let progress = CliProgress::new(cli.quiet == 0, cli.ndjson);

    let to_stdout = out_str == "-";
    let split_size = opts.split_bytes.filter(|&sz| sz > 0 && !to_stdout);
    let params = CreateArchiveParams {
        format: fmt,
        method: opts.method,
        level: opts.level,
        password: pw.as_ref(),
        keyfile: kf.as_ref(),
        encrypt_headers: opts.encrypt_headers,
        argon2: Argon2Params::default(),
    };

    let summary = if let Some(vol_size) = split_size {
        let (split_writer, commit) = SplitVolumeWriter::create(&args.output, vol_size)?;
        let mut writer = create_archive(split_writer, &params)?;
        write_inputs(
            &mut *writer,
            &args.inputs,
            opts.respect_gitignore,
            opts.include_hidden,
            opts.smart_compress,
            inc.as_ref(),
            exc.as_ref(),
            &progress,
            cancel,
        )?;
        let s = writer.finish(cancel)?;
        let _parts = commit.commit()?;
        s
    } else if !to_stdout {
        let (file_handle, tx_guard) = TransactionalFile::create(&args.output)?;
        let mut writer = create_archive(file_handle, &params)?;
        write_inputs(
            &mut *writer,
            &args.inputs,
            opts.respect_gitignore,
            opts.include_hidden,
            opts.smart_compress,
            inc.as_ref(),
            exc.as_ref(),
            &progress,
            cancel,
        )?;
        let s = writer.finish(cancel)?;
        tx_guard.commit()?;
        s
    } else {
        // Stdout pipe mode spools via an unlinked temp file (satisfies Seek + 'static + bounded RAM).
        let spool = tempfile::tempfile()?;
        let mut reader = spool.try_clone()?;
        let mut writer = create_archive(spool, &params)?;
        write_inputs(
            &mut *writer,
            &args.inputs,
            opts.respect_gitignore,
            opts.include_hidden,
            opts.smart_compress,
            inc.as_ref(),
            exc.as_ref(),
            &progress,
            cancel,
        )?;
        let s = writer.finish(cancel)?;
        io::Seek::seek(&mut reader, io::SeekFrom::Start(0))?;
        io::copy(&mut reader, &mut io::stdout().lock())?;
        io::stdout().flush()?;
        s
    };

    progress.finish();
    if args.trash_source {
        for inp in &args.inputs {
            if inp.as_os_str() != "-" {
                let _ = move_to_trash(inp);
            }
        }
    }
    if cli.json || cli.ndjson {
        println!(
            "{}",
            serde_json::json!({
                "event": "completed",
                "status": "ok",
                "format": fmt.display_name(),
                "files_written": summary.files_written,
                "bytes_input": summary.bytes_input,
                "elapsed_ms": t0.elapsed().as_millis(),
            })
        );
    } else if cli.quiet == 0 {
        eprintln!(
            "Created {} ({} file(s), {} input bytes)",
            args.output.display(),
            summary.files_written,
            summary.bytes_input
        );
    }
    Ok(ExitCode::Ok)
}

pub(super) fn write_inputs(
    writer: &mut dyn rsrar_core::ArchiveWriter,
    inputs: &[PathBuf],
    respect_gitignore: bool,
    include_hidden: bool,
    smart_compress: bool,
    inc: Option<&GlobSet>,
    exc: Option<&GlobSet>,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<(), CoreError> {
    for input in inputs {
        if input.as_os_str() == "-" {
            let mut buf = Vec::new();
            io::stdin().read_to_end(&mut buf)?;
            let meta = WriteEntryMeta {
                archive_path: "stdin.bin".to_owned(),
                is_dir: false,
                size_hint: Some(buf.len() as u64),
                mtime_unix_sec: None,
                unix_mode: Some(0o644),
                symlink_target: None,
                force_store: smart_compress
                    && analyze_for_compression(buf.get(..8192).unwrap_or(&buf), None)
                        == CompressionAdvice::Store,
            };
            writer.add_entry(meta, &mut &buf[..], progress, cancel)?;
            continue;
        }
        if input.is_file() {
            let name = input
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("file.bin")
                .to_owned();
            add_disk_file(writer, input, &name, smart_compress, progress, cancel)?;
        } else if input.is_dir() {
            let base = input.parent().unwrap_or(input);
            let mut wb = WalkBuilder::new(input);
            wb.hidden(!include_hidden)
                .git_ignore(respect_gitignore)
                .git_global(respect_gitignore)
                .git_exclude(respect_gitignore)
                .ignore(respect_gitignore);
            for dent in wb.build().flatten() {
                cancel.check_or_wait()?;
                let p = dent.path();
                if p == input {
                    continue;
                }
                let rel = p
                    .strip_prefix(base)
                    .unwrap_or(p)
                    .to_string_lossy()
                    .replace('\\', "/");
                if let Some(f) = inc
                    && !f.is_match(&rel)
                {
                    continue;
                }
                if let Some(f) = exc
                    && f.is_match(&rel)
                {
                    continue;
                }
                if p.is_file() {
                    add_disk_file(writer, p, &rel, smart_compress, progress, cancel)?;
                }
            }
        } else {
            return Err(CoreError::NotFound(input.display().to_string()));
        }
    }
    Ok(())
}

fn add_disk_file(
    writer: &mut dyn rsrar_core::ArchiveWriter,
    disk_path: &Path,
    archive_path: &str,
    smart_compress: bool,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<(), CoreError> {
    let mut f = std::fs::File::open(disk_path)?;
    let md = f.metadata()?;
    let force_store = if smart_compress && md.len() >= 64 {
        let mut head = vec![0u8; usize::try_from(md.len().min(8192)).unwrap_or(8192)];
        let n = f.read(&mut head)?;
        let advice = analyze_for_compression(head.get(..n).unwrap_or(&[]), None);
        drop(f);
        f = std::fs::File::open(disk_path)?;
        advice == CompressionAdvice::Store
    } else {
        false
    };
    let meta = WriteEntryMeta {
        archive_path: archive_path.to_owned(),
        is_dir: false,
        size_hint: Some(md.len()),
        mtime_unix_sec: None,
        unix_mode: Some(0o644),
        symlink_target: None,
        force_store,
    };
    writer.add_entry(meta, &mut f, progress, cancel)
}
