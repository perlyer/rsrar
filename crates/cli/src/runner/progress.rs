//! Terminal `indicatif` progress bar and NDJSON lifecycle records.

use std::io;

use indicatif::{ProgressBar, ProgressStyle};
use rsrar_core::{ArchiveWarning, OperationPhase, ProgressSink};
use serde::Serialize;

#[derive(Serialize)]
pub(super) struct NdjsonStarted<'a> {
    pub(super) event: &'static str,
    pub(super) op: &'static str,
    pub(super) archive: &'a str,
    pub(super) format: &'a str,
}

#[derive(Serialize)]
pub(super) struct NdjsonCompleted {
    pub(super) event: &'static str,
    pub(super) status: &'static str,
    pub(super) files_done: u32,
    pub(super) bytes_unpacked: u64,
    pub(super) elapsed_ms: u128,
}

pub(super) struct CliProgress {
    bar: Option<ProgressBar>,
    ndjson: bool,
}

impl CliProgress {
    pub(super) fn new(enabled: bool, ndjson: bool) -> Self {
        let bar = if enabled && !ndjson && std::io::IsTerminal::is_terminal(&io::stderr()) {
            let pb = ProgressBar::new_spinner();
            if let Ok(style) = ProgressStyle::with_template(
                "{spinner:.blue} [{elapsed_precise}] {bytes} ({bytes_per_sec}) {msg}",
            ) {
                pb.set_style(style);
            }
            Some(pb)
        } else {
            None
        };
        Self { bar, ndjson }
    }

    pub(super) fn finish(&self) {
        if let Some(pb) = &self.bar {
            pb.finish_and_clear();
        }
    }
}

impl ProgressSink for CliProgress {
    fn on_phase_change(&self, phase: OperationPhase) {
        if let Some(pb) = &self.bar {
            pb.set_message(format!("{phase:?}"));
        }
    }

    fn on_entry_start(&self, _index: u32, display_path: &str, _total_bytes: u64) {
        if let Some(pb) = &self.bar {
            pb.set_message(display_path.to_owned());
        }
    }

    fn on_bytes_processed(&self, unpacked_delta: u64, _packed_delta: u64) {
        if let Some(pb) = &self.bar {
            pb.inc(unpacked_delta);
        }
        if self.ndjson {
            let line = serde_json::json!({
                "event": "progress",
                "bytes_delta": unpacked_delta,
            });
            println!("{line}");
        }
    }

    fn on_warning(&self, _index: Option<u32>, warning: ArchiveWarning) {
        if self.ndjson {
            let line = serde_json::json!({
                "event": "warning",
                "code": warning.code,
                "entry": warning.entry,
                "message": warning.message,
            });
            println!("{line}");
        } else {
            eprintln!("warning [{}]: {}", warning.code, warning.message);
        }
    }
}
