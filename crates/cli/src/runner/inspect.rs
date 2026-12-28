//! Read-only inspection commands: `list`, `test`, `info`, and `cat`.

use std::io::{self, Write};

use rsrar_core::{CancelToken, CoreError, ExitCode};
use rsrar_crypto::SecretPassword;
use rsrar_formats::open_archive;
use rsrar_vfs::{ArchiveIndex, EncodingId, decode_name, detect_encoding};

use super::{load_keyfile, load_password, open_source_backend};
use crate::args::{CatArgs, Cli, InfoArgs, ListArgs, TestArgs};

pub(super) fn cmd_list(
    cli: &Cli,
    args: &ListArgs,
    env_pw: Option<SecretPassword>,
    cancel: &CancelToken,
) -> Result<ExitCode, CoreError> {
    let pw = load_password(&args.secrets.to_secret_source(), env_pw)?;
    let kf = load_keyfile(args.secrets.keyfile.as_deref())?;
    let opened = open_source_backend(&args.archive)?;
    let reader = open_archive(opened.backend, opened.open_hint.as_deref(), pw, kf)?;

    let mut index = ArchiveIndex::new();
    let mut entries = Vec::new();
    reader.scan_entries(
        &mut |e| {
            index.insert_entry(&e);
            entries.push(e);
            Ok(())
        },
        cancel,
    )?;
    let enc = args
        .encoding
        .as_deref()
        .and_then(EncodingId::from_label)
        .unwrap_or_else(|| {
            let samples = index.sample_non_ascii_names(256);
            detect_encoding(&samples)
        });
    index.active_encoding = enc;

    if cli.json {
        let items: Vec<serde_json::Value> = entries
            .iter()
            .map(|e| {
                serde_json::json!({
                    "index": e.index,
                    "path": decode_name(&e.raw_path, enc),
                    "size": e.uncompressed_size,
                    "compressed": e.compressed_size,
                    "method": e.method.label(),
                    "encrypted": e.is_encrypted,
                })
            })
            .collect();
        println!(
            "{}",
            serde_json::to_string_pretty(&items).unwrap_or_default()
        );
        return Ok(ExitCode::Ok);
    }

    let flat = args.flat || (!args.tree && !std::io::IsTerminal::is_terminal(&io::stdout()));
    if flat {
        for e in &entries {
            println!("{}", decode_name(&e.raw_path, enc));
        }
    } else if args.tree {
        print_tree(&index, 0);
    } else {
        println!("{:>12} {:>12} {:>8}  Name", "Size", "Packed", "Method");
        println!("{}", "-".repeat(60));
        for e in &entries {
            println!(
                "{:>12} {:>12} {:>8}  {}",
                e.uncompressed_size,
                e.compressed_size,
                e.method.label(),
                decode_name(&e.raw_path, enc)
            );
        }
    }
    Ok(ExitCode::Ok)
}

fn print_tree(index: &ArchiveIndex, root_id: u32) {
    // Explicit stack avoids call-stack overflow on deeply nested archives.
    let mut stack: Vec<(u32, String, bool)> = Vec::new();
    let root_children = index.direct_children(root_id);
    for (i, cid) in root_children.iter().enumerate().rev() {
        let last = i + 1 == root_children.len();
        stack.push((*cid, String::new(), last));
    }
    while let Some((cid, prefix, last)) = stack.pop() {
        let branch = if last { "└── " } else { "├── " };
        println!("{prefix}{branch}{}", index.decoded_name(cid));
        let children = index.direct_children(cid);
        if !children.is_empty() {
            let next_prefix = if last {
                format!("{prefix}    ")
            } else {
                format!("{prefix}│   ")
            };
            for (i, child_id) in children.iter().enumerate().rev() {
                let child_last = i + 1 == children.len();
                stack.push((*child_id, next_prefix.clone(), child_last));
            }
        }
    }
}

