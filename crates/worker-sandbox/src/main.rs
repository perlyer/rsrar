//! Zero-privilege `rsrar-worker` binary.
//!
//! Engages the platform OS sandbox BEFORE reading any untrusted archive data.

#![deny(unsafe_code)]

use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};

use rsrar_core::CoreError;
use rsrar_worker_sandbox::{
    WorkerErrorKind, WorkerRequest, WorkerResponse, engage_sandbox_jail, inspect_rar_readonly,
    read_frame, run_sandbox_self_test, stream_extract_rar_readonly, write_frame,
};

const fn classify_error(err: &CoreError) -> WorkerErrorKind {
    match err {
        CoreError::PasswordRequired | CoreError::AuthFailed(_) => WorkerErrorKind::AuthFailed,
        CoreError::NotFound(_) => WorkerErrorKind::NotFound,
        CoreError::CorruptData(_) => WorkerErrorKind::Corrupt,
        _ => WorkerErrorKind::Worker,
    }
}

enum ArchiveGate<'a> {
    Ready(&'a Path),
    Continue,
    Break,
}

fn write_core_error_frame(writer: &mut impl Write, err: &CoreError) -> bool {
    write_frame(
        writer,
        &WorkerResponse::Error {
            kind: classify_error(err),
            message: err.to_string(),
        },
    )
    .is_ok()
}

fn require_jailed_archive_path<'a>(
    writer: &mut impl Write,
    jail_err: Option<&str>,
    archive_path: Option<&'a Path>,
) -> ArchiveGate<'a> {
    if let Some(err_msg) = jail_err {
        let ok = write_frame(
            writer,
            &WorkerResponse::Error {
                kind: WorkerErrorKind::Worker,
                message: format!("sandbox unavailable: {err_msg}"),
            },
        )
        .is_ok();
        return if ok {
            ArchiveGate::Continue
        } else {
            ArchiveGate::Break
        };
    }
    if let Some(path) = archive_path {
        ArchiveGate::Ready(path)
    } else if write_frame(
        writer,
        &WorkerResponse::Error {
            kind: WorkerErrorKind::Worker,
            message: "no --archive path supplied to worker".to_owned(),
        },
    )
    .is_ok()
    {
        ArchiveGate::Continue
    } else {
        ArchiveGate::Break
    }
}

fn parse_archive_arg() -> Option<PathBuf> {
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        if arg == "--archive" {
            return args.next().map(PathBuf::from);
        }
    }
    None
}

fn main() {
    let archive_path = parse_archive_arg();
    let jail = engage_sandbox_jail(archive_path.as_deref());
    let sandbox_active = jail.as_ref().is_ok_and(|s| s.active);
    let jail_err = jail.as_ref().err().map(ToString::to_string);

    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = stdin.lock();
    let mut writer = BufWriter::new(stdout.lock());

    while let Ok(Some(req)) = read_frame::<_, WorkerRequest>(&mut reader) {
        match req {
            WorkerRequest::Ping => {
                if write_frame(
                    &mut writer,
                    &WorkerResponse::Pong {
                        sandbox_active,
                        platform: std::env::consts::OS.to_owned(),
                    },
                )
                .is_err()
                {
                    break;
                }
            }
            WorkerRequest::TestSandboxViolation {
                forbidden_write_path,
            } => {
                let (write_blocked, write_error, network_blocked, network_error) =
                    run_sandbox_self_test(&forbidden_write_path);
                if write_frame(
                    &mut writer,
                    &WorkerResponse::SandboxTestResult {
                        write_blocked,
                        write_error,
                        network_blocked,
                        network_error,
                    },
                )
                .is_err()
                {
                    break;
                }
            }
            WorkerRequest::InspectRarBytes { password } => {
                let path = match require_jailed_archive_path(
                    &mut writer,
                    jail_err.as_deref(),
                    archive_path.as_deref(),
                ) {
                    ArchiveGate::Ready(p) => p,
                    ArchiveGate::Continue => continue,
                    ArchiveGate::Break => break,
                };
                match inspect_rar_readonly(path, password.as_deref()) {
                    Ok(entries) => {
                        let count = u32::try_from(entries.len()).unwrap_or(u32::MAX);
                        let mut broken = false;
                        for entry in entries {
                            if write_frame(&mut writer, &WorkerResponse::Entry(entry)).is_err() {
                                broken = true;
                                break;
                            }
                        }
                        if broken
                            || write_frame(
                                &mut writer,
                                &WorkerResponse::Completed {
                                    entries: count,
                                    bytes_streamed: 0,
                                },
                            )
                            .is_err()
                        {
                            break;
                        }
                    }
                    Err(e) => {
                        if !write_core_error_frame(&mut writer, &e) {
                            break;
                        }
                    }
                }
            }
            WorkerRequest::ExtractRarBytes { indices, password } => {
                let path = match require_jailed_archive_path(
                    &mut writer,
                    jail_err.as_deref(),
                    archive_path.as_deref(),
                ) {
                    ArchiveGate::Ready(p) => p,
                    ArchiveGate::Continue => continue,
                    ArchiveGate::Break => break,
                };
                match stream_extract_rar_readonly(path, &indices, password.as_deref(), &mut writer)
                {
                    Ok((entries, bytes_streamed)) => {
                        if write_frame(
                            &mut writer,
                            &WorkerResponse::Completed {
                                entries,
                                bytes_streamed,
                            },
                        )
                        .is_err()
                        {
                            break;
                        }
                    }
                    Err(e) => {
                        if !write_core_error_frame(&mut writer, &e) {
                            break;
                        }
                    }
                }
            }
            WorkerRequest::Shutdown => break,
        }
    }
}
