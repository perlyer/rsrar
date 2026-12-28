//! Single-threaded startup environment hygiene, secret resolution, and SIGINT cancel hook.

use std::io::IsTerminal;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use parking_lot::Mutex;
use rsrar_core::{CancelToken, SecretSource};
use rsrar_crypto::SecretPassword;
use zeroize::Zeroizing;

static SIGINT_FLAG: AtomicBool = AtomicBool::new(false);
static SIGINT_TOKENS: OnceLock<Mutex<Vec<CancelToken>>> = OnceLock::new();
static SIGINT_INSTALLED: AtomicBool = AtomicBool::new(false);

/// Installs a process-wide `SIGINT` handler that cancels `cancel` cleanly.
///
/// The signal handler only sets an async-signal-safe `AtomicBool`; a lightweight background
/// thread polls that flag every 40 ms and trips registered [`CancelToken`]s.
pub fn install_sigint_cancel_hook(cancel: &CancelToken) {
    let tokens = SIGINT_TOKENS.get_or_init(|| Mutex::new(Vec::new()));
    tokens.lock().push(cancel.clone());
    if SIGINT_INSTALLED.swap(true, Ordering::AcqRel) {
        return;
    }
    #[cfg(unix)]
    {
        extern "C" fn handle_sigint(_sig: libc::c_int) {
            SIGINT_FLAG.store(true, Ordering::Release);
        }
        #[allow(unsafe_code)]
        // SAFETY: `handle_sigint` only performs an async-signal-safe atomic store.
        unsafe {
            let _ = libc::signal(
                libc::SIGINT,
                handle_sigint as *const () as libc::sighandler_t,
            );
        }
    }
    #[cfg(windows)]
    {
        const CTRL_C_EVENT: u32 = 0;
        const CTRL_BREAK_EVENT: u32 = 1;
        #[allow(unsafe_code)]
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn SetConsoleCtrlHandler(
                handler: Option<unsafe extern "system" fn(u32) -> i32>,
                add: i32,
            ) -> i32;
        }
        #[allow(unsafe_code)]
        unsafe extern "system" fn handle_ctrl(ctrl_type: u32) -> i32 {
            if ctrl_type == CTRL_C_EVENT || ctrl_type == CTRL_BREAK_EVENT {
                SIGINT_FLAG.store(true, Ordering::Release);
                1
            } else {
                0
            }
        }
        #[allow(unsafe_code)]
        // SAFETY: `handle_ctrl` only sets an atomic flag and returns 1 for Ctrl+C / Ctrl+Break.
        unsafe {
            let _ = SetConsoleCtrlHandler(Some(handle_ctrl), 1);
        }
    }
    std::thread::spawn(|| {
        loop {
            if SIGINT_FLAG.swap(false, Ordering::AcqRel)
                && let Some(tokens) = SIGINT_TOKENS.get()
            {
                for tok in tokens.lock().iter() {
                    tok.cancel();
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    });
}

/// Reads `var_name` into a zeroizing buffer and removes it from the process environment
/// (even when the value is empty).
///
/// Must be called early during single-threaded startup before spawning worker threads.
pub fn consume_secret_env(var_name: &str) -> Option<SecretPassword> {
    let val = Zeroizing::new(std::env::var(var_name).ok()?);
    #[allow(unsafe_code)]
    // SAFETY: Caller invokes this once at process startup before spawning threads.
    unsafe {
        std::env::remove_var(var_name);
    }
    if val.is_empty() {
        return None;
    }
    Some(SecretPassword::from_bytes(val.as_bytes().to_vec()))
}

/// Resolves a password from a [`SecretSource`] (never accepting plaintext CLI arguments).
pub fn resolve_secret_from_source(
    source: &SecretSource,
) -> Result<Option<SecretPassword>, rsrar_core::CoreError> {
    match source {
        SecretSource::None => Ok(None),
        SecretSource::EnvVar(name) => Ok(consume_secret_env(name)),
        SecretSource::File(path) => {
            let content = Zeroizing::new(std::fs::read_to_string(path)?);
            let trimmed = content.trim_end_matches(['\r', '\n']);
            Ok(Some(SecretPassword::from_bytes(
                trimmed.as_bytes().to_vec(),
            )))
        }
        SecretSource::Stdin => {
            let mut line = Zeroizing::new(String::new());
            std::io::stdin().read_line(&mut line)?;
            let trimmed = line.trim_end_matches(['\r', '\n']);
            Ok(Some(SecretPassword::from_bytes(
                trimmed.as_bytes().to_vec(),
            )))
        }
        SecretSource::Fd(fd) => read_secret_from_fd(*fd),
        SecretSource::Interactive => {
            eprint!("Enter archive password: ");
            let mut line = Zeroizing::new(String::new());
            let _echo_guard = EchoDisableGuard::new();
            std::io::stdin().read_line(&mut line)?;
            if std::io::stdin().is_terminal() {
                eprintln!();
            }
            let trimmed = line.trim_end_matches(['\r', '\n']);
            Ok(Some(SecretPassword::from_bytes(
                trimmed.as_bytes().to_vec(),
            )))
        }
    }
}

#[cfg(unix)]
struct EchoDisableGuard {
    fd: i32,
    saved: Option<libc::termios>,
}

#[cfg(unix)]
impl EchoDisableGuard {
    fn new() -> Self {
        use std::os::fd::AsRawFd;
        if !std::io::stdin().is_terminal() {
            return Self {
                fd: -1,
                saved: None,
            };
        }
        let fd = std::io::stdin().as_raw_fd();
        #[allow(unsafe_code)]
        // SAFETY: `termios` is plain C data initialized by `tcgetattr` for valid tty fd.
        unsafe {
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(fd, &raw mut t) != 0 {
                return Self {
                    fd: -1,
                    saved: None,
                };
            }
            let mut no_echo = t;
            no_echo.c_lflag &= !libc::ECHO;
            if libc::tcsetattr(fd, libc::TCSANOW, &raw const no_echo) != 0 {
                return Self {
                    fd: -1,
                    saved: None,
                };
            }
            Self { fd, saved: Some(t) }
        }
    }
}

#[cfg(unix)]
impl Drop for EchoDisableGuard {
    fn drop(&mut self) {
        if let Some(ref saved) = self.saved {
            #[allow(unsafe_code)]
            // SAFETY: Restores the original `termios` saved on this tty fd.
            unsafe {
                let _ = libc::tcsetattr(self.fd, libc::TCSANOW, saved);
            }
        }
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetStdHandle(n: u32) -> *mut std::ffi::c_void;
    fn GetConsoleMode(h: *mut std::ffi::c_void, mode: *mut u32) -> i32;
    fn SetConsoleMode(h: *mut std::ffi::c_void, mode: u32) -> i32;
}

#[cfg(windows)]
struct EchoDisableGuard {
    handle: *mut std::ffi::c_void,
    saved_mode: Option<u32>,
}

#[cfg(windows)]
impl EchoDisableGuard {
    fn new() -> Self {
        const STD_INPUT_HANDLE: u32 = 0xFFFF_FFF6;
        const ENABLE_ECHO_INPUT: u32 = 0x0004;
        if !std::io::stdin().is_terminal() {
            return Self {
                handle: std::ptr::null_mut(),
                saved_mode: None,
            };
        }
        #[allow(unsafe_code)]
        // SAFETY: Standard Win32 console mode queries on stdin handle.
        unsafe {
            let h = GetStdHandle(STD_INPUT_HANDLE);
            let mut mode = 0u32;
            if GetConsoleMode(h, &raw mut mode) == 0 {
                return Self {
                    handle: std::ptr::null_mut(),
                    saved_mode: None,
                };
            }
            let _ = SetConsoleMode(h, mode & !ENABLE_ECHO_INPUT);
            Self {
                handle: h,
                saved_mode: Some(mode),
            }
        }
    }
}

#[cfg(windows)]
impl Drop for EchoDisableGuard {
    fn drop(&mut self) {
        if let Some(mode) = self.saved_mode {
            #[allow(unsafe_code)]
            // SAFETY: Restores the original console mode saved from stdin.
            unsafe {
                let _ = SetConsoleMode(self.handle, mode);
            }
        }
    }
}

#[cfg(not(any(unix, windows)))]
struct EchoDisableGuard;
#[cfg(not(any(unix, windows)))]
impl EchoDisableGuard {
    fn new() -> Self {
        Self
    }
}

#[cfg(unix)]
fn read_secret_from_fd(fd: u32) -> Result<Option<SecretPassword>, rsrar_core::CoreError> {
    use std::io::Read;
    use std::mem::ManuallyDrop;
    use std::os::fd::FromRawFd;
    if fd == 0 {
        let mut line = Zeroizing::new(String::new());
        std::io::stdin().read_to_string(&mut line)?;
        let trimmed = line.trim_end_matches(['\r', '\n']);
        return Ok(Some(SecretPassword::from_bytes(
            trimmed.as_bytes().to_vec(),
        )));
    }
    let raw = i32::try_from(fd)
        .map_err(|_| rsrar_core::CoreError::InvalidArgument(format!("invalid fd: {fd}")))?;
    #[allow(unsafe_code)]
    // SAFETY: User explicitly passed an inherited open readable descriptor via `--password-fd`.
    // Avoid closing stdio descriptors (`1`, `2`) on drop via `ManuallyDrop`.
    let mut file = ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(raw) });
    let mut line = Zeroizing::new(String::new());
    file.read_to_string(&mut line)?;
    if fd > 2 {
        #[allow(unsafe_code)]
        // SAFETY: `file` is exclusively owned non-stdio fd and never dropped again.
        unsafe {
            ManuallyDrop::drop(&mut file);
        }
    }
    let trimmed = line.trim_end_matches(['\r', '\n']);
    Ok(Some(SecretPassword::from_bytes(
        trimmed.as_bytes().to_vec(),
    )))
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
