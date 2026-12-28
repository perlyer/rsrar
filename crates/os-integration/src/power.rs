//! OS thread I/O priority throttling (`setiopolicy_np` / `ioprio_set` / `SetThreadPriority`)
//! and cancellable post-queue power countdown (`Sleep` / `Hibernate` / `Shutdown`).

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use rsrar_core::{CoreError, IoPriority};
use serde::{Deserialize, Serialize};

/// Action executed after a queue completes and the countdown expires without cancellation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PostQueuePowerAction {
    #[default]
    None,
    Sleep,
    Hibernate,
    Shutdown,
}

impl PostQueuePowerAction {
    /// Parses a UI/CLI action label.
    pub fn from_label(label: &str) -> Self {
        match label.trim().to_ascii_lowercase().as_str() {
            "sleep" | "suspend" => Self::Sleep,
            "hibernate" => Self::Hibernate,
            "shutdown" | "poweroff" => Self::Shutdown,
            _ => Self::None,
        }
    }
}

/// Applies the requested I/O scheduling priority to the calling OS thread.
pub fn apply_current_thread_io_priority(priority: IoPriority) -> Result<(), CoreError> {
    #[cfg(target_os = "macos")]
    {
        #[allow(unsafe_code)]
        unsafe extern "C" {
            fn setiopolicy_np(
                iotype: std::os::raw::c_int,
                scope: std::os::raw::c_int,
                policy: std::os::raw::c_int,
            ) -> std::os::raw::c_int;
        }
        // Constants from macOS `<sys/resource.h>`.
        const IOPOL_TYPE_DISK: std::os::raw::c_int = 0;
        const IOPOL_SCOPE_THREAD: std::os::raw::c_int = 1;
        const IOPOL_DEFAULT: std::os::raw::c_int = 0;
        const IOPOL_IMPORTANT: std::os::raw::c_int = 1;
        const IOPOL_THROTTLE: std::os::raw::c_int = 3;
        const IOPOL_UTILITY: std::os::raw::c_int = 4;

        let policy = match priority {
            IoPriority::Idle => IOPOL_THROTTLE,
            IoPriority::Low => IOPOL_UTILITY,
            IoPriority::Normal => IOPOL_DEFAULT,
            IoPriority::High => IOPOL_IMPORTANT,
        };
        #[allow(unsafe_code)]
        // SAFETY: `setiopolicy_np` takes plain integer enum values with no pointers.
        let rc = unsafe { setiopolicy_np(IOPOL_TYPE_DISK, IOPOL_SCOPE_THREAD, policy) };
        if rc != 0 {
            return Err(CoreError::Io(std::io::Error::last_os_error()));
        }
        Ok(())
    }
    #[cfg(target_os = "linux")]
    {
        const IOPRIO_WHO_PROCESS: libc::c_long = 1;
        const IOPRIO_CLASS_BE: libc::c_long = 2;
        const IOPRIO_CLASS_IDLE: libc::c_long = 3;
        let ioprio: libc::c_long = match priority {
            IoPriority::Idle => IOPRIO_CLASS_IDLE << 13,
            IoPriority::Low => (IOPRIO_CLASS_BE << 13) | 7,
            IoPriority::Normal => (IOPRIO_CLASS_BE << 13) | 4,
            IoPriority::High => IOPRIO_CLASS_BE << 13,
        };
        #[allow(unsafe_code)]
        // SAFETY: `SYS_ioprio_set` with `who = IOPRIO_WHO_PROCESS, id = 0` applies to current thread.
        let rc = unsafe { libc::syscall(libc::SYS_ioprio_set, IOPRIO_WHO_PROCESS, 0i64, ioprio) };
        if rc != 0 {
            return Err(CoreError::Io(std::io::Error::last_os_error()));
        }
        Ok(())
    }
    #[cfg(target_os = "windows")]
    {
        #[allow(unsafe_code)]
        // SAFETY: Standard Win32 kernel32 thread priority FFI declarations.
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentThread() -> *mut std::ffi::c_void;
            fn SetThreadPriority(thread: *mut std::ffi::c_void, priority: i32) -> i32;
        }
        const THREAD_PRIORITY_IDLE: i32 = -15;
        const THREAD_PRIORITY_BELOW_NORMAL: i32 = -1;
        const THREAD_PRIORITY_NORMAL: i32 = 0;
        const THREAD_PRIORITY_ABOVE_NORMAL: i32 = 1;
        let prio = match priority {
            IoPriority::Idle => THREAD_PRIORITY_IDLE,
            IoPriority::Low => THREAD_PRIORITY_BELOW_NORMAL,
            IoPriority::Normal => THREAD_PRIORITY_NORMAL,
            IoPriority::High => THREAD_PRIORITY_ABOVE_NORMAL,
        };
        #[allow(unsafe_code)]
        // SAFETY: `GetCurrentThread()` returns a valid pseudo-handle for this thread.
        let ok = unsafe { SetThreadPriority(GetCurrentThread(), prio) };
        if ok == 0 {
            return Err(CoreError::Io(std::io::Error::last_os_error()));
        }
        Ok(())
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = priority;
        Ok(())
    }
}

