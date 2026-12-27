//! Shared archive operations (`extract`, `compress`, `verify`, `diff`, `convert`)
//! reused by both `rsrar-cli` and `rsrar-gui`.

use std::collections::{HashMap, HashSet};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::UNIX_EPOCH;

use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use ignore::WalkBuilder;
use rsrar_core::{
    ArchiveFormatId, ArchiveReader, ArchiveWriter, CancelToken, CompressOpts, CoreError, EntryKind,
    ExtractOpts, ExtractionReport, LocalFileBackend, NullProgressSink, ProgressSink, SafeEntrySink,
    StorageBackend, TaintOrigin, WriteEntryMeta,
};
use rsrar_crypto::{Argon2Params, KeyfileDigest, SecretPassword};
use rsrar_formats::{CreateArchiveParams, create_archive, open_archive};
use rsrar_os_integration::move_to_trash;
use rsrar_security::{CapStdExtractionSink, ExtractionOptions, QuotaConfig};
use serde::{Deserialize, Serialize};

use crate::{
    CompressionAdvice, SmartExtractPlan, TransactionalFile, analyze_for_compression, archive_stem,
    plan_smart_extract,
};

/// Structural/content comparison result between two archives.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiffReport {
    pub added: Vec<String>,
    pub removed: Vec<String>,
    pub changed: Vec<String>,
}

/// Compiles glob patterns into a [`GlobSet`] (`None` when `patterns` is empty).
pub fn build_globset(patterns: &[String]) -> Result<Option<GlobSet>, CoreError> {
    if patterns.is_empty() {
        return Ok(None);
    }
    let mut b = GlobSetBuilder::new();
    for p in patterns {
        let g = GlobBuilder::new(p)
            .build()
            .map_err(|e| CoreError::InvalidArgument(format!("invalid glob '{p}': {e}")))?;
        b.add(g);
    }
    let set = b
        .build()
        .map_err(|e| CoreError::InvalidArgument(format!("glob build error: {e}")))?;
    Ok(Some(set))
}

