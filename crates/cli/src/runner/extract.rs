//! `rsrar extract` command execution.

use std::io;
use std::time::Instant;

use rsrar_core::{CancelToken, CoreError, ExitCode, SafeEntrySink};
use rsrar_crypto::SecretPassword;
use rsrar_formats::open_archive;
use rsrar_os_integration::move_to_trash;
use rsrar_scheduler::plan_smart_extract;
use rsrar_security::{CapStdExtractionSink, ExtractionOptions};

use super::progress::{CliProgress, NdjsonCompleted, NdjsonStarted};
use super::{build_globset, load_keyfile, load_password, open_source_backend};
use crate::args::{Cli, ExtractArgs};

pub(super) fn cmd_extract(
    cli: &Cli,
    args: &ExtractArgs,
    env_pw: Option<SecretPassword>,
    cancel: &CancelToken,
) -> Result<ExitCode, CoreError> {
    let t0 = Instant::now();
    let opts = args.into_opts();
    let pw = load_password(
        args.password_stdin,
        args.password_fd,
        args.password_file.as_deref(),
        env_pw,
    )?;
    let kf = load_keyfile(args.keyfile.as_deref())?;
    let inc = build_globset(&opts.include_globs)?;
    let exc = build_globset(&opts.exclude_globs)?;
    let inner_filter = build_globset(&args.inner_paths)?;
    let progress = CliProgress::new(cli.quiet == 0, cli.ndjson);

    let mut total_files = 0u32;
    let mut total_bytes = 0u64;

    for archive_path in &args.archives {
        let spec = archive_path.to_string_lossy();
        let (backend, hint, taint) = open_source_backend(&spec)?;
        let reader = open_archive(backend, hint.as_deref(), pw.clone(), kf.clone())?;
        let info = reader.format_info();

        if cli.ndjson {
            let started = NdjsonStarted {
                event: "started",
                op: "extract",
                archive: &spec,
                format: info.format.display_name(),
            };
            if let Ok(line) = serde_json::to_string(&started) {
                println!("{line}");
            }
        }

        let mut entries = Vec::new();
        reader.scan_entries(
            &mut |e| {
                entries.push(e);
                Ok(())
            },
            cancel,
        )?;
        let path_strs: Vec<String> = entries
            .iter()
            .map(|e| String::from_utf8_lossy(&e.raw_path).into_owned())
            .collect();
        let path_refs: Vec<&str> = path_strs.iter().map(String::as_str).collect();
        let smart_plan = plan_smart_extract(
            &opts.output_dir,
            archive_path,
            &path_refs,
            opts.smart_extract,
        );

        let has_filter = inner_filter.is_some() || inc.is_some() || exc.is_some();
        let selected: Vec<u32> = entries
            .iter()
            .zip(path_strs.iter())
            .filter_map(|(e, p)| {
                if let Some(f) = &inner_filter
                    && !f.is_match(p)
                {
                    return None;
                }
                if let Some(f) = &inc
                    && !f.is_match(p)
                {
                    return None;
                }
                if let Some(f) = &exc
                    && f.is_match(p)
                {
                    return None;
                }
                Some(e.index)
            })
            .collect();

        if has_filter && selected.is_empty() {
            continue;
        }

        let sink_opts = ExtractionOptions {
            overwrite: match opts.overwrite {
                rsrar_core::OverwritePolicy::Prompt => {
                    if std::io::IsTerminal::is_terminal(&io::stdin()) {
                        rsrar_core::OverwritePolicy::Always
                    } else {
                        rsrar_core::OverwritePolicy::Fail
                    }
                }
                other => other,
            },
            strip_components: opts.strip_components,
            skip_os_junk: opts.skip_os_junk,
            preserve_motw: opts.preserve_motw,
            allow_unsafe_links: opts.allow_unsafe_links,
            preserve_permissions: true,
            taint_origin: taint,
            quota: rsrar_security::QuotaConfig {
                max_total_bytes: opts.limit_mem_bytes.map(|m| m.saturating_mul(16)),
                ..Default::default()
            },
        };

        let sink = CapStdExtractionSink::new(&smart_plan.destination, sink_opts)?;
        let compressed_len = std::fs::metadata(archive_path).map_or(0, |m| m.len());
        sink.set_compressed_hint(compressed_len);
        let report = match reader.extract_entries(&selected, &sink, &progress, cancel) {
            Ok(r) => r,
            Err(e) => {
                sink.rollback();
                return Err(e);
            }
        };
        total_files = total_files.saturating_add(report.files_extracted);
        total_bytes = total_bytes.saturating_add(report.bytes_written);

        if args.trash_source
            && spec != "-"
            && !spec.starts_with("http://")
            && !spec.starts_with("https://")
            && !spec.starts_with("s3://")
        {
            let _ = move_to_trash(archive_path);
        }
    }

    progress.finish();
    if cli.ndjson {
        let done = NdjsonCompleted {
            event: "completed",
            status: "ok",
            files_done: total_files,
            bytes_unpacked: total_bytes,
            elapsed_ms: t0.elapsed().as_millis(),
        };
        if let Ok(line) = serde_json::to_string(&done) {
            println!("{line}");
        }
    } else if cli.json {
        println!(
            "{}",
            serde_json::json!({
                "status": "ok",
                "files_extracted": total_files,
                "bytes_written": total_bytes,
                "elapsed_ms": t0.elapsed().as_millis(),
            })
        );
    } else if cli.quiet == 0 {
        eprintln!("Extracted {total_files} file(s) ({total_bytes} bytes)");
    }
    Ok(ExitCode::Ok)
}
