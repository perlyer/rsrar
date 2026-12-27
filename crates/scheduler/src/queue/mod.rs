//! Central `TaskQueue` with atomic 30/60 Hz telemetry snapshots and sparkline history rings.

mod binary_frame;

pub use binary_frame::{
    RSRQ_HEADER_LEN, RSRQ_MAGIC, RSRQ_TASK_FIXED_LEN, decode_queue_binary_frame,
    encode_queue_binary_frame,
};

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Instant;

use parking_lot::Mutex;
use rsrar_core::{ArchiveWarning, CancelToken, IoPriority, OperationPhase, ProgressSink};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Opaque unique task identifier.
pub type TaskId = String;

/// Lifecycle state of a scheduled task.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskStatus {
    Queued,
    Running,
    Paused,
    Completed,
    Failed,
    Cancelled,
}

/// Snapshot emitted at 30/60 Hz to GUI channels and CLI indicators.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskSnapshot {
    pub id: TaskId,
    pub label: String,
    pub status: TaskStatus,
    pub phase: OperationPhase,
    pub priority: IoPriority,
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub packed_bytes: u64,
    pub files_done: u64,
    pub speed_bps: u64,
    pub ratio_pct: f64,
    pub eta_ms: Option<u64>,
    pub current_entry: String,
    pub error: Option<String>,
    /// Recent speed samples (MB/s) for the `<canvas>` sparkline (up to 120 points).
    pub speed_history: Vec<f32>,
    /// Recent compression ratio samples (%) for the `<canvas>` sparkline.
    pub ratio_history: Vec<f32>,
}

/// Atomic telemetry sink updated lock-free by worker threads.
pub struct TaskTelemetry {
    bytes_done: AtomicU64,
    bytes_total: AtomicU64,
    packed_bytes: AtomicU64,
    files_done: AtomicU64,
    finished: AtomicBool,
    started_at: Instant,
    meta: Mutex<TelemetryMeta>,
}

impl std::fmt::Debug for TaskTelemetry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskTelemetry")
            .field("bytes_done", &self.bytes_done.load(Ordering::Relaxed))
            .field("finished", &self.finished.load(Ordering::Relaxed))
            .finish_non_exhaustive()
    }
}

struct TelemetryMeta {
    phase: OperationPhase,
    current_entry: String,
    speed_history: VecDeque<f32>,
    ratio_history: VecDeque<f32>,
    last_sample_bytes: u64,
    last_sample_at: Instant,
    last_speed_bps: u64,
}

impl TaskTelemetry {
    /// Creates a new telemetry collector.
    pub fn new(total_bytes: u64) -> Self {
        let now = Instant::now();
        Self {
            bytes_done: AtomicU64::new(0),
            bytes_total: AtomicU64::new(total_bytes),
            packed_bytes: AtomicU64::new(0),
            files_done: AtomicU64::new(0),
            finished: AtomicBool::new(false),
            started_at: now,
            meta: Mutex::new(TelemetryMeta {
                phase: OperationPhase::Preparing,
                current_entry: String::new(),
                speed_history: VecDeque::with_capacity(120),
                ratio_history: VecDeque::with_capacity(120),
                last_sample_bytes: 0,
                last_sample_at: now,
                last_speed_bps: 0,
            }),
        }
    }

    pub fn set_total_bytes(&self, total: u64) {
        self.bytes_total.store(total, Ordering::Relaxed);
    }

    pub fn mark_finished(&self) {
        self.finished.store(true, Ordering::Release);
    }

    pub fn is_finished(&self) -> bool {
        self.finished.load(Ordering::Acquire)
    }

    /// Resets the sampling baseline when resuming from a paused state.
    pub fn on_resume(&self) {
        let mut meta = self.meta.lock();
        meta.last_sample_bytes = self.bytes_done.load(Ordering::Relaxed);
        meta.last_sample_at = Instant::now();
    }

