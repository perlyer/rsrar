//! Remote Range inspection, shell completions, and configuration commands.

use std::io::{self};
use std::path::PathBuf;

use clap::CommandFactory;
use clap_complete::Shell;
use rsrar_core::{CancelToken, CoreError, ExitCode};
use rsrar_crypto::SecretPassword;
use rsrar_os_integration::{
    app_config_dir, install_os_context_menus, is_distro_packaged,
    register_default_file_associations, user_home_dir,
};

use super::extract::cmd_extract;
use super::inspect::{cmd_cat, cmd_info, cmd_list};
use crate::args::{
    CatArgs, Cli, CompletionShell, CompletionsArgs, ConfigArgs, ExtractArgs, InfoArgs, ListArgs,
    RemoteArgs, UpdateArgs,
};
use crate::updater::{DEFAULT_GITHUB_URL, check_for_updates};

pub(super) fn cmd_remote(
    cli: &Cli,
    args: &RemoteArgs,
    env_pw: Option<SecretPassword>,
    cancel: &CancelToken,
) -> Result<ExitCode, CoreError> {
    match args.action.as_str() {
        "l" | "ls" | "list" => {
            let la = ListArgs {
                tree: false,
                flat: false,
                encoding: None,
                password_stdin: false,
                password_file: None,
                keyfile: None,
                archive: args.url.clone(),
            };
            cmd_list(cli, &la, env_pw, cancel)
        }
        "i" | "info" => {
            let ia = InfoArgs {
                password_stdin: false,
                password_file: None,
                keyfile: None,
                archive: args.url.clone(),
            };
            cmd_info(cli, &ia, env_pw, cancel)
        }
        "x" | "extract" => {
            let ea = ExtractArgs {
                output_dir: args.output_dir.clone(),
                smart_extract: false,
                no_smart_extract: false,
                here: false,
                strip_components: 0,
                overwrite: None,
                yes: true,
                no_clobber: false,
                include: Vec::new(),
                exclude: Vec::new(),
                threads: 0,
                limit_mem: None,
                limit_io: None,
                encoding: None,
                password_stdin: false,
                password_fd: None,
                password_file: None,
                keyfile: None,
                sandbox: crate::args::CliSandbox::Auto,
                no_preserve_motw: false,
                trash_source: false,
                include_os_junk: false,
                allow_unsafe_links: false,
                io_priority: crate::args::CliIoPriority::Normal,
                archives: vec![PathBuf::from(&args.url)],
                inner_paths: args.inner_paths.clone(),
            };
            cmd_extract(cli, &ea, env_pw, cancel)
        }
        "cat" => {
            let ca = CatArgs {
                raw: false,
                password_stdin: false,
                password_file: None,
                keyfile: None,
                archive: args.url.clone(),
                paths: args.inner_paths.clone(),
            };
            cmd_cat(&ca, env_pw, cancel)
        }
        other => Err(CoreError::InvalidArgument(format!(
            "unknown remote action: {other}"
        ))),
    }
}

pub(super) fn cmd_completions(args: &CompletionsArgs) -> Result<ExitCode, CoreError> {
    let mut cmd = Cli::command();
    let bin_name = args.alias.as_deref().unwrap_or("rsrar");
    let mut out = io::stdout().lock();
    match args.shell {
        CompletionShell::Bash => clap_complete::generate(Shell::Bash, &mut cmd, bin_name, &mut out),
        CompletionShell::Zsh => clap_complete::generate(Shell::Zsh, &mut cmd, bin_name, &mut out),
        CompletionShell::Fish => clap_complete::generate(Shell::Fish, &mut cmd, bin_name, &mut out),
        CompletionShell::Powershell => {
            clap_complete::generate(Shell::PowerShell, &mut cmd, bin_name, &mut out);
        }
        CompletionShell::Nushell => {
            clap_complete::generate(clap_complete_nushell::Nushell, &mut cmd, bin_name, &mut out);
        }
    }
    if let Some(man_dir) = &args.man {
        std::fs::create_dir_all(man_dir)?;
        let man = clap_mangen::Man::new(cmd);
        let mut man_file = std::fs::File::create(man_dir.join("rsrar.1"))?;
        man.render(&mut man_file)?;
    }
    Ok(ExitCode::Ok)
}

