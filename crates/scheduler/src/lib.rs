//! Storage-aware scheduler, Smart Extract, Smart Compression, transactional file guards,
//! and central task queue for `rsrar`.

#![forbid(unsafe_code)]

pub mod device;
pub mod queue;
pub mod smart_compress;
pub mod smart_extract;
pub mod transactional;

pub use device::{DeviceClass, DeviceProfile, classify_path};
pub use queue::{
    RSRQ_HEADER_LEN, RSRQ_MAGIC, RSRQ_TASK_FIXED_LEN, TaskHandle, TaskId, TaskQueue, TaskSnapshot,
    TaskStatus, TaskTelemetry, decode_queue_binary_frame, encode_queue_binary_frame,
};
pub use smart_compress::{CompressionAdvice, analyze_for_compression, shannon_entropy};
pub use smart_extract::{SmartExtractPlan, archive_stem, plan_smart_extract};
pub use transactional::TransactionalFile;
