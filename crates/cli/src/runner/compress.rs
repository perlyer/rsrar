//! `rsrar compress` command execution with Smart Compression and split volumes.

use std::io::{self, Write};
use std::time::Instant;

use rsrar_core::{ArchiveFormatId, CancelToken, CoreError, ExitCode};
use rsrar_crypto::{Argon2Params, SecretPassword};
use rsrar_formats::{
    CreateArchiveParams, SplitVolumeWriter, create_archive, detect_from_extension,
};
use rsrar_os_integration::move_to_trash;
use rsrar_scheduler::{TransactionalFile, build_globset, write_disk_inputs};

use super::progress::CliProgress;
use super::{load_keyfile, load_password};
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
    let needs_pw = opts.encrypt
        || matches!(
            fmt,
            ArchiveFormatId::RsrarVault
                | ArchiveFormatId::TarZstdRsrar
                | ArchiveFormatId::TarGzipRsrar
        );
    if needs_pw && pw.as_ref().is_none_or(|p| p.as_bytes().is_empty()) {
        return Err(CoreError::AuthFailed(
            "encryption requested but no password provided (use --password-stdin, --password-fd, --password-file, or RSRAR_PASSWORD)".to_owned(),
        ));
    }
    let kf = load_keyfile(args.keyfile.as_deref())?;
    let inc = build_globset(&opts.include_globs)?;
    let exc = build_globset(&opts.exclude_globs)?;
    let to_stdout = out_str == "-";
    let progress = CliProgress::new(cli.quiet == 0, cli.ndjson && !to_stdout);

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
        write_disk_inputs(
            &mut *writer,
            &args.inputs,
            &opts,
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
        write_disk_inputs(
            &mut *writer,
            &args.inputs,
            &opts,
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
        write_disk_inputs(
            &mut *writer,
            &args.inputs,
            &opts,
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
        let line = serde_json::json!({
            "event": "completed",
            "status": "ok",
            "format": fmt.display_name(),
            "files_written": summary.files_written,
            "bytes_input": summary.bytes_input,
            "elapsed_ms": t0.elapsed().as_millis(),
        });
        if to_stdout {
            eprintln!("{line}");
        } else {
            println!("{line}");
        }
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