/// Returns the calling thread's current macOS disk I/O policy (`IOPOL_*`).
#[cfg(target_os = "macos")]
pub fn current_thread_io_policy_macos() -> i32 {
    const IOPOL_TYPE_DISK: std::os::raw::c_int = 0;
    const IOPOL_SCOPE_THREAD: std::os::raw::c_int = 1;
    #[allow(unsafe_code)]
    unsafe extern "C" {
        fn getiopolicy_np(
            iotype: std::os::raw::c_int,
            scope: std::os::raw::c_int,
        ) -> std::os::raw::c_int;
    }
    #[allow(unsafe_code)]
    // SAFETY: `getiopolicy_np` reads the calling thread's disk I/O policy with no pointers.
    unsafe {
        getiopolicy_np(IOPOL_TYPE_DISK, IOPOL_SCOPE_THREAD)
    }
}

/// Cancellable handle controlling a post-queue sleep/hibernate/shutdown countdown.
#[derive(Debug)]
pub struct PowerCountdownHandle {
    action: PostQueuePowerAction,
    deadline: Instant,
    cancelled: Arc<AtomicBool>,
    executed: Arc<AtomicBool>,
}

impl PowerCountdownHandle {
    /// Starts a new countdown (default 30 seconds in UI). When `dry_run` is `true`, marks
    /// `was_executed()` at expiration without touching OS power state.
    pub fn start(action: PostQueuePowerAction, duration: Duration, dry_run: bool) -> Self {
        let cancelled = Arc::new(AtomicBool::new(false));
        let executed = Arc::new(AtomicBool::new(false));
        let deadline = Instant::now() + duration;

        if action != PostQueuePowerAction::None {
            let c_flag = Arc::clone(&cancelled);
            let e_flag = Arc::clone(&executed);
            std::thread::spawn(move || {
                loop {
                    if c_flag.load(Ordering::Acquire) {
                        return;
                    }
                    let now = Instant::now();
                    if now >= deadline {
                        if !c_flag.load(Ordering::Acquire)
                            && (dry_run || execute_power_action(action).is_ok())
                        {
                            e_flag.store(true, Ordering::Release);
                        }
                        return;
                    }
                    let sleep_for = deadline.duration_since(now).min(Duration::from_millis(50));
                    std::thread::sleep(sleep_for);
                }
            });
        }

        Self {
            action,
            deadline,
            cancelled,
            executed,
        }
    }

    pub const fn action(&self) -> PostQueuePowerAction {
        self.action
    }

    pub fn remaining_ms(&self) -> u64 {
        let now = Instant::now();
        if now >= self.deadline || self.cancelled.load(Ordering::Acquire) {
            return 0;
        }
        u64::try_from(self.deadline.duration_since(now).as_millis()).unwrap_or(u64::MAX)
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Acquire)
    }

    pub fn was_executed(&self) -> bool {
        self.executed.load(Ordering::Acquire)
    }
}

