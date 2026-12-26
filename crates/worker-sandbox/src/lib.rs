//! OS-sandboxed worker library & `postcard` RPC client for untrusted parsers and read-only RAR.

#![deny(unsafe_code)]

pub mod client;
pub mod jail;
pub mod protocol;
pub mod rar_engine;

pub use client::{WorkerClient, locate_worker_binary};
pub use jail::{JailStatus, engage_sandbox_jail, run_sandbox_self_test};
pub use protocol::{
    WorkerEntryMeta, WorkerErrorKind, WorkerRequest, WorkerResponse, read_frame, write_frame,
};
pub use rar_engine::{
    ExternalRarEngines, build_external_rar_create_command, inspect_rar_readonly,
    stream_extract_rar_readonly,
};
