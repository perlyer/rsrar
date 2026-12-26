//! Archive transformation and comparison commands: `convert` and `diff`.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use rsrar_core::{CancelToken, CoreError, ExitCode};
use rsrar_crypto::{Argon2Params, SecretPassword};
use rsrar_formats::{CreateArchiveParams, create_archive, open_archive};
use rsrar_os_integration::move_to_trash;
use rsrar_scheduler::TransactionalFile;
use rsrar_security::{CapStdExtractionSink, ExtractionOptions};

use super::compress::write_inputs;
use super::open_source_backend;
use crate::args::{Cli, ConvertArgs, DiffArgs};
use crate::serializer::parse_format_flag;

pub(super) fn cmd_convert(
    cli: &Cli,
    args: &ConvertArgs,
    env_pw: Option<&SecretPassword>,
    cancel: &CancelToken,
) -> Result<ExitCode, CoreError> {
    let target_fmt = parse_format_flag(&args.to_format).ok_or_else(|| {
        CoreError::InvalidArgument(format!("unknown target format: {}", args.to_format))
    })?;
    let td = tempfile::tempdir()?;
    for inp in &args.inputs {
        let extract_dir = td.path().join("stage");
        std::fs::create_dir_all(&extract_dir)?;
        let (backend, hint, _) = open_source_backend(&inp.to_string_lossy())?;
        let compressed_len = backend.len();
        let reader = open_archive(backend, hint.as_deref(), env_pw.cloned(), None)?;
        let sink = CapStdExtractionSink::new(&extract_dir, ExtractionOptions::default())?;
        sink.set_compressed_hint(compressed_len);
        reader.extract_entries(&[], &sink, &rsrar_core::NullProgressSink, cancel)?;

        let stem = rsrar_scheduler::archive_stem(inp);
        let out_dir = args
            .output_dir
            .as_deref()
            .unwrap_or_else(|| inp.parent().unwrap_or_else(|| Path::new(".")));
        let out_path = out_dir.join(format!("{stem}.{}", target_fmt.default_extension()));
        let (file, tx) = TransactionalFile::create(&out_path)?;
        let mut writer = create_archive(
            file,
            &CreateArchiveParams {
                format: target_fmt,
                method: None,
                level: None,
                password: None,
                keyfile: None,
                encrypt_headers: false,
                argon2: Argon2Params::default(),
            },
        )?;
        let staged_children: Vec<std::path::PathBuf> = std::fs::read_dir(&extract_dir)?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .collect();
        write_inputs(
            &mut *writer,
            &staged_children,
            false,
            true,
            true,
            None,
            None,
            &rsrar_core::NullProgressSink,
            cancel,
        )?;
        writer.finish(cancel)?;
        tx.commit()?;
        let _ = std::fs::remove_dir_all(&extract_dir);
        if args.trash_source {
            let _ = move_to_trash(inp);
        }
        if cli.quiet == 0 {
            println!("Converted {} -> {}", inp.display(), out_path.display());
        }
    }
    Ok(ExitCode::Ok)
}

pub(super) fn cmd_diff(
    cli: &Cli,
    args: &DiffArgs,
    env_pw: Option<SecretPassword>,
    cancel: &CancelToken,
) -> Result<ExitCode, CoreError> {
    let map_a = scan_diff_map(&args.archive_a, env_pw.clone(), args.deep, cancel)?;
    let map_b = scan_diff_map(&args.archive_b, env_pw, args.deep, cancel)?;
    let all_keys: HashSet<&String> = map_a.keys().chain(map_b.keys()).collect();
    let mut keys: Vec<&String> = all_keys.into_iter().collect();
    keys.sort();

    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    for k in keys {
        match (map_a.get(k), map_b.get(k)) {
            (None, Some(_)) => added.push(k.clone()),
            (Some(_), None) => removed.push(k.clone()),
            (Some(a), Some(b)) if a != b => changed.push(k.clone()),
            _ => {}
        }
    }

    if cli.json {
        println!(
            "{}",
            serde_json::json!({
                "added": added,
                "removed": removed,
                "changed": changed,
            })
        );
    } else {
        for p in &added {
            println!("+ {p}");
        }
        for p in &removed {
            println!("- {p}");
        }
        for p in &changed {
            println!("~ {p}");
        }
    }
    Ok(
        if added.is_empty() && removed.is_empty() && changed.is_empty() {
            ExitCode::Ok
        } else {
            ExitCode::PartialWarn
        },
    )
}

fn scan_diff_map(
    path: &Path,
    pw: Option<SecretPassword>,
    deep: bool,
    cancel: &CancelToken,
) -> Result<HashMap<String, (u64, String)>, CoreError> {
    let (backend, hint, _) = open_source_backend(&path.to_string_lossy())?;
    let reader = open_archive(backend, hint.as_deref(), pw, None)?;
    let mut entries = Vec::new();
    reader.scan_entries(
        &mut |e| {
            entries.push(e);
            Ok(())
        },
        cancel,
    )?;
    let mut map = HashMap::new();
    for e in entries {
        if !matches!(e.kind, rsrar_core::EntryKind::File) {
            continue;
        }
        let name = String::from_utf8_lossy(&e.raw_path).into_owned();
        let digest = if deep {
            let mut buf = Vec::new();
            let _ = reader.read_entry_stream(e.index, &mut buf, None, cancel)?;
            blake3::hash(&buf).to_hex().to_string()
        } else {
            e.checksum
                .map_or_else(String::new, |c| format!("{:08x}", c.crc32_or_prefix()))
        };
        map.insert(name, (e.uncompressed_size, digest));
    }
    Ok(map)
}