    /// Samples current speed/ratio into the 120-point ring and returns a UI snapshot.
    pub fn snapshot(
        &self,
        id: &str,
        label: &str,
        status: TaskStatus,
        priority: IoPriority,
        error: Option<String>,
    ) -> TaskSnapshot {
        let done = self.bytes_done.load(Ordering::Relaxed);
        let total = self.bytes_total.load(Ordering::Relaxed);
        let packed = self.packed_bytes.load(Ordering::Relaxed);
        let files = self.files_done.load(Ordering::Relaxed);

        let is_done = self.is_finished()
            || matches!(
                status,
                TaskStatus::Completed | TaskStatus::Failed | TaskStatus::Cancelled
            );
        let is_paused = status == TaskStatus::Paused;
        let ratio_pct = if done > 0 && packed > 0 {
            ((packed as f64 / done as f64) * 100.0).clamp(0.0, 999.9)
        } else {
            100.0
        };

        let mut meta = self.meta.lock();
        let inst_speed = if is_done || is_paused {
            0
        } else {
            let now = Instant::now();
            let dt = now.duration_since(meta.last_sample_at).as_secs_f64();
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            if dt >= 0.05 {
                let db = done.saturating_sub(meta.last_sample_bytes);
                meta.last_sample_bytes = done;
                meta.last_sample_at = now;
                let s = (db as f64 / dt).max(0.0);
                let mbs = (s / (1024.0 * 1024.0)) as f32;
                if meta.speed_history.len() >= 120 {
                    meta.speed_history.pop_front();
                }
                meta.speed_history.push_back(mbs);
                if meta.ratio_history.len() >= 120 {
                    meta.ratio_history.pop_front();
                }
                meta.ratio_history.push_back(ratio_pct as f32);
                let speed_u64 = s as u64;
                meta.last_speed_bps = speed_u64;
                speed_u64
            } else if meta.last_speed_bps > 0 {
                meta.last_speed_bps
            } else {
                let elapsed = now.duration_since(self.started_at).as_secs_f64().max(0.001);
                (done as f64 / elapsed) as u64
            }
        };

        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let eta_ms = if !is_done && !is_paused && total > done && inst_speed > 0 {
            Some(((total - done) as f64 / inst_speed as f64 * 1000.0) as u64)
        } else {
            None
        };

        TaskSnapshot {
            id: id.to_owned(),
            label: label.to_owned(),
            status,
            phase: meta.phase,
            priority,
            bytes_done: done,
            bytes_total: total,
            packed_bytes: packed,
            files_done: files,
            speed_bps: inst_speed,
            ratio_pct,
            eta_ms,
            current_entry: meta.current_entry.clone(),
            error,
            speed_history: meta.speed_history.iter().copied().collect(),
            ratio_history: meta.ratio_history.iter().copied().collect(),
        }
    }
}

impl ProgressSink for TaskTelemetry {
    fn on_phase_change(&self, phase: OperationPhase) {
        self.meta.lock().phase = phase;
    }

    fn on_entry_start(&self, _index: u32, display_path: &str, _total_bytes: u64) {
        self.files_done.fetch_add(1, Ordering::Relaxed);
        display_path.clone_into(&mut self.meta.lock().current_entry);
    }

    fn on_bytes_processed(&self, unpacked_delta: u64, packed_delta: u64) {
        self.bytes_done.fetch_add(unpacked_delta, Ordering::Relaxed);
        self.packed_bytes.fetch_add(packed_delta, Ordering::Relaxed);
    }

    fn on_warning(&self, _index: Option<u32>, _warning: ArchiveWarning) {}
}

/// Handle to a registered task inside [`TaskQueue`].
#[derive(Clone, Debug)]
pub struct TaskHandle {
    pub id: TaskId,
    pub label: String,
    pub cancel: CancelToken,
    pub telemetry: Arc<TaskTelemetry>,
}

struct TaskEntry {
    created_seq: u64,
    label: String,
    status: TaskStatus,
    priority: IoPriority,
    error: Option<String>,
    cancel: CancelToken,
    telemetry: Arc<TaskTelemetry>,
}

/// Thread-safe registry tracking active, paused, and recent background tasks.
#[derive(Default)]
pub struct TaskQueue {
    next_seq: AtomicU64,
    tasks: Mutex<HashMap<TaskId, TaskEntry>>,
}

impl std::fmt::Debug for TaskQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TaskQueue")
            .field("count", &self.tasks.lock().len())
            .field("next_seq", &self.next_seq.load(Ordering::Relaxed))
            .finish()
    }
}

impl TaskQueue {
    /// Creates an empty queue.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a new task and returns its handle.
    pub fn register(
        &self,
        label: impl Into<String>,
        total_bytes: u64,
        priority: IoPriority,
    ) -> TaskHandle {
        let id = Uuid::new_v4().simple().to_string();
        let label = label.into();
        let cancel = CancelToken::new();
        let telemetry = Arc::new(TaskTelemetry::new(total_bytes));
        let created_seq = self.next_seq.fetch_add(1, Ordering::Relaxed);
        self.tasks.lock().insert(
            id.clone(),
            TaskEntry {
                created_seq,
                label: label.clone(),
                status: TaskStatus::Running,
                priority,
                error: None,
                cancel: cancel.clone(),
                telemetry: Arc::clone(&telemetry),
            },
        );
        TaskHandle {
            id,
            label,
            cancel,
            telemetry,
        }
    }

    pub fn mark_completed(&self, id: &str) {
        if let Some(t) = self.tasks.lock().get_mut(id) {
            if t.cancel.is_cancelled() || t.status == TaskStatus::Cancelled {
                t.status = TaskStatus::Cancelled;
            } else {
                t.status = TaskStatus::Completed;
                t.telemetry.on_phase_change(OperationPhase::Completed);
            }
            t.telemetry.mark_finished();
        }
    }

    pub fn mark_failed(&self, id: &str, err: String) {
        if let Some(t) = self.tasks.lock().get_mut(id) {
            t.status = if t.cancel.is_cancelled() {
                TaskStatus::Cancelled
            } else {
                TaskStatus::Failed
            };
            t.error = Some(err);
            t.telemetry.mark_finished();
        }
    }

