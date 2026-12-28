//! Archive transformation and comparison commands: `convert` and `diff`.

use std::path::Path;

use rsrar_core::{CancelToken, CoreError, ExitCode};
use rsrar_crypto::SecretPassword;
use rsrar_formats::open_archive;
use rsrar_scheduler::{convert_archive_file, diff_archive_readers};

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
    for inp in &args.inputs {
        let out_dir = args
            .output_dir
            .as_deref()
            .unwrap_or_else(|| inp.parent().unwrap_or_else(|| Path::new(".")));
        let out_path = convert_archive_file(
            inp,
            out_dir,
            target_fmt,
            None,
            env_pw,
            None,
            false,
            args.trash_source,
            &rsrar_core::NullProgressSink,
            cancel,
        )?;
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
    let opened_a = open_source_backend(&args.archive_a.to_string_lossy())?;
    let reader_a = open_archive(
        opened_a.backend,
        opened_a.open_hint.as_deref(),
        env_pw.clone(),
        None,
    )?;
    let opened_b = open_source_backend(&args.archive_b.to_string_lossy())?;
    let reader_b = open_archive(
        opened_b.backend,
        opened_b.open_hint.as_deref(),
        env_pw,
        None,
    )?;
    let report = diff_archive_readers(&*reader_a, &*reader_b, args.deep, cancel)?;

    if cli.json {
        println!(
            "{}",
            serde_json::json!({
                "added": report.added,
                "removed": report.removed,
                "changed": report.changed,
            })
        );
    } else {
        for p in &report.added {
            println!("+ {p}");
        }
        for p in &report.removed {
            println!("- {p}");
        }
        for p in &report.changed {
            println!("~ {p}");
        }
    }
    Ok(
        if report.added.is_empty() && report.removed.is_empty() && report.changed.is_empty() {
            ExitCode::Ok
        } else {
            ExitCode::PartialWarn
        },
    )
}
