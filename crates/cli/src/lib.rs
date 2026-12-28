//! `rsrar` CLI library, executor, NDJSON emitter, and GUI->CLI `serializer`
//! (`serialize_plan_to_tokens` / `serialize_plan_to_string`).

#![forbid(unsafe_code)]

pub mod args;
pub mod runner;
pub mod serializer;
pub mod updater;

pub use args::{Cli, Commands, CompletionShell};
pub use runner::run_cli;
pub use serializer::{
    format_size_flag, parse_format_flag, parse_size_flag, quote_arg, serialize_plan_to_string,
    serialize_plan_to_tokens,
};
pub use updater::{
    DEFAULT_GITHUB_REPO, DEFAULT_GITHUB_URL, DEFAULT_STABLE_MANIFEST_URL, ReleaseUpdateReport,
    check_for_updates, compare_versions, current_updater_target, is_newer_version,
    normalize_version_tag,
};
