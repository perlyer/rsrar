//! Command execution engine for all 11 `rsrar` subcommands, pipes, TTY bars, and NDJSON.

use std::path::Path;

use clap::Parser;
use rsrar_core::{CancelToken, CoreError, ExitCode, SecretSource};
use rsrar_crypto::{KeyfileDigest, SecretPassword};
use rsrar_os_integration::{
    consume_secret_env, install_sigint_cancel_hook, resolve_secret_from_source,
};
use rsrar_scheduler::{OpenedArchiveSource, open_archive_source};
use rsrar_vfs::DEFAULT_CACHE_PAGES;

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
        return ExitCode::UsageErr;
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

fn dispatch(cli: &Cli, env_password: Option<SecretPassword>) -> Result<ExitCode, CoreError> {
    let cancel = CancelToken::new();
    install_sigint_cancel_hook(&cancel);
    match &cli.command {
        Commands::Extract(a) => cmd_extract(cli, a, env_password, &cancel),
        Commands::Compress(a) => cmd_compress(cli, a, env_password, &cancel),
        Commands::List(a) => cmd_list(cli, a, env_password, &cancel),
        Commands::Test(a) => cmd_test(cli, a, env_password, &cancel),
        Commands::Info(a) => cmd_info(cli, a, env_password, &cancel),
        Commands::Cat(a) => cmd_cat(a, env_password, &cancel),
        Commands::Convert(a) => cmd_convert(cli, a, env_password.as_ref(), &cancel),
        Commands::Diff(a) => cmd_diff(cli, a, env_password, &cancel),
        Commands::Remote(a) => cmd_remote(cli, a, env_password, &cancel),
        Commands::Completions(a) => cmd_completions(a),
        Commands::Config(a) => cmd_config(cli, a),
        Commands::Update(a) => cmd_update(cli, a),
    }
}

pub(super) fn load_password(
    source: &SecretSource,
    env_pw: Option<SecretPassword>,
) -> Result<Option<SecretPassword>, CoreError> {
    if matches!(source, SecretSource::None) {
        Ok(env_pw)
    } else {
        resolve_secret_from_source(source)
    }
}

pub(super) fn load_keyfile(path: Option<&Path>) -> Result<Option<KeyfileDigest>, CoreError> {
    match path {
        Some(p) => Ok(Some(KeyfileDigest::from_path(p)?)),
        None => Ok(None),
    }
}

pub(super) fn open_source_backend(spec: &str) -> Result<OpenedArchiveSource, CoreError> {
    open_archive_source(spec, DEFAULT_CACHE_PAGES, true)
}
