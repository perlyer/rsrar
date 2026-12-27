//! Lock-free cooperative cancellation and zero-CPU pause parking.

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use parking_lot::{Condvar, Mutex};

use crate::error::CoreError;

/// Execution state for an active archive operation.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExecState {
    Running = 0,
    Paused = 1,
    Cancelled = 2,
}

/// Cooperative cancellation and pause token shared between UI/CLI and workers.
///
/// Checking in the `Running` state is a single `Relaxed` atomic load.
/// Pausing parks worker threads on a `Condvar` (`0%` CPU).
#[derive(Clone, Debug)]
pub struct CancelToken {
    state: Arc<AtomicU8>,
    park_lock: Arc<(Mutex<()>, Condvar)>,
}

impl Default for CancelToken {
    fn default() -> Self {
        Self::new()
    }
}

impl CancelToken {
    /// Creates a new token in the [`ExecState::Running`] state.
    #[must_use]
    pub fn new() -> Self {
        Self {
            state: Arc::new(AtomicU8::new(ExecState::Running as u8)),
            park_lock: Arc::new((Mutex::new(()), Condvar::new())),
        }
    }

    /// Returns the current [`ExecState`].
    #[must_use]
    pub fn state(&self) -> ExecState {
        match self.state.load(Ordering::Acquire) {
            1 => ExecState::Paused,
            2 => ExecState::Cancelled,
            _ => ExecState::Running,
        }
    }

    /// Returns `true` if cancellation has been requested.
    #[inline]
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.state.load(Ordering::Acquire) == ExecState::Cancelled as u8
    }

    /// Returns `true` if the token is currently paused.
    #[inline]
    #[must_use]
    pub fn is_paused(&self) -> bool {
        self.state.load(Ordering::Acquire) == ExecState::Paused as u8
    }

    /// Hot-path checkpoint invoked between I/O chunks (`64–256 KiB`).
    ///
    /// # Errors
    /// Returns [`CoreError::Cancelled`] once cancelled.
    #[inline]
    pub fn check_or_wait(&self) -> Result<(), CoreError> {
        match self.state.load(Ordering::Relaxed) {
            0 => Ok(()),
            1 => self.wait_while_paused(),
            _ => Err(CoreError::Cancelled),
        }
    }

    #[cold]
    fn wait_while_paused(&self) -> Result<(), CoreError> {
        let (mutex, condvar) = &*self.park_lock;
        let mut guard = mutex.lock();
        loop {
            match self.state.load(Ordering::Acquire) {
                0 => return Ok(()),
                2 => return Err(CoreError::Cancelled),
                _ => condvar.wait(&mut guard),
            }
        }
    }

    /// Requests a cooperative pause. Does nothing if already cancelled.
    pub fn pause(&self) {
        let _ = self.state.compare_exchange(
            ExecState::Running as u8,
            ExecState::Paused as u8,
            Ordering::AcqRel,
            Ordering::Acquire,
        );
    }

    /// Resumes parked workers if currently paused.
    pub fn resume(&self) {
        if self
            .state
            .compare_exchange(
                ExecState::Paused as u8,
                ExecState::Running as u8,
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .is_ok()
        {
            let _guard = self.park_lock.0.lock();
            self.park_lock.1.notify_all();
        }
    }

    /// Cancels the operation immediately and wakes all parked workers.
    pub fn cancel(&self) {
        self.state
            .store(ExecState::Cancelled as u8, Ordering::Release);
        let _guard = self.park_lock.0.lock();
        self.park_lock.1.notify_all();
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicBool;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn pause_resume_and_cancel() {
        let tok = CancelToken::new();
        assert_eq!(tok.state(), ExecState::Running);
        assert!(tok.check_or_wait().is_ok());

        tok.pause();
        assert!(tok.is_paused());

        let resumed = Arc::new(AtomicBool::new(false));
        let resumed_clone = Arc::clone(&resumed);
        let tok_clone = tok.clone();
        let handle = thread::spawn(move || {
            let res = tok_clone.check_or_wait();
            resumed_clone.store(res.is_ok(), Ordering::SeqCst);
        });

        thread::sleep(Duration::from_millis(20));
        assert!(!resumed.load(Ordering::SeqCst));
        tok.resume();
        handle.join().unwrap();
        assert!(resumed.load(Ordering::SeqCst));

        tok.pause();
        let tok_cancel = tok.clone();
        let handle2 = thread::spawn(move || tok_cancel.check_or_wait());
        thread::sleep(Duration::from_millis(20));
        tok.cancel();
        assert!(matches!(handle2.join().unwrap(), Err(CoreError::Cancelled)));
    }

    #[test]
    fn rapid_pause_resume_cancel_never_deadlocks() {
        for _ in 0..250 {
            let tok = CancelToken::new();
            tok.pause();
            let t_worker = tok.clone();
            let worker = thread::spawn(move || t_worker.check_or_wait());
            thread::yield_now();
            tok.resume();
            let res = worker.join().unwrap();
            assert!(res.is_ok());

            let tok2 = CancelToken::new();
            tok2.pause();
            let t_worker2 = tok2.clone();
            let worker2 = thread::spawn(move || t_worker2.check_or_wait());
            thread::yield_now();
            tok2.cancel();
            let res2 = worker2.join().unwrap();
            assert!(matches!(res2, Err(CoreError::Cancelled)));
        }
    }
}
