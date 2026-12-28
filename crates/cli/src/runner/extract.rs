//! `rsrar extract` command execution.

use std::io;
use std::time::Instant;

use rsrar_core::{CancelToken, CoreError, ExitCode, OverwritePolicy, SandboxMode};
use rsrar_crypto::SecretPassword;
use rsrar_formats::open_archive;
use rsrar_os_integration::{apply_current_thread_io_priority, expand_user_path, move_to_trash};
use rsrar_scheduler::{build_globset, extract_with_reader};
use rsrar_vfs::{EncodingId, decode_name};

use super::progress::{CliProgress, NdjsonCompleted, NdjsonStarted};
use super::{load_keyfile, load_password, open_source_backend};
use crate::args::{Cli, ExtractArgs};

pub(super) fn cmd_extract(
    cli: &Cli,
    args: &ExtractArgs,
    env_pw: Option<SecretPassword>,
    cancel: &CancelToken,
) -> Result<ExitCode, CoreError> {
    let t0 = Instant::now();
    let mut opts = args.into_opts();
    opts.output_dir = expand_user_path(&opts.output_dir.to_string_lossy());
    if opts.sandbox == SandboxMode::Strict && !cfg!(any(target_os = "macos", target_os = "linux")) {
        return Err(CoreError::Worker(
            "strict sandbox mode requires an active OS filesystem/network jail (unavailable on this platform)".to_owned(),
        ));
    }
    let _ = apply_current_thread_io_priority(opts.io_priority);
    let pw = load_password(&args.secrets.to_secret_source(), env_pw)?;
    let kf = load_keyfile(args.secrets.keyfile.as_deref())?;
    let forced_enc = opts.encoding.as_deref().and_then(EncodingId::from_label);
    let inc = build_globset(&opts.include_globs)?;
    let exc = build_globset(&opts.exclude_globs)?;
    let inner_filter = build_globset(&args.inner_paths)?;
    let progress = CliProgress::new(cli.quiet == 0, cli.ndjson);

    let mut total_files = 0u32;
    let mut total_bytes = 0u64;

    for archive_path in &args.archives {
        let spec = archive_path.to_string_lossy();
        let opened = open_source_backend(&spec)?;
        let compressed_len = opened.backend.len();
        let reader = open_archive(
            std::sync::Arc::clone(&opened.backend),
            opened.open_hint.as_deref(),
            pw.clone(),
            kf.clone(),
        )?;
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
            .map(|e| {
                if let Some(enc) = forced_enc {
                    decode_name(&e.raw_path, enc)
                } else {
                    String::from_utf8_lossy(&e.raw_path).into_owned()
                }
            })
            .collect();
        let path_refs: Vec<&str> = path_strs.iter().map(String::as_str).collect();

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

        let mut archive_opts = opts.clone();
        let hint_path = opened.open_hint.as_deref().unwrap_or(archive_path);
        if archive_opts.overwrite == OverwritePolicy::Prompt {
            let smart_plan = rsrar_scheduler::plan_smart_extract(
                &archive_opts.output_dir,
                hint_path,
                &path_refs,
                archive_opts.smart_extract,
            );
            let has_conflict = entries.iter().zip(path_strs.iter()).any(|(e, p)| {
                if has_filter && !selected.contains(&e.index) {
                    return false;
                }
                if matches!(e.kind, rsrar_core::EntryKind::Directory) {
                    return false;
                }
                let Ok(sanitized) = rsrar_security::sanitize_archive_path(p) else {
                    return false;
                };
                let Some(safe) =
                    sanitized.strip_prefix_components(archive_opts.strip_components as usize)
                else {
                    return false;
                };
                if safe.is_empty() {
                    return false;
                }
                safe.join_under(&smart_plan.destination).exists()
            });
            archive_opts.overwrite = if !has_conflict {
                OverwritePolicy::Fail
            } else if std::io::IsTerminal::is_terminal(&io::stdin()) {
                prompt_overwrite_policy()?
            } else {
                OverwritePolicy::Fail
            };
        }

        let (report, _plan) = extract_with_reader(
            &*reader,
            hint_path,
            compressed_len,
            &selected,
            &path_refs,
            &archive_opts,
            opened.taint,
            &progress,
            cancel,
        )?;
        total_files = total_files.saturating_add(report.files_extracted);
        total_bytes = total_bytes.saturating_add(report.bytes_written);

        if args.trash_source {
            for vol in &opened.volume_paths {
                let _ = move_to_trash(vol);
            }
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

fn prompt_overwrite_policy() -> Result<OverwritePolicy, CoreError> {
    use std::io::Write;
    eprint!("Existing files conflict policy — [r]ename (default), [a]lways, [s]kip, [f]ail: ");
    let _ = io::stderr().flush();
    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;
    Ok(match answer.trim().to_ascii_lowercase().as_str() {
        "a" | "always" | "y" | "yes" => OverwritePolicy::Always,
        "s" | "skip" | "n" | "no" => OverwritePolicy::Skip,
        "f" | "fail" => OverwritePolicy::Fail,
        _ => OverwritePolicy::Rename,
    })
}
