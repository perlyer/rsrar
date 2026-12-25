//! Single-threaded startup environment hygiene helpers (Edition 2024 safe wrapper).

use rsrar_core::SecretSource;
use rsrar_crypto::SecretPassword;

/// Reads `var_name` into a zeroizing buffer and removes it from the process environment.
///
/// Must be called early during single-threaded startup before spawning worker threads.
pub fn consume_secret_env(var_name: &str) -> Option<SecretPassword> {
    let val = std::env::var(var_name).ok()?;
    if val.is_empty() {
        return None;
    }
    #[allow(unsafe_code)]
    // SAFETY: Caller invokes this once at process startup before spawning threads.
    unsafe {
        std::env::remove_var(var_name);
    }
    Some(SecretPassword::from_string(val))
}

/// Resolves a password from a [`SecretSource`] (never accepting plaintext CLI arguments).
pub fn resolve_secret_from_source(
    source: &SecretSource,
) -> Result<Option<SecretPassword>, rsrar_core::CoreError> {
    match source {
        SecretSource::None => Ok(None),
        SecretSource::EnvVar(name) => Ok(consume_secret_env(name)),
        SecretSource::File(path) => {
            let content = std::fs::read_to_string(path)?;
            let trimmed = content.trim_end_matches(['\r', '\n']).to_owned();
            Ok(Some(SecretPassword::from_string(trimmed)))
        }
        SecretSource::Stdin => {
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            let trimmed = line.trim_end_matches(['\r', '\n']).to_owned();
            Ok(Some(SecretPassword::from_string(trimmed)))
        }
        SecretSource::Fd(fd) => read_secret_from_fd(*fd),
        SecretSource::Interactive => {
            eprint!("Enter archive password: ");
            let mut line = String::new();
            std::io::stdin().read_line(&mut line)?;
            let trimmed = line.trim_end_matches(['\r', '\n']).to_owned();
            Ok(Some(SecretPassword::from_string(trimmed)))
        }
    }
}

#[cfg(unix)]
fn read_secret_from_fd(fd: u32) -> Result<Option<SecretPassword>, rsrar_core::CoreError> {
    use std::io::Read;
    use std::os::fd::FromRawFd;
    let raw = i32::try_from(fd)
        .map_err(|_| rsrar_core::CoreError::InvalidArgument(format!("invalid fd: {fd}")))?;
    #[allow(unsafe_code)]
    // SAFETY: User explicitly passed an inherited open readable descriptor via `--password-fd`.
    let mut file = unsafe { std::fs::File::from_raw_fd(raw) };
    let mut line = String::new();
    file.read_to_string(&mut line)?;
    let trimmed = line.trim_end_matches(['\r', '\n']).to_owned();
    Ok(Some(SecretPassword::from_string(trimmed)))
}

#[cfg(not(unix))]
fn read_secret_from_fd(_fd: u32) -> Result<Option<SecretPassword>, rsrar_core::CoreError> {
    Err(rsrar_core::CoreError::Unsupported(
        "--password-fd is only supported on Unix systems".to_owned(),
    ))
}

/// Returns `true` when packaged by an OS/distro package manager (`RSRAR_PACKAGED_BY_DISTRO=1`).
///
/// Per ADR 0006, standalone self-updates are gated off in distro-managed builds.
#[must_use]
pub fn is_distro_packaged() -> bool {
    std::env::var_os("RSRAR_PACKAGED_BY_DISTRO").is_some_and(|v| v == "1")
}

/// Returns the user's home directory from `HOME` (Unix/macOS) or `USERPROFILE` (Windows).
#[must_use]
pub fn user_home_dir() -> Option<std::path::PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
}

/// Expands leading `~`, `~/...`, or `~\...` against [`user_home_dir`].
#[must_use]
pub fn expand_user_path(raw: &str) -> std::path::PathBuf {
    let trimmed = raw.trim();
    if trimmed == "~"
        && let Some(home) = user_home_dir()
    {
        return home;
    }
    if let Some(rest) = trimmed
        .strip_prefix("~/")
        .or_else(|| trimmed.strip_prefix("~\\"))
        && let Some(home) = user_home_dir()
    {
        return home.join(rest);
    }
    std::path::PathBuf::from(trimmed)
}

/// Returns the platform-canonical configuration directory for `rsrar`.
#[must_use]
pub fn app_config_dir() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "macos")]
    {
        user_home_dir().map(|h| {
            h.join("Library")
                .join("Application Support")
                .join("dev.rsrar.desktop")
        })
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA")
            .map(std::path::PathBuf::from)
            .or_else(user_home_dir)
            .map(|a| a.join("rsrar"))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| user_home_dir().map(|h| h.join(".config")))
            .map(|b| b.join("rsrar"))
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn expand_user_path_resolves_tilde_prefix() {
        let plain = expand_user_path("/tmp/archive.zip");
        assert_eq!(plain, std::path::PathBuf::from("/tmp/archive.zip"));

        if let Some(home) = user_home_dir() {
            assert_eq!(expand_user_path("~"), home);
            assert_eq!(
                expand_user_path("~/Downloads/out.tar.zst"),
                home.join("Downloads/out.tar.zst")
            );
        }
    }
}
