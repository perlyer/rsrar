//! Zero-privilege OS self-jailing for `rsrar-worker` (macOS Seatbelt, Linux Landlock+seccomp).

use rsrar_core::CoreError;

/// Result of attempting to apply the OS sandbox jail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JailStatus {
    pub active: bool,
    pub mechanism: &'static str,
    pub detail: String,
}

/// Engages the strongest available zero-privilege sandbox for the current OS.
///
/// Must be called **before** parsing any untrusted archive bytes.
///
/// # Errors
/// Returns [`CoreError::Worker`] if sandboxing fails fatally when required.
pub fn engage_sandbox_jail(
    read_only_archive: Option<&std::path::Path>,
) -> Result<JailStatus, CoreError> {
    #[cfg(target_os = "macos")]
    {
        engage_macos_seatbelt(read_only_archive)
    }
    #[cfg(target_os = "linux")]
    {
        engage_linux_landlock_seccomp(read_only_archive)
    }
    #[cfg(target_os = "windows")]
    {
        let _ = read_only_archive;
        engage_windows_job_sandbox()
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    {
        let _ = read_only_archive;
        Ok(JailStatus {
            active: false,
            mechanism: "none",
            detail: "No OS sandbox backend on this target".to_owned(),
        })
    }
}

#[cfg(target_os = "macos")]
fn engage_macos_seatbelt(
    read_only_archive: Option<&std::path::Path>,
) -> Result<JailStatus, CoreError> {
    use std::ffi::{CStr, CString};
    use std::fmt::Write as _;
    use std::os::raw::{c_char, c_int};

    #[allow(unsafe_code)]
    unsafe extern "C" {
        fn sandbox_init(profile: *const c_char, flags: u64, errorbuf: *mut *mut c_char) -> c_int;
        fn sandbox_free_error(errorbuf: *mut c_char);
    }

    // Strict Seatbelt profile: deny all network and all file writes; permit reading only
    // system libraries and (if supplied) the single read-only archive file.
    let mut profile = String::from(
        "(version 1)\n\
        (deny default)\n\
        (allow process-info* (target self))\n\
        (allow sysctl-read)\n\
        (allow signal (target self))\n\
        (allow file-read-data (subpath \"/usr/lib\") (subpath \"/System/Library\") (subpath \"/Library/Preferences\"))\n\
        (allow file-read-metadata (literal \"/\") (subpath \"/usr\") (subpath \"/System\"))\n\
        (allow file-map-executable (subpath \"/usr/lib\") (subpath \"/System/Library\"))\n",
    );
    if let Some(archive) = read_only_archive {
        let mut allowed_paths = Vec::with_capacity(2);
        let raw_str = archive.to_string_lossy().into_owned();
        if let Ok(canon) = std::fs::canonicalize(archive) {
            let canon_str = canon.to_string_lossy().into_owned();
            if canon_str != raw_str {
                allowed_paths.push(canon_str);
            }
        }
        allowed_paths.push(raw_str);
        for p in allowed_paths {
            let escaped = p.replace('\\', "\\\\").replace('"', "\\\"");
            let _ = write!(
                profile,
                "(allow file-read-data (literal \"{escaped}\"))\n\
                 (allow file-read-metadata (literal \"{escaped}\"))\n"
            );
        }
    }
    profile.push_str("(deny network*)\n(deny file-write*)\n");

    let c_profile = CString::new(profile)
        .map_err(|e| CoreError::Worker(format!("invalid Seatbelt profile: {e}")))?;
    let mut err_buf: *mut c_char = std::ptr::null_mut();

    #[allow(unsafe_code)]
    // SAFETY: `c_profile` is a valid NUL-terminated Seatbelt profile string and `err_buf` is
    // a valid mutable out-pointer for `sandbox_init`.
    let rc = unsafe { sandbox_init(c_profile.as_ptr(), 0, &raw mut err_buf) };
    if rc != 0 {
        let msg = if err_buf.is_null() {
            format!("sandbox_init returned {rc}")
        } else {
            #[allow(unsafe_code)]
            // SAFETY: `sandbox_init` populated `err_buf` with a valid C string on error.
            let text = unsafe { CStr::from_ptr(err_buf) }
                .to_string_lossy()
                .into_owned();
            #[allow(unsafe_code)]
            // SAFETY: `err_buf` was allocated by `sandbox_init` and is freed exactly once.
            unsafe {
                sandbox_free_error(err_buf);
            }
            text
        };
        return Err(CoreError::Worker(format!("macOS Seatbelt failed: {msg}")));
    }

    Ok(JailStatus {
        active: true,
        mechanism: "macos-seatbelt",
        detail: "Seatbelt profile active (deny network*, deny file-write*)".to_owned(),
    })
}

#[cfg(target_os = "linux")]
fn engage_linux_landlock_seccomp(
    read_only_archive: Option<&std::path::Path>,
) -> Result<JailStatus, CoreError> {
    use std::collections::BTreeMap;

    use landlock::{
        ABI, Access, AccessFs, CompatLevel, Compatible, PathBeneath, PathFd, Ruleset, RulesetAttr,
        RulesetCreatedAttr, RulesetStatus,
    };
    use seccompiler::{BpfProgram, SeccompAction, SeccompFilter, TargetArch};

    #[allow(unsafe_code)]
    // SAFETY: `PR_SET_NO_NEW_PRIVS` takes integer constants with no pointer dereferences.
    let rc = unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) };
    if rc != 0 {
        return Err(CoreError::Worker(
            "prctl(PR_SET_NO_NEW_PRIVS) failed".to_owned(),
        ));
    }

    let mut ruleset = Ruleset::default()
        .set_compatibility(CompatLevel::BestEffort)
        .handle_access(AccessFs::from_all(ABI::V5))
        .map_err(|e| CoreError::Worker(format!("landlock handle_access: {e}")))?
        .create()
        .map_err(|e| CoreError::Worker(format!("landlock create: {e}")))?;

    if let Some(archive_path) = read_only_archive {
        let fd = PathFd::new(archive_path)
            .map_err(|e| CoreError::Worker(format!("landlock PathFd: {e}")))?;
        ruleset = ruleset
            .add_rule(PathBeneath::new(fd, AccessFs::ReadFile))
            .map_err(|e| CoreError::Worker(format!("landlock add_rule: {e}")))?;
    }

    let status = ruleset
        .restrict_self()
        .map_err(|e| CoreError::Worker(format!("landlock restrict_self: {e}")))?;

    // Compile and install BPF syscall denylist blocking network, exec, ptrace, mount, and BPF.
    let target_arch = TargetArch::try_from(std::env::consts::ARCH)
        .map_err(|e| CoreError::Worker(format!("seccomp arch unsupported: {e}")))?;
    let mut rules: BTreeMap<i64, Vec<seccompiler::SeccompRule>> = BTreeMap::new();
    let blocked: &[i64] = &[
        libc::SYS_socket,
        libc::SYS_connect,
        libc::SYS_bind,
        libc::SYS_listen,
        libc::SYS_accept,
        libc::SYS_accept4,
        libc::SYS_sendto,
        libc::SYS_sendmsg,
        libc::SYS_sendmmsg,
        libc::SYS_socketpair,
        libc::SYS_execve,
        libc::SYS_execveat,
        libc::SYS_ptrace,
        libc::SYS_mount,
        libc::SYS_umount2,
        libc::SYS_bpf,
        libc::SYS_perf_event_open,
        libc::SYS_userfaultfd,
        libc::SYS_keyctl,
        libc::SYS_add_key,
        libc::SYS_request_key,
        libc::SYS_io_uring_setup,
        // `clone`/`clone3` remain allowed so in-process Rayon / `rar-rs` parallel threads keep
        // working on glibc 2.34+, while `fork`, `vfork`, `execve*`, `unshare`, and `setns` stay blocked.
        libc::SYS_memfd_create,
        libc::SYS_unshare,
        libc::SYS_setns,
        libc::SYS_process_vm_readv,
        libc::SYS_process_vm_writev,
        #[cfg(target_arch = "x86_64")]
        libc::SYS_fork,
        #[cfg(target_arch = "x86_64")]
        libc::SYS_vfork,
        #[cfg(target_arch = "x86_64")]
        libc::SYS_kexec_load,
    ];
    for &sysno in blocked {
        rules.insert(sysno, Vec::new());
    }
    let filter = SeccompFilter::new(
        rules,
        SeccompAction::Allow,
        SeccompAction::Errno(u32::try_from(libc::EPERM).unwrap_or(1)),
        target_arch,
    )
    .map_err(|e| CoreError::Worker(format!("seccomp filter build: {e}")))?;
    let bpf: BpfProgram = filter
        .try_into()
        .map_err(|e| CoreError::Worker(format!("seccomp BPF compile: {e}")))?;
    seccompiler::apply_filter(&bpf)
        .map_err(|e| CoreError::Worker(format!("seccomp apply_filter: {e}")))?;

    let (active, detail) = match status.ruleset {
        RulesetStatus::FullyEnforced => (true, "Landlock V5 + seccomp-bpf fully enforced"),
        RulesetStatus::PartiallyEnforced => {
            (true, "Landlock partially enforced + seccomp-bpf active")
        }
        RulesetStatus::NotEnforced => (
            false,
            "seccomp-bpf active (Landlock unavailable on kernel — FS isolation inactive)",
        ),
    };
    Ok(JailStatus {
        active,
        mechanism: "linux-landlock-seccomp",
        detail: detail.to_owned(),
    })
}

