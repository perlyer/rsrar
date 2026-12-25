//! Command execution engine for all 11 `rsrar` subcommands, pipes, TTY bars, and NDJSON.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use clap::Parser;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use rsrar_core::{
    CancelToken, CoreError, ExitCode, LocalFileBackend, SecurityViolation, StorageBackend,
};
use rsrar_crypto::{KeyfileDigest, SecretPassword};
use rsrar_formats::try_open_multivolume;
use rsrar_os_integration::{consume_secret_env, expand_user_path, resolve_secret_from_source};
use rsrar_security::read_taint_origin;
use rsrar_vfs::CachedRangeBackend;

mod compress;
mod extract;
mod inspect;
mod progress;
mod system;
mod transform;

use compress::cmd_compress;
use extract::cmd_extract;
use inspect::{cmd_cat, cmd_info, cmd_list, cmd_test};
use system::{cmd_completions, cmd_config, cmd_remote, cmd_update};
use transform::{cmd_convert, cmd_diff};

use crate::args::{Cli, Commands};

/// Parses CLI arguments from the process environment and executes the requested command.
pub fn run_cli() -> ExitCode {
    let env_password = consume_secret_env("RSRAR_PASSWORD");
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) => {
            let _ = e.print();
            return if e.exit_code() == 0 {
                ExitCode::Ok
            } else {
                ExitCode::UsageErr
            };
        }
    };

    if cli.rejected_password.is_some() {
        eprintln!(
            "error: plaintext --password flag is forbidden for security (leaks in process list). \
             Use --password-stdin, --password-fd <FD>, --password-file <PATH>, or RSRAR_PASSWORD."
        );
        return ExitCode::from_violation(&SecurityViolation::InsecureFlag {
            flag: "--password".to_owned(),
        });
    }

    match dispatch(&cli, env_password) {
        Ok(code) => code,
        Err(err) => {
            if cli.json || cli.ndjson {
                let obj = serde_json::json!({
                    "event": "error",
                    "exit_code": err.exit_code().code(),
                    "message": err.to_string(),
                });
                println!("{obj}");
            } else {
                eprintln!("error: {err}");
            }
            err.exit_code()
        }
    }
}

trait ViolationCode {
    fn from_violation(_v: &SecurityViolation) -> ExitCode {
        ExitCode::UsageErr
    }
}
impl ViolationCode for ExitCode {}

fn dispatch(cli: &Cli, env_password: Option<SecretPassword>) -> Result<ExitCode, CoreError> {
    let cancel = CancelToken::new();
    match &cli.command {
        Commands::Extract(a) => cmd_extract(cli, a, env_password, &cancel),
        Commands::Compress(a) => cmd_compress(cli, a, env_password, &cancel),
        Commands::List(a) => cmd_list(cli, a, env_password, &cancel),
        Commands::Test(a) => cmd_test(cli, a, env_password, &cancel),
        Commands::Info(a) => cmd_info(cli, a, env_password, &cancel),
        Commands::Cat(a) => cmd_cat(a, env_password, &cancel),
        Commands::Convert(a) => cmd_convert(cli, a, env_password.as_ref(), &cancel),
        Commands::Diff(a) => cmd_diff(cli, a, env_password, &cancel),
        Commands::Remote(a) => cmd_remote(cli, a, &cancel),
        Commands::Completions(a) => cmd_completions(a),
        Commands::Config(a) => cmd_config(cli, a),
        Commands::Update(a) => cmd_update(cli, a),
    }
}

pub(super) fn load_password(
    stdin_flag: bool,
    fd_flag: Option<u32>,
    file_flag: Option<&Path>,
    env_pw: Option<SecretPassword>,
) -> Result<Option<SecretPassword>, CoreError> {
    if stdin_flag {
        resolve_secret_from_source(&rsrar_core::SecretSource::Stdin)
    } else if let Some(fd) = fd_flag {
        resolve_secret_from_source(&rsrar_core::SecretSource::Fd(fd))
    } else if let Some(path) = file_flag {
        resolve_secret_from_source(&rsrar_core::SecretSource::File(path.to_path_buf()))
    } else {
        Ok(env_pw)
    }
}

pub(super) fn load_keyfile(path: Option<&Path>) -> Result<Option<KeyfileDigest>, CoreError> {
    match path {
        Some(p) => Ok(Some(KeyfileDigest::from_path(p)?)),
        None => Ok(None),
    }
}

type OpenedSource = (
    Arc<dyn StorageBackend>,
    Option<PathBuf>,
    Option<rsrar_core::TaintOrigin>,
);

pub(super) fn open_source_backend(spec: &str) -> Result<OpenedSource, CoreError> {
    if spec == "-" {
        let mut buf = Vec::new();
        io::stdin().read_to_end(&mut buf)?;
        return Ok((
            Arc::new(rsrar_core::MemoryBackend::new(buf.into())),
            None,
            None,
        ));
    }
    if spec.starts_with("http://") || spec.starts_with("https://") || spec.starts_with("s3://") {
        let remote = CachedRangeBackend::open_url_or_s3(spec, 256, None)?;
        let taint = rsrar_core::TaintOrigin::from_remote_url(spec);
        let hint = spec
            .split('?')
            .next()
            .and_then(|s| s.rsplit('/').next())
            .map(PathBuf::from);
        return Ok((Arc::new(remote), hint, Some(taint)));
    }
    let path = expand_user_path(spec);
    if let Some((mv_backend, logical_hint)) = try_open_multivolume(&path)? {
        let taint = read_taint_origin(&path);
        return Ok((Arc::new(mv_backend), Some(logical_hint), taint));
    }
    let backend = LocalFileBackend::open(&path)?;
    let taint = read_taint_origin(&path);
    Ok((Arc::new(backend), Some(path), taint))
}

pub(super) fn build_globset(patterns: &[String]) -> Result<Option<GlobSet>, CoreError> {
    if patterns.is_empty() {
        return Ok(None);
    }
    let mut b = GlobSetBuilder::new();
    for p in patterns {
        let g = GlobBuilder::new(p)
            .build()
            .map_err(|e| CoreError::InvalidArgument(format!("invalid glob '{p}': {e}")))?;
        b.add(g);
    }
    let set = b
        .build()
        .map_err(|e| CoreError::InvalidArgument(format!("glob build error: {e}")))?;
    Ok(Some(set))
}