pub(super) fn cmd_test(
    cli: &Cli,
    args: &TestArgs,
    env_pw: Option<SecretPassword>,
    cancel: &CancelToken,
) -> Result<ExitCode, CoreError> {
    let pw = load_password(&args.secrets.to_secret_source(), env_pw)?;
    let kf = load_keyfile(args.secrets.keyfile.as_deref())?;
    let mut json_results = Vec::new();
    for path in &args.archives {
        let opened = open_source_backend(&path.to_string_lossy())?;
        let reader = open_archive(
            opened.backend,
            opened.open_hint.as_deref(),
            pw.clone(),
            kf.clone(),
        )?;
        let verified = rsrar_scheduler::verify_archive_reader(
            &*reader,
            &rsrar_core::NullProgressSink,
            cancel,
        )?;
        if cli.json {
            json_results.push(
                serde_json::json!({ "archive": path, "status": "ok", "files_verified": verified }),
            );
        } else if cli.quiet == 0 {
            println!("OK: {} ({verified} files verified)", path.display());
        }
    }
    if cli.json {
        if json_results.len() == 1 {
            if let Some(single) = json_results.first() {
                println!("{single}");
            }
        } else {
            println!(
                "{}",
                serde_json::to_string_pretty(&json_results).unwrap_or_default()
            );
        }
    }
    Ok(ExitCode::Ok)
}

pub(super) fn cmd_info(
    cli: &Cli,
    args: &InfoArgs,
    env_pw: Option<SecretPassword>,
    cancel: &CancelToken,
) -> Result<ExitCode, CoreError> {
    let pw = load_password(&args.secrets.to_secret_source(), env_pw)?;
    let kf = load_keyfile(args.secrets.keyfile.as_deref())?;
    let opened = open_source_backend(&args.archive)?;
    let is_remote = opened.backend.is_remote();
    let total_len = opened.backend.len();
    let taint = opened.taint;
    let reader = open_archive(opened.backend, opened.open_hint.as_deref(), pw, kf)?;
    let info = reader.format_info();
    let summary = reader.scan_entries(&mut |_| Ok(()), cancel)?;

    if cli.json {
        println!(
            "{}",
            serde_json::json!({
                "archive": args.archive,
                "format": info.format.display_name(),
                "is_solid": info.is_solid,
                "encrypted_headers": info.is_encrypted_headers,
                "encrypted_entries": info.has_encrypted_entries,
                "entries": summary.total_entries,
                "files": summary.file_count,
                "dirs": summary.dir_count,
                "uncompressed_bytes": summary.total_uncompressed,
                "compressed_bytes": total_len,
                "remote": is_remote,
                "has_taint": taint.is_some(),
                "comment": info.comment,
            })
        );
    } else {
        println!("Archive:      {}", args.archive);
        println!("Format:       {}", info.format.display_name());
        println!(
            "Entries:      {} ({} files, {} dirs)",
            summary.total_entries, summary.file_count, summary.dir_count
        );
        println!("Solid:        {}", info.is_solid);
        println!(
            "Encrypted:    {} (headers: {})",
            info.has_encrypted_entries, info.is_encrypted_headers
        );
        println!("Packed Size:  {total_len} bytes");
        println!("Unpacked:     {} bytes", summary.total_uncompressed);
        if let Some(t) = taint {
            println!("Quarantine:   ZoneId={}", t.zone_id);
        }
        if let Some(c) = info.comment {
            println!("Comment:\n{c}");
        }
    }
    Ok(ExitCode::Ok)
}

pub(super) fn cmd_cat(
    args: &CatArgs,
    env_pw: Option<SecretPassword>,
    cancel: &CancelToken,
) -> Result<ExitCode, CoreError> {
    let pw = load_password(&args.secrets.to_secret_source(), env_pw)?;
    let kf = load_keyfile(args.secrets.keyfile.as_deref())?;
    let opened = open_source_backend(&args.archive)?;
    let reader = open_archive(opened.backend, opened.open_hint.as_deref(), pw, kf)?;
    let mut entries = Vec::new();
    reader.scan_entries(
        &mut |e| {
            entries.push(e);
            Ok(())
        },
        cancel,
    )?;

    let tty = std::io::IsTerminal::is_terminal(&io::stdout());
    for target in &args.paths {
        let Some(entry) = entries.iter().find(|e| {
            let p = String::from_utf8_lossy(&e.raw_path);
            p == target.as_str() || p.trim_start_matches("./") == target.trim_start_matches("./")
        }) else {
            return Err(CoreError::NotFound(target.clone()));
        };
        if tty && !args.raw {
            let mut probe = Vec::new();
            let _ = reader.read_entry_stream(entry.index, &mut probe, Some(512), cancel)?;
            if probe.contains(&0) {
                return Err(CoreError::InvalidArgument(
                    "refusing to write binary data to interactive TTY; pass --raw to override"
                        .to_owned(),
                ));
            }
        }
        let mut out = io::stdout().lock();
        reader.read_entry_stream(entry.index, &mut out, None, cancel)?;
        out.flush()?;
    }
    Ok(ExitCode::Ok)
}