/// Extracts entries using `reader` and `CapStdExtractionSink`, rolling back on failure.
pub fn extract_with_reader(
    reader: &dyn ArchiveReader,
    archive_hint: &Path,
    archive_compressed_len: u64,
    selected_indices: &[u32],
    all_entry_paths: &[&str],
    opts: &ExtractOpts,
    taint: Option<TaintOrigin>,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<(ExtractionReport, SmartExtractPlan), CoreError> {
    let quota = QuotaConfig {
        max_total_bytes: opts.limit_mem_bytes.map(|m| m.saturating_mul(16)),
        ..Default::default()
    };
    extract_with_reader_policy(
        reader,
        archive_hint,
        archive_compressed_len,
        selected_indices,
        all_entry_paths,
        opts,
        taint,
        true,
        quota,
        progress,
        cancel,
    )
}

/// Extracts entries with explicit `preserve_permissions` and [`QuotaConfig`] overrides.
pub fn extract_with_reader_policy(
    reader: &dyn ArchiveReader,
    archive_hint: &Path,
    archive_compressed_len: u64,
    selected_indices: &[u32],
    all_entry_paths: &[&str],
    opts: &ExtractOpts,
    taint: Option<TaintOrigin>,
    preserve_permissions: bool,
    quota: QuotaConfig,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<(ExtractionReport, SmartExtractPlan), CoreError> {
    let smart_plan = plan_smart_extract(
        &opts.output_dir,
        archive_hint,
        all_entry_paths,
        opts.smart_extract,
    );
    let sink_opts = ExtractionOptions {
        overwrite: opts.overwrite,
        strip_components: opts.strip_components,
        skip_os_junk: opts.skip_os_junk,
        preserve_motw: opts.preserve_motw,
        allow_unsafe_links: opts.allow_unsafe_links,
        preserve_permissions,
        taint_origin: taint,
        quota,
    };
    let sink = CapStdExtractionSink::new(&smart_plan.destination, sink_opts)?;
    sink.set_compressed_hint(archive_compressed_len);
    match reader.extract_entries(selected_indices, &sink, progress, cancel) {
        Ok(report) => Ok((report, smart_plan)),
        Err(err) => {
            sink.rollback();
            Err(err)
        }
    }
}

/// Writes disk files, directories, symlinks, and optional stdin (`"-"`) into `writer`.
pub fn write_disk_inputs(
    writer: &mut dyn ArchiveWriter,
    inputs: &[PathBuf],
    opts: &CompressOpts,
    inc: Option<&GlobSet>,
    exc: Option<&GlobSet>,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<(), CoreError> {
    for input in inputs {
        if input.as_os_str() == "-" {
            let mut buf = Vec::new();
            io::stdin().read_to_end(&mut buf)?;
            let meta = WriteEntryMeta {
                archive_path: "stdin.bin".to_owned(),
                is_dir: false,
                size_hint: Some(buf.len() as u64),
                mtime_unix_sec: None,
                unix_mode: Some(0o644),
                symlink_target: None,
                force_store: opts.smart_compress
                    && analyze_for_compression(buf.get(..8192).unwrap_or(&buf), None)
                        == CompressionAdvice::Store,
            };
            writer.add_entry(meta, &mut &buf[..], progress, cancel)?;
            continue;
        }
        let lmd = std::fs::symlink_metadata(input).map_err(|e| {
            if e.kind() == io::ErrorKind::NotFound {
                CoreError::NotFound(input.display().to_string())
            } else {
                CoreError::Io(e)
            }
        })?;
        if lmd.file_type().is_symlink() {
            let name = input
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("link")
                .to_owned();
            if opts.preserve_symlinks {
                add_symlink_entry(writer, input, &name, &lmd, progress, cancel)?;
            } else if input.is_file() {
                add_disk_file(writer, input, &name, opts, progress, cancel)?;
            }
            continue;
        }
        if lmd.is_file() {
            let name = input
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("file.bin")
                .to_owned();
            add_disk_file(writer, input, &name, opts, progress, cancel)?;
        } else if lmd.is_dir() {
            let base = input.parent().unwrap_or(input);
            let mut wb = WalkBuilder::new(input);
            wb.hidden(!opts.include_hidden)
                .git_ignore(opts.respect_gitignore)
                .git_global(opts.respect_gitignore)
                .git_exclude(opts.respect_gitignore)
                .ignore(opts.respect_gitignore)
                .follow_links(false);
            for dent in wb.build().flatten() {
                cancel.check_or_wait()?;
                let p = dent.path();
                if p == input {
                    continue;
                }
                let rel = p
                    .strip_prefix(base)
                    .unwrap_or(p)
                    .to_string_lossy()
                    .replace('\\', "/");
                if let Some(f) = inc
                    && !f.is_match(&rel)
                {
                    continue;
                }
                if let Some(f) = exc
                    && f.is_match(&rel)
                {
                    continue;
                }
                let Ok(meta_l) = std::fs::symlink_metadata(p) else {
                    continue;
                };
                if meta_l.file_type().is_symlink() {
                    if opts.preserve_symlinks {
                        add_symlink_entry(writer, p, &rel, &meta_l, progress, cancel)?;
                    }
                } else if meta_l.is_file() {
                    add_disk_file(writer, p, &rel, opts, progress, cancel)?;
                }
            }
        } else {
            return Err(CoreError::NotFound(input.display().to_string()));
        }
    }
    Ok(())
}

fn mtime_unix_sec(md: &std::fs::Metadata) -> Option<i64> {
    let sys = md.modified().ok()?;
    match sys.duration_since(UNIX_EPOCH) {
        Ok(d) => i64::try_from(d.as_secs()).ok(),
        Err(e) => i64::try_from(e.duration().as_secs()).ok().map(|s| -s),
    }
}

#[cfg(unix)]
fn unix_mode_of(md: &std::fs::Metadata, preserve: bool) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    if !preserve {
        return 0o644;
    }
    md.permissions().mode() & 0o7777
}

#[cfg(not(unix))]
fn unix_mode_of(_md: &std::fs::Metadata, _preserve: bool) -> u32 {
    0o644
}

fn add_symlink_entry(
    writer: &mut dyn ArchiveWriter,
    disk_path: &Path,
    archive_path: &str,
    lmd: &std::fs::Metadata,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<(), CoreError> {
    let target = std::fs::read_link(disk_path)?;
    let meta = WriteEntryMeta {
        archive_path: archive_path.to_owned(),
        is_dir: false,
        size_hint: Some(0),
        mtime_unix_sec: mtime_unix_sec(lmd),
        unix_mode: Some(0o777),
        symlink_target: Some(target.to_string_lossy().into_owned()),
        force_store: true,
    };
    let mut empty = io::empty();
    writer.add_entry(meta, &mut empty, progress, cancel)
}

fn add_disk_file(
    writer: &mut dyn ArchiveWriter,
    disk_path: &Path,
    archive_path: &str,
    opts: &CompressOpts,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<(), CoreError> {
    let mut f = std::fs::File::open(disk_path)?;
    let md = f.metadata()?;
    let len = md.len();
    let force_store = if opts.smart_compress && len >= 64 {
        let head_len = usize::try_from(len.min(8192)).unwrap_or(8192);
        let mut head = vec![0u8; head_len];
        let n_head = f.read(&mut head)?;
        let mid_buf = if len > 64 * 1024 {
            let mut mid = vec![0u8; 8192];
            if f.seek(SeekFrom::Start(len / 2)).is_ok() {
                let n_mid = f.read(&mut mid).unwrap_or(0);
                mid.truncate(n_mid);
                Some(mid)
            } else {
                None
            }
        } else {
            None
        };
        f.seek(SeekFrom::Start(0))?;
        analyze_for_compression(head.get(..n_head).unwrap_or(&[]), mid_buf.as_deref())
            == CompressionAdvice::Store
    } else {
        false
    };
    let meta = WriteEntryMeta {
        archive_path: archive_path.to_owned(),
        is_dir: false,
        size_hint: Some(len),
        mtime_unix_sec: mtime_unix_sec(&md),
        unix_mode: Some(unix_mode_of(&md, opts.preserve_permissions)),
        symlink_target: None,
        force_store,
    };
    writer.add_entry(meta, &mut f, progress, cancel)
}

/// Verifies every regular file inside `reader` by streaming it to `io::sink()`.
pub fn verify_archive_reader(
    reader: &dyn ArchiveReader,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<u32, CoreError> {
    progress.on_phase_change(rsrar_core::OperationPhase::Verifying);
    let mut entries = Vec::new();
    reader.scan_entries(
        &mut |e| {
            entries.push(e);
            Ok(())
        },
        cancel,
    )?;
    let mut verified = 0u32;
    for e in &entries {
        cancel.check_or_wait()?;
        if matches!(e.kind, EntryKind::File) {
            progress.on_entry_start(
                e.index,
                &String::from_utf8_lossy(&e.raw_path),
                e.uncompressed_size,
            );
            let mut sink = io::sink();
            let written = reader.read_entry_stream(e.index, &mut sink, None, cancel)?;
            progress.on_bytes_processed(written, 0);
            verified = verified.saturating_add(1);
        }
    }
    Ok(verified)
}

/// Compares two archive readers by metadata/CRC32 or full BLAKE3 content hash (`deep`).
pub fn diff_archive_readers(
    reader_a: &dyn ArchiveReader,
    reader_b: &dyn ArchiveReader,
    deep: bool,
    cancel: &CancelToken,
) -> Result<DiffReport, CoreError> {
    let map_a = scan_diff_map(reader_a, deep, cancel)?;
    let map_b = scan_diff_map(reader_b, deep, cancel)?;
    let all_keys: HashSet<&String> = map_a.keys().chain(map_b.keys()).collect();
    let mut keys: Vec<&String> = all_keys.into_iter().collect();
    keys.sort();

    let mut added = Vec::new();
    let mut removed = Vec::new();
    let mut changed = Vec::new();
    for k in keys {
        match (map_a.get(k), map_b.get(k)) {
            (None, Some(_)) => added.push(k.clone()),
            (Some(_), None) => removed.push(k.clone()),
            (Some(a), Some(b)) if a != b => changed.push(k.clone()),
            _ => {}
        }
    }
    Ok(DiffReport {
        added,
        removed,
        changed,
    })
}

fn scan_diff_map(
    reader: &dyn ArchiveReader,
    deep: bool,
    cancel: &CancelToken,
) -> Result<HashMap<String, (u64, String)>, CoreError> {
    let mut entries = Vec::new();
    reader.scan_entries(
        &mut |e| {
            entries.push(e);
            Ok(())
        },
        cancel,
    )?;
    let mut map = HashMap::new();
    for e in entries {
        cancel.check_or_wait()?;
        if !matches!(e.kind, EntryKind::File) {
            continue;
        }
        let name = String::from_utf8_lossy(&e.raw_path).into_owned();
        let digest = if deep {
            let mut hasher = blake3::Hasher::new();
            let mut writer = Blake3Writer(&mut hasher);
            let _ = reader.read_entry_stream(e.index, &mut writer, None, cancel)?;
            hasher.finalize().to_hex().to_string()
        } else {
            e.checksum
                .map_or_else(String::new, |c| format!("{:08x}", c.crc32_or_prefix()))
        };
        map.insert(name, (e.uncompressed_size, digest));
    }
    Ok(map)
}

struct Blake3Writer<'a>(&'a mut blake3::Hasher);

impl io::Write for Blake3Writer<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.update(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Converts `src` archive into `target_fmt` inside `dst_dir` transactionally.
///
/// Guards against trashing the newly created file when `out_path` resolves to `src`.
pub fn convert_archive_file(
    src: &Path,
    dst_dir: &Path,
    target_fmt: ArchiveFormatId,
    password: Option<&SecretPassword>,
    keyfile: Option<&KeyfileDigest>,
    trash_source: bool,
    progress: &dyn ProgressSink,
    cancel: &CancelToken,
) -> Result<PathBuf, CoreError> {
    let needs_pw = matches!(
        target_fmt,
        ArchiveFormatId::RsrarVault | ArchiveFormatId::TarZstdRsrar | ArchiveFormatId::TarGzipRsrar
    );
    if needs_pw && password.is_none_or(|p| p.as_bytes().is_empty()) {
        return Err(CoreError::AuthFailed(
            "password is required when converting to an encrypted .rsrar format".to_owned(),
        ));
    }

    let backend = Arc::new(LocalFileBackend::open(src)?);
    let compressed_len = backend.len();
    let reader = open_archive(backend, Some(src), password.cloned(), keyfile.cloned())?;

    let td = tempfile::tempdir()?;
    let extract_dir = td.path().join("stage");
    std::fs::create_dir_all(&extract_dir)?;
    let sink = CapStdExtractionSink::new(&extract_dir, ExtractionOptions::default())?;
    sink.set_compressed_hint(compressed_len);
    if let Err(e) = reader.extract_entries(&[], &sink, progress, cancel) {
        sink.rollback();
        return Err(e);
    }

    std::fs::create_dir_all(dst_dir)?;
    let stem = archive_stem(src);
    let out_path = dst_dir.join(format!("{stem}.{}", target_fmt.default_extension()));
    let (file, tx) = TransactionalFile::create(&out_path)?;
    let mut writer = create_archive(
        file,
        &CreateArchiveParams {
            format: target_fmt,
            method: None,
            level: None,
            password,
            keyfile,
            encrypt_headers: password.is_some(),
            argon2: Argon2Params::default(),
        },
    )?;
    let staged_children: Vec<PathBuf> = std::fs::read_dir(&extract_dir)?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .collect();
    let compress_opts = CompressOpts {
        format: Some(target_fmt),
        include_hidden: true,
        smart_compress: true,
        ..Default::default()
    };
    write_disk_inputs(
        &mut *writer,
        &staged_children,
        &compress_opts,
        None,
        None,
        &NullProgressSink,
        cancel,
    )?;
    writer.finish(cancel)?;
    tx.commit()?;

    if trash_source {
        let same_file = match (src.canonicalize(), out_path.canonicalize()) {
            (Ok(a), Ok(b)) => a == b,
            _ => src == out_path,
        };
        if !same_file {
            let _ = move_to_trash(src);
        }
    }
    Ok(out_path)
}