#[cfg(target_os = "windows")]
#[allow(unsafe_code)]
fn engage_windows_job_sandbox() -> Result<JailStatus, CoreError> {
    use std::ffi::c_void;
    use std::ptr;

    const JOB_OBJECT_BASIC_UI_RESTRICTIONS: u32 = 4;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;
    const JOB_OBJECT_LIMIT_ACTIVE_PROCESS: u32 = 0x0000_0008;
    const JOB_OBJECT_LIMIT_PROCESS_MEMORY: u32 = 0x0000_0100;
    const JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION: u32 = 0x0000_0400;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x0000_2000;
    const JOB_OBJECT_UILIMIT_ALL: u32 = 0x0000_00FF;
    const TOKEN_ADJUST_PRIVILEGES: u32 = 0x0020;

    #[repr(C)]
    #[derive(Default)]
    struct IoCounters {
        read_ops: u64,
        write_ops: u64,
        other_ops: u64,
        read_bytes: u64,
        write_bytes: u64,
        other_bytes: u64,
    }
    #[repr(C)]
    #[derive(Default)]
    struct BasicLimitInfo {
        per_process_time: i64,
        per_job_time: i64,
        limit_flags: u32,
        min_ws: usize,
        max_ws: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }
    #[repr(C)]
    #[derive(Default)]
    struct ExtendedLimitInfo {
        basic: BasicLimitInfo,
        io_info: IoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory: usize,
        peak_job_memory: usize,
    }
    #[repr(C)]
    struct BasicUiRestrictions {
        ui_restrictions_class: u32,
    }

    // SAFETY: Standard Win32 kernel32 JobObject FFI declarations.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(sa: *mut c_void, name: *const u16) -> *mut c_void;
        fn SetInformationJobObject(
            job: *mut c_void,
            info_class: u32,
            info: *const c_void,
            info_len: u32,
        ) -> i32;
        fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
        fn GetCurrentProcess() -> *mut c_void;
        fn CloseHandle(h: *mut c_void) -> i32;
    }
    // SAFETY: Standard Win32 advapi32 process token privilege FFI declarations.
    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn OpenProcessToken(process: *mut c_void, access: u32, token: *mut *mut c_void) -> i32;
        fn AdjustTokenPrivileges(
            token: *mut c_void,
            disable_all: i32,
            new_state: *const c_void,
            buf_len: u32,
            prev: *mut c_void,
            ret_len: *mut u32,
        ) -> i32;
    }

    // SAFETY: Standard Win32 JobObject + token privilege stripping applied to self.
    unsafe {
        let job = CreateJobObjectW(ptr::null_mut(), ptr::null());
        if job.is_null() {
            return Err(CoreError::Worker("CreateJobObjectW failed".to_owned()));
        }
        let mut ext = ExtendedLimitInfo::default();
        ext.basic.limit_flags = JOB_OBJECT_LIMIT_ACTIVE_PROCESS
            | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
            | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION
            | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
        ext.basic.active_process_limit = 1;
        ext.process_memory_limit = 1024 * 1024 * 1024;
        if SetInformationJobObject(
            job,
            JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
            (&raw const ext).cast::<c_void>(),
            u32::try_from(std::mem::size_of::<ExtendedLimitInfo>()).unwrap_or(0),
        ) == 0
        {
            CloseHandle(job);
            return Err(CoreError::Worker(
                "SetInformationJobObject(ExtendedLimitInfo) failed".to_owned(),
            ));
        }
        let ui = BasicUiRestrictions {
            ui_restrictions_class: JOB_OBJECT_UILIMIT_ALL,
        };
        if SetInformationJobObject(
            job,
            JOB_OBJECT_BASIC_UI_RESTRICTIONS,
            (&raw const ui).cast::<c_void>(),
            u32::try_from(std::mem::size_of::<BasicUiRestrictions>()).unwrap_or(0),
        ) == 0
        {
            CloseHandle(job);
            return Err(CoreError::Worker(
                "SetInformationJobObject(BasicUiRestrictions) failed".to_owned(),
            ));
        }
        let assigned = AssignProcessToJobObject(job, GetCurrentProcess());
        if assigned == 0 {
            CloseHandle(job);
            return Err(CoreError::Worker(
                "AssignProcessToJobObject failed".to_owned(),
            ));
        }
        let mut token: *mut c_void = ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES, &raw mut token) != 0
            && !token.is_null()
        {
            let priv_ok =
                AdjustTokenPrivileges(token, 1, ptr::null(), 0, ptr::null_mut(), ptr::null_mut());
            CloseHandle(token);
            if priv_ok == 0 {
                return Err(CoreError::Worker("AdjustTokenPrivileges failed".to_owned()));
            }
        }
    }

    // JobObject limits resources/UI only; full AppContainer FS/network isolation is not engaged.
    Ok(JailStatus {
        active: false,
        mechanism: "windows-job-limited",
        detail: "JobObject (1 proc, 1 GiB cap, UI isolated) + token privileges stripped (no AppContainer FS/net jail)".to_owned(),
    })
}

/// Executes an active security self-test proving writes and outbound sockets are blocked.
#[must_use]
pub fn run_sandbox_self_test(
    forbidden_write_path: &str,
) -> (bool, Option<String>, bool, Option<String>) {
    let (write_blocked, write_error) = match std::fs::File::create(forbidden_write_path) {
        Ok(_) => {
            let _ = std::fs::remove_file(forbidden_write_path);
            (false, None)
        }
        Err(e) => (true, Some(e.to_string())),
    };
    let (network_blocked, network_error) = match std::net::TcpStream::connect_timeout(
        &std::net::SocketAddr::from(([1, 1, 1, 1], 80)),
        std::time::Duration::from_millis(250),
    ) {
        Ok(_) => (false, None),
        Err(e) => (true, Some(e.to_string())),
    };
    (write_blocked, write_error, network_blocked, network_error)
}