    pub fn pause(&self, id: &str) {
        if let Some(t) = self.tasks.lock().get_mut(id) {
            t.cancel.pause();
            if t.status == TaskStatus::Running {
                t.status = TaskStatus::Paused;
            }
        }
    }

    pub fn resume(&self, id: &str) {
        if let Some(t) = self.tasks.lock().get_mut(id) {
            t.cancel.resume();
            if t.status == TaskStatus::Paused {
                t.status = TaskStatus::Running;
                t.telemetry.on_resume();
            }
        }
    }

    pub fn cancel(&self, id: &str) {
        if let Some(t) = self.tasks.lock().get_mut(id) {
            t.cancel.cancel();
            t.status = TaskStatus::Cancelled;
            t.telemetry.mark_finished();
        }
    }

    pub fn set_priority(&self, id: &str, priority: IoPriority) {
        if let Some(t) = self.tasks.lock().get_mut(id) {
            t.priority = priority;
        }
    }

    /// Returns `true` if any task is still queued, running, or paused.
    pub fn has_active_tasks(&self) -> bool {
        self.tasks.lock().values().any(|t| {
            matches!(
                t.status,
                TaskStatus::Queued | TaskStatus::Running | TaskStatus::Paused
            )
        })
    }

    /// Removes a single finished (`Completed`, `Failed`, or `Cancelled`) task from history.
    pub fn dismiss(&self, id: &str) {
        let mut guard = self.tasks.lock();
        if guard.get(id).is_some_and(|t| {
            matches!(
                t.status,
                TaskStatus::Completed | TaskStatus::Failed | TaskStatus::Cancelled
            )
        }) {
            guard.remove(id);
        }
    }

    /// Removes all finished (`Completed`, `Failed`, or `Cancelled`) tasks from history.
    pub fn clear_finished(&self) {
        self.tasks.lock().retain(|_, t| {
            !matches!(
                t.status,
                TaskStatus::Completed | TaskStatus::Failed | TaskStatus::Cancelled
            )
        });
    }

    /// Returns snapshots for all tracked tasks in deterministic creation order.
    pub fn snapshots(&self) -> Vec<TaskSnapshot> {
        let guard = self.tasks.lock();
        let mut entries: Vec<(&TaskId, &TaskEntry)> = guard.iter().collect();
        entries.sort_unstable_by_key(|(_, t)| t.created_seq);
        entries
            .into_iter()
            .map(|(id, t)| {
                t.telemetry
                    .snapshot(id, &t.label, t.status, t.priority, t.error.clone())
            })
            .collect()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::indexing_slicing)]
mod tests {
    use super::*;

    #[test]
    fn finished_task_telemetry_freezes_and_ordering_is_deterministic() {
        let q = TaskQueue::new();
        let h1 = q.register("First", 1024, IoPriority::Normal);
        let h2 = q.register("Second", 2048, IoPriority::Normal);
        let h3 = q.register("Third", 4096, IoPriority::Normal);

        h1.telemetry.on_bytes_processed(1024, 512);
        q.mark_completed(&h1.id);
        let first_snap = q.snapshots();
        assert_eq!(first_snap.len(), 3);
        assert_eq!(first_snap[0].id, h1.id);
        assert_eq!(first_snap[1].id, h2.id);
        assert_eq!(first_snap[2].id, h3.id);

        std::thread::sleep(std::time::Duration::from_millis(65));
        let second_snap = q.snapshots();
        assert_eq!(second_snap[0].speed_bps, 0);
        assert_eq!(second_snap[0].eta_ms, None);
        assert_eq!(second_snap[0].speed_history, first_snap[0].speed_history);
        assert_eq!(second_snap[0].ratio_history, first_snap[0].ratio_history);
        assert_eq!(second_snap[0].id, h1.id);
        assert_eq!(second_snap[1].id, h2.id);
        assert_eq!(second_snap[2].id, h3.id);
    }

    #[test]
    fn pause_freezes_speed_and_cancel_beats_complete_race() {
        let q = TaskQueue::new();
        let h = q.register("Work", 10_000, IoPriority::Normal);
        h.telemetry.on_bytes_processed(4000, 2000);
        std::thread::sleep(std::time::Duration::from_millis(60));
        let s1 = q.snapshots();
        assert!(s1[0].speed_bps > 0);
        // Immediate follow-up (< 50ms) returns cached last_speed_bps instead of cumulative jump.
        let s2 = q.snapshots();
        assert_eq!(s2[0].speed_bps, s1[0].speed_bps);

        q.pause(&h.id);
        let hist_len = q.snapshots()[0].speed_history.len();
        std::thread::sleep(std::time::Duration::from_millis(65));
        let sp = q.snapshots();
        assert_eq!(sp[0].speed_bps, 0);
        assert_eq!(sp[0].eta_ms, None);
        assert_eq!(sp[0].speed_history.len(), hist_len);

        q.resume(&h.id);
        assert!(q.has_active_tasks());

        q.cancel(&h.id);
        assert!(!q.has_active_tasks());
        q.mark_completed(&h.id);
        let final_snap = q.snapshots();
        assert_eq!(final_snap[0].status, TaskStatus::Cancelled);
    }
}
