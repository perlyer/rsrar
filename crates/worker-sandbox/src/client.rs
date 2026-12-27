//! Host-side client for spawning and communicating with the zero-privilege `rsrar-worker`.

use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use rsrar_core::CoreError;

use crate::protocol::{
    WorkerEntryMeta, WorkerErrorKind, WorkerRequest, WorkerResponse, read_frame, write_frame,
};

pub fn map_worker_error(kind: WorkerErrorKind, message: String) -> CoreError {
    match kind {
        WorkerErrorKind::AuthFailed => CoreError::AuthFailed(message),
        WorkerErrorKind::NotFound => CoreError::NotFound(message),
        WorkerErrorKind::Corrupt => CoreError::CorruptData(message),
        WorkerErrorKind::Worker => CoreError::Worker(message),
    }
}

/// Active sandboxed worker child process connected over anonymous pipes.
#[derive(Debug)]
pub struct WorkerClient {
    child: Child,
    stdin: ChildStdin,
    stdout: ChildStdout,
}

impl WorkerClient {
    /// Spawns `rsrar-worker` (searching next to current executable, then `PATH`).
    ///
    /// # Errors
    /// Returns [`CoreError::Worker`] if the worker binary cannot be launched.
    pub fn spawn(read_only_archive: Option<&Path>) -> Result<Self, CoreError> {
        let bin = locate_worker_binary()?;
        Self::spawn_with_bin(&bin, read_only_archive)
    }

    /// Spawns a specific `rsrar-worker` binary path over anonymous pipes.
    ///
    /// # Errors
    /// Returns [`CoreError::Worker`] if the worker binary cannot be launched.
    pub fn spawn_with_bin(bin: &Path, read_only_archive: Option<&Path>) -> Result<Self, CoreError> {
        #[cfg(target_os = "windows")]
        use std::os::windows::process::CommandExt;

        let mut cmd = Command::new(bin);
        #[cfg(target_os = "windows")]
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        if let Some(archive) = read_only_archive {
            cmd.arg("--archive").arg(archive);
        }
        let mut child = cmd
            .spawn()
            .map_err(|e| CoreError::Worker(format!("failed to spawn rsrar-worker: {e}")))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| CoreError::Worker("worker stdin missing".to_owned()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| CoreError::Worker("worker stdout missing".to_owned()))?;
        Ok(Self {
            child,
            stdin,
            stdout,
        })
    }

    /// Sends a request and reads a single response frame.
    ///
    /// # Errors
    /// Returns [`CoreError::Worker`] on IPC or worker failure.
    pub fn call(&mut self, req: &WorkerRequest) -> Result<WorkerResponse, CoreError> {
        write_frame(&mut self.stdin, req)?;
        read_frame(&mut self.stdout)?
            .ok_or_else(|| CoreError::Worker("worker exited unexpectedly".to_owned()))
    }

    /// Runs the built-in sandbox self-test inside the jailed worker process.
    ///
    /// # Errors
    /// Returns [`CoreError::Worker`] if the worker fails to respond.
    pub fn verify_sandbox_isolation(
        &mut self,
        forbidden_write_path: &Path,
    ) -> Result<(bool, bool), CoreError> {
        let resp = self.call(&WorkerRequest::TestSandboxViolation {
            forbidden_write_path: forbidden_write_path.display().to_string(),
        })?;
        match resp {
            WorkerResponse::SandboxTestResult {
                write_blocked,
                network_blocked,
                ..
            } => Ok((write_blocked, network_blocked)),
            WorkerResponse::Error { kind, message } => Err(map_worker_error(kind, message)),
            other => Err(CoreError::Worker(format!(
                "unexpected sandbox test response: {other:?}"
            ))),
        }
    }

    /// Requests read-only RAR entry inspection inside the worker.
    ///
    /// # Errors
    /// Returns [`CoreError`] on worker, auth, or format errors.
    pub fn inspect_rar_file(
        &mut self,
        password: Option<String>,
    ) -> Result<Vec<WorkerEntryMeta>, CoreError> {
        write_frame(
            &mut self.stdin,
            &WorkerRequest::InspectRarBytes { password },
        )?;
        let mut entries = Vec::new();
        while let Some(frame) = read_frame::<_, WorkerResponse>(&mut self.stdout)? {
            match frame {
                WorkerResponse::Entry(meta) => entries.push(meta),
                WorkerResponse::Completed { .. } => return Ok(entries),
                WorkerResponse::Error { kind, message } => {
                    return Err(map_worker_error(kind, message));
                }
                _ => {}
            }
        }
        Err(CoreError::Worker(
            "worker closed before Completed".to_owned(),
        ))
    }

    /// Streams selected RAR entry payloads from the jailed worker into `on_frame`.
    ///
    /// # Errors
    /// Returns [`CoreError`] on worker, auth, format, or callback errors.
    pub fn extract_rar_stream(
        &mut self,
        indices: Vec<u32>,
        password: Option<String>,
        mut on_frame: impl FnMut(WorkerResponse) -> Result<(), CoreError>,
    ) -> Result<(), CoreError> {
        write_frame(
            &mut self.stdin,
            &WorkerRequest::ExtractRarBytes { indices, password },
        )?;
        while let Some(frame) = read_frame::<_, WorkerResponse>(&mut self.stdout)? {
            match frame {
                WorkerResponse::Completed { .. } => return Ok(()),
                WorkerResponse::Error { kind, message } => {
                    return Err(map_worker_error(kind, message));
                }
                other => on_frame(other)?,
            }
        }
        Err(CoreError::Worker(
            "worker closed before Completed".to_owned(),
        ))
    }

    /// Gracefully shuts down the worker process.
    pub fn shutdown(mut self) {
        let _ = write_frame(&mut self.stdin, &WorkerRequest::Shutdown);
        let _ = self.child.wait();
    }
}

impl Drop for WorkerClient {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Locates the `rsrar-worker` binary via `RSRAR_WORKER_BIN`, sibling/ancestor dirs, or `PATH`.
pub fn locate_worker_binary() -> Result<PathBuf, CoreError> {
    let exe_name = if cfg!(windows) {
        "rsrar-worker.exe"
    } else {
        "rsrar-worker"
    };
    if let Some(explicit) = std::env::var_os("RSRAR_WORKER_BIN") {
        let p = PathBuf::from(explicit);
        if p.is_file() {
            return Ok(p);
        }
    }
    if let Ok(cur) = std::env::current_exe() {
        // Walk up ancestors to handle both `target/debug/deps/` and Cargo 1.98+
        // `target/debug/build/<pkg>/<hash>/out/` test runner layouts.
        for dir in cur.ancestors().skip(1).take(6) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(exe_name);
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    Err(CoreError::Worker(format!(
        "{exe_name} binary not found alongside executable or in PATH"
    )))
}

/// Finds an executable by base name in `PATH`.
#[must_use]
pub fn find_in_path(name: &str) -> Option<PathBuf> {
    let exe_name = if cfg!(windows) {
        format!("{name}.exe")
    } else {
        name.to_owned()
    };
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(&exe_name);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}