impl Drop for PowerCountdownHandle {
    fn drop(&mut self) {
        self.cancel();
    }
}

fn execute_power_action(action: PostQueuePowerAction) -> Result<(), CoreError> {
    match action {
        PostQueuePowerAction::None => Ok(()),
        #[cfg(target_os = "macos")]
        PostQueuePowerAction::Sleep | PostQueuePowerAction::Hibernate => {
            let st = std::process::Command::new("/usr/bin/pmset")
                .arg("sleepnow")
                .status()?;
            if !st.success() {
                return Err(CoreError::Io(std::io::Error::other(format!(
                    "pmset sleepnow exited with {st}"
                ))));
            }
            Ok(())
        }
        #[cfg(target_os = "macos")]
        PostQueuePowerAction::Shutdown => {
            let st = std::process::Command::new("/usr/bin/osascript")
                .args(["-e", "tell app \"System Events\" to shut down"])
                .status()?;
            if !st.success() {
                return Err(CoreError::Io(std::io::Error::other(format!(
                    "osascript shutdown exited with {st}"
                ))));
            }
            Ok(())
        }
        #[cfg(target_os = "linux")]
        PostQueuePowerAction::Sleep
        | PostQueuePowerAction::Hibernate
        | PostQueuePowerAction::Shutdown => {
            let method = match action {
                PostQueuePowerAction::Sleep => "Suspend",
                PostQueuePowerAction::Hibernate => "Hibernate",
                PostQueuePowerAction::Shutdown => "PowerOff",
                PostQueuePowerAction::None => return Ok(()),
            };
            let conn = zbus::blocking::Connection::system()
                .map_err(|e| CoreError::Io(std::io::Error::other(format!("dbus system: {e}"))))?;
            conn.call_method(
                Some("org.freedesktop.login1"),
                "/org/freedesktop/login1",
                Some("org.freedesktop.login1.Manager"),
                method,
                &(false,),
            )
            .map_err(|e| CoreError::Io(std::io::Error::other(format!("logind {method}: {e}"))))?;
            Ok(())
        }
        #[cfg(target_os = "windows")]
        PostQueuePowerAction::Sleep | PostQueuePowerAction::Hibernate => {
            #[allow(unsafe_code)]
            // SAFETY: Standard Win32 powrprof SetSuspendState FFI declaration.
            #[link(name = "powrprof")]
            unsafe extern "system" {
                fn SetSuspendState(hibernate: i32, force: i32, disable_wake: i32) -> i32;
            }
            let hibernate = i32::from(matches!(action, PostQueuePowerAction::Hibernate));
            #[allow(unsafe_code)]
            // SAFETY: Direct Win32 power state call taking scalar flags.
            let ok = unsafe { SetSuspendState(hibernate, 0, 0) };
            if ok == 0 {
                return Err(CoreError::Io(std::io::Error::last_os_error()));
            }
            Ok(())
        }
        #[cfg(target_os = "windows")]
        PostQueuePowerAction::Shutdown => {
            #[repr(C)]
            struct Luid {
                low_part: u32,
                high_part: i32,
            }
            #[repr(C)]
            struct LuidAndAttributes {
                luid: Luid,
                attributes: u32,
            }
            #[repr(C)]
            struct TokenPrivileges {
                privilege_count: u32,
                privileges: [LuidAndAttributes; 1],
            }
            const TOKEN_ADJUST_PRIVILEGES: u32 = 0x0020;
            const TOKEN_QUERY: u32 = 0x0008;
            const SE_PRIVILEGE_ENABLED: u32 = 0x0000_0002;
            #[allow(unsafe_code)]
            #[link(name = "kernel32")]
            unsafe extern "system" {
                fn GetCurrentProcess() -> *mut std::ffi::c_void;
                fn CloseHandle(h: *mut std::ffi::c_void) -> i32;
            }
            #[allow(unsafe_code)]
            // SAFETY: Standard Win32 advapi32 shutdown privilege + InitiateSystemShutdownExW FFI.
            #[link(name = "advapi32")]
            unsafe extern "system" {
                fn OpenProcessToken(
                    process: *mut std::ffi::c_void,
                    access: u32,
                    token: *mut *mut std::ffi::c_void,
                ) -> i32;
                fn LookupPrivilegeValueW(
                    system_name: *const u16,
                    name: *const u16,
                    luid: *mut Luid,
                ) -> i32;
                fn AdjustTokenPrivileges(
                    token: *mut std::ffi::c_void,
                    disable_all: i32,
                    new_state: *const TokenPrivileges,
                    buf_len: u32,
                    prev_state: *mut TokenPrivileges,
                    ret_len: *mut u32,
                ) -> i32;
                fn InitiateSystemShutdownExW(
                    machine: *const u16,
                    msg: *const u16,
                    timeout: u32,
                    force: i32,
                    reboot: i32,
                    reason: u32,
                ) -> i32;
            }
            let priv_name: Vec<u16> = "SeShutdownPrivilege"
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            #[allow(unsafe_code)]
            // SAFETY: Enable `SeShutdownPrivilege` on current process token before shutdown call.
            unsafe {
                let mut token: *mut std::ffi::c_void = std::ptr::null_mut();
                if OpenProcessToken(
                    GetCurrentProcess(),
                    TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
                    &raw mut token,
                ) != 0
                {
                    let mut luid = Luid {
                        low_part: 0,
                        high_part: 0,
                    };
                    if LookupPrivilegeValueW(std::ptr::null(), priv_name.as_ptr(), &raw mut luid)
                        != 0
                    {
                        let tp = TokenPrivileges {
                            privilege_count: 1,
                            privileges: [LuidAndAttributes {
                                luid,
                                attributes: SE_PRIVILEGE_ENABLED,
                            }],
                        };
                        let _ = AdjustTokenPrivileges(
                            token,
                            0,
                            &raw const tp,
                            0,
                            std::ptr::null_mut(),
                            std::ptr::null_mut(),
                        );
                    }
                    let _ = CloseHandle(token);
                }
                let ok = InitiateSystemShutdownExW(std::ptr::null(), std::ptr::null(), 0, 0, 0, 0);
                if ok == 0 {
                    return Err(CoreError::Io(std::io::Error::last_os_error()));
                }
            }
            Ok(())
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
        _ => Err(CoreError::Unsupported(
            "power management unavailable on this target".to_owned(),
        )),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_sets_and_restores_thread_io_policy() {
        apply_current_thread_io_priority(IoPriority::Low).unwrap();
        assert_eq!(current_thread_io_policy_macos(), 4); // IOPOL_UTILITY
        apply_current_thread_io_priority(IoPriority::Normal).unwrap();
        assert_eq!(current_thread_io_policy_macos(), 0); // IOPOL_DEFAULT
    }

    #[test]
    fn power_countdown_cancels_before_deadline() {
        let handle = PowerCountdownHandle::start(
            PostQueuePowerAction::Sleep,
            Duration::from_millis(250),
            true,
        );
        assert!(handle.remaining_ms() > 0);
        handle.cancel();
        assert!(handle.is_cancelled());
        std::thread::sleep(Duration::from_millis(320));
        assert!(!handle.was_executed());
    }

    #[test]
    fn power_countdown_dry_run_executes_when_not_cancelled() {
        let handle = PowerCountdownHandle::start(
            PostQueuePowerAction::Shutdown,
            Duration::from_millis(80),
            true,
        );
        std::thread::sleep(Duration::from_millis(200));
        assert!(handle.was_executed());
        assert_eq!(handle.remaining_ms(), 0);
    }

    #[test]
    fn power_countdown_drop_cancels_before_deadline() {
        let handle = PowerCountdownHandle::start(
            PostQueuePowerAction::Sleep,
            Duration::from_millis(120),
            true,
        );
        let cancelled_flag = Arc::clone(&handle.cancelled);
        let executed_flag = Arc::clone(&handle.executed);
        drop(handle);
        assert!(cancelled_flag.load(Ordering::Acquire));
        std::thread::sleep(Duration::from_millis(180));
        assert!(!executed_flag.load(Ordering::Acquire));
    }
}