pub(super) fn cmd_config(cli: &Cli, args: &ConfigArgs) -> Result<ExitCode, CoreError> {
    match args.action.as_str() {
        "show" => {
            if cli.json {
                let obj = serde_json::json!({
                    "version": env!("CARGO_PKG_VERSION"),
                    "license": "MIT OR Apache-2.0",
                    "repository": DEFAULT_GITHUB_URL,
                    "pure_rust_core": true,
                    "default_format": "tar.zst",
                    "distro_packaged": is_distro_packaged(),
                    "config_dir": app_config_dir(),
                });
                println!("{obj}");
            } else {
                println!("rsrar v{}", env!("CARGO_PKG_VERSION"));
                println!("license: MIT OR Apache-2.0");
                println!("repository: {DEFAULT_GITHUB_URL}");
                println!("pure_rust_core: true");
                println!("default_format: tar.zst");
                println!("distro_packaged: {}", is_distro_packaged());
            }
            Ok(ExitCode::Ok)
        }
        "path" => {
            let dir = app_config_dir().unwrap_or_else(|| PathBuf::from(".config/rsrar"));
            println!("{}", dir.join("settings.json").display());
            Ok(ExitCode::Ok)
        }
        "check" => {
            let rar = rsrar_formats::SandboxedRarReader::discover_external_engines();
            println!("external unrar: {:?}", rar.unrar_bin);
            println!("external rar:   {:?}", rar.rar_bin);
            Ok(ExitCode::Ok)
        }
        "check-update" => cmd_update(
            cli,
            &UpdateArgs {
                channel: "stable".to_owned(),
                endpoint: None,
            },
        ),
        "install-desktop-actions" => {
            let home = user_home_dir()
                .ok_or_else(|| CoreError::Io(io::Error::other("HOME / USERPROFILE unset")))?;
            let gui_bin = resolve_sibling_gui_binary();
            let files = install_os_context_menus(&home, &gui_bin)?;
            for f in files {
                println!("installed {}", f.display());
            }
            Ok(ExitCode::Ok)
        }
        "register-associations" => {
            let home = user_home_dir();
            let gui_bin = resolve_sibling_gui_binary();
            let count =
                register_default_file_associations("dev.rsrar.desktop", &gui_bin, home.as_deref())?;
            println!("registered default handler for {count} archive types");
            Ok(ExitCode::Ok)
        }
        other => Err(CoreError::InvalidArgument(format!(
            "unknown config action: {other}"
        ))),
    }
}

fn resolve_sibling_gui_binary() -> String {
    let exe_name = if cfg!(windows) {
        "rsrar-gui.exe"
    } else {
        "rsrar-gui"
    };
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let sibling = dir.join(exe_name);
        if sibling.is_file() {
            return sibling.to_string_lossy().into_owned();
        }
    }
    exe_name.to_owned()
}

pub(super) fn cmd_update(cli: &Cli, args: &UpdateArgs) -> Result<ExitCode, CoreError> {
    let report = check_for_updates(
        env!("CARGO_PKG_VERSION"),
        &args.channel,
        args.endpoint.as_deref(),
    )?;
    if cli.json {
        let json = serde_json::to_string_pretty(&report)
            .map_err(|e| CoreError::Internal(format!("json serialize failed: {e}")))?;
        println!("{json}");
    } else {
        println!("rsrar v{} ({})", report.current_version, report.channel);
        println!("status: {}", report.status);
        println!("latest: v{}", report.latest_version);
        println!("{}", report.message);
        if let Some(url) = &report.download_url {
            println!("download: {url}");
        }
    }
    Ok(ExitCode::Ok)
}
