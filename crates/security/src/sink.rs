//! Capability-based extraction sink built on `cap-std` with deferred link commit and rollback.

use std::collections::HashSet;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};

use cap_std::ambient_authority;
use cap_std::fs::{Dir, OpenOptions};
use parking_lot::Mutex;
use rsrar_core::{
    ArchiveEntry, ArchiveWarning, CancelToken, CoreError, EntryChecksum, ExtractionReport,
    OverwritePolicy, SafeEntrySink, SecurityViolation, TaintOrigin,
};
use uuid::Uuid;

use crate::path::{SafeRelativePath, is_os_junk_path, sanitize_archive_path};
use crate::quota::{QuotaConfig, QuotaCounters, QuotaGuardWriter, available_disk_space};
use crate::taint::stamp_taint_on_file;

/// Configuration controlling extraction safety and policy.
#[derive(Debug, Clone)]
pub struct ExtractionOptions {
    pub overwrite: OverwritePolicy,
    pub strip_components: u32,
    pub skip_os_junk: bool,
    pub preserve_motw: bool,
    pub allow_unsafe_links: bool,
    pub preserve_permissions: bool,
    pub taint_origin: Option<TaintOrigin>,
    pub quota: QuotaConfig,
}

impl Default for ExtractionOptions {
    fn default() -> Self {
        Self {
            overwrite: OverwritePolicy::Always,
            strip_components: 0,
            skip_os_junk: true,
            preserve_motw: true,
            allow_unsafe_links: false,
            preserve_permissions: true,
            taint_origin: None,
            quota: QuotaConfig::default(),
        }
    }
}

#[derive(Debug)]
enum PendingLink {
    Symlink {
        link_path: SafeRelativePath,
        target: String,
    },
    Hardlink {
        link_path: SafeRelativePath,
        target_path: SafeRelativePath,
    },
}

#[derive(Debug, Default)]
struct TxState {
    created_files: Vec<PathBuf>,
    created_dirs: Vec<PathBuf>,
    temp_files: Vec<PathBuf>,
    pending_links: Vec<PendingLink>,
    warnings: Vec<ArchiveWarning>,
    files_extracted: u32,
    dirs_created: u32,
    links_created: u32,
    entries_skipped: u32,
}

/// Capability-scoped extraction sink guaranteed never to escape `root_path`.
pub struct CapStdExtractionSink {
    root_dir: Dir,
    root_path: PathBuf,
    options: ExtractionOptions,
    quota_counters: Arc<QuotaCounters>,
    temp_seq: AtomicU32,
    tx: Mutex<TxState>,
}

impl std::fmt::Debug for CapStdExtractionSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CapStdExtractionSink")
            .field("root_path", &self.root_path)
            .field("written_bytes", &self.quota_counters.total_written())
            .finish_non_exhaustive()
    }
}

impl CapStdExtractionSink {
    /// Opens or creates `root_path` and captures a `cap_std::fs::Dir` handle to it.
    ///
    /// # Errors
    /// Returns [`CoreError::Io`] or [`CoreError::Security`] if opening or disk space checks fail.
    pub fn new(root_path: &Path, options: ExtractionOptions) -> Result<Self, CoreError> {
        std::fs::create_dir_all(root_path)?;
        if options.quota.free_space_reserve > 0
            && let Some(avail) = available_disk_space(root_path)
            && avail < options.quota.free_space_reserve
        {
            return Err(SecurityViolation::InsufficientDiskSpace {
                available: avail,
                required: options.quota.free_space_reserve,
            }
            .into());
        }
        let root_dir = Dir::open_ambient_dir(root_path, ambient_authority())?;
        Ok(Self {
            root_dir,
            root_path: root_path.to_path_buf(),
            options,
            quota_counters: Arc::new(QuotaCounters::new()),
            temp_seq: AtomicU32::new(1),
            tx: Mutex::new(TxState::default()),
        })
    }

    /// Sets the archive's compressed size hint for compression-ratio bomb checks.
    pub fn set_compressed_hint(&self, compressed_bytes: u64) {
        self.quota_counters.set_compressed_hint(compressed_bytes);
    }

    /// Returns total uncompressed bytes written through this sink so far.
    #[must_use]
    pub fn bytes_written(&self) -> u64 {
        self.quota_counters.total_written()
    }

    fn record_created_dir_ancestors(&self, components: &[String]) {
        let mut cur = PathBuf::new();
        let mut new_dirs = Vec::new();
        for seg in components {
            cur.push(seg);
            if !self.root_dir.exists(&cur) {
                new_dirs.push(cur.clone());
            }
        }
        if !new_dirs.is_empty() {
            let mut tx = self.tx.lock();
            tx.dirs_created = tx
                .dirs_created
                .saturating_add(u32::try_from(new_dirs.len()).unwrap_or(u32::MAX));
            tx.created_dirs.extend(new_dirs);
        }
    }

    fn create_dir_tracked(&self, components: &[String]) -> Result<(), CoreError> {
        if components.is_empty() {
            return Ok(());
        }
        self.record_created_dir_ancestors(components);
        let mut pb = PathBuf::new();
        for seg in components {
            pb.push(seg);
        }
        self.root_dir.create_dir_all(&pb)?;
        Ok(())
    }

    fn ensure_no_symlink_ancestors(
        &self,
        components: &[String],
        known_symlinks: &HashSet<PathBuf>,
        link_display: &str,
        target_display: &str,
    ) -> Result<(), CoreError> {
        let mut prefix = PathBuf::new();
        for seg in components {
            prefix.push(seg);
            if contains_symlink_path(known_symlinks, &prefix) {
                return Err(SecurityViolation::SymlinkEscape {
                    link_path: link_display.to_owned(),
                    target: target_display.to_owned(),
                }
                .into());
            }
            if let Ok(md) = self.root_dir.symlink_metadata(&prefix)
                && md.is_symlink()
            {
                return Err(SecurityViolation::SymlinkEscape {
                    link_path: link_display.to_owned(),
                    target: target_display.to_owned(),
                }
                .into());
            }
        }
        Ok(())
    }

    fn target_touches_symlink(
        &self,
        link_path: &SafeRelativePath,
        target: &str,
        known_symlinks: &HashSet<PathBuf>,
    ) -> bool {
        let mut stack: Vec<String> = link_path
            .split_parent_and_name()
            .map_or_default(|(p, _)| p.to_vec());
        for raw_seg in target.split(['/', '\\']) {
            if raw_seg.is_empty() || raw_seg == "." {
                continue;
            }
            if raw_seg == ".." {
                if stack.pop().is_none() {
                    return true;
                }
                continue;
            }
            stack.push(raw_seg.to_owned());
            let mut prefix = PathBuf::new();
            for s in &stack {
                prefix.push(s);
            }
            if contains_symlink_path(known_symlinks, &prefix) {
                return true;
            }
            if let Ok(md) = self.root_dir.symlink_metadata(&prefix)
                && md.is_symlink()
            {
                return true;
            }
        }
        false
    }

    fn normalize_entry_path(
        &self,
        decoded_path: &str,
    ) -> Result<Option<SafeRelativePath>, CoreError> {
        // Always sanitize BEFORE OS-junk filtering so `__MACOSX/../../etc/passwd` fails loudly.
        let safe = sanitize_archive_path(decoded_path)?;
        if safe.is_empty() {
            return Ok(None);
        }
        if self.options.skip_os_junk && is_os_junk_path(&safe.as_posix()) {
            let mut tx = self.tx.lock();
            tx.warnings.push(ArchiveWarning::new(
                "SKIPPED_OS_JUNK",
                Some(decoded_path.to_owned()),
                "Skipped OS metadata file",
            ));
            tx.entries_skipped += 1;
            return Ok(None);
        }
        let stripped = if self.options.strip_components > 0 {
            safe.strip_prefix_components(self.options.strip_components as usize)
        } else {
            Some(safe)
        };
        Ok(stripped)
    }

    fn resolve_overwrite_path(
        &self,
        rel: &SafeRelativePath,
        entry_mtime_unix_ns: Option<i128>,
    ) -> Result<Option<SafeRelativePath>, CoreError> {
        let rel_buf = rel.to_path_buf();
        if !self.root_dir.exists(&rel_buf) {
            return Ok(Some(rel.clone()));
        }
        match self.options.overwrite {
            OverwritePolicy::Always => Ok(Some(rel.clone())),
            OverwritePolicy::Newer => {
                let existing_ns = self
                    .root_dir
                    .metadata(&rel_buf)
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| system_time_to_unix_ns(t.into_std()));
                let should_overwrite = match (entry_mtime_unix_ns, existing_ns) {
                    (Some(src), Some(dst)) => src > dst,
                    _ => false,
                };
                if should_overwrite {
                    Ok(Some(rel.clone()))
                } else {
                    self.tx.lock().entries_skipped += 1;
                    Ok(None)
                }
            }
            OverwritePolicy::Skip => {
                self.tx.lock().entries_skipped += 1;
                Ok(None)
            }
            OverwritePolicy::Fail | OverwritePolicy::Prompt => {
                Err(CoreError::AlreadyExists(rel.as_posix()))
            }
            OverwritePolicy::Rename => {
                let (parent, name) = rel
                    .split_parent_and_name()
                    .ok_or_else(|| CoreError::InvalidArgument("empty path".to_owned()))?;
                let (stem, ext) = match name.rsplit_once('.') {
                    Some((s, e)) if !s.is_empty() => (s, format!(".{e}")),
                    _ => (name, String::new()),
                };
                for idx in 1..=9999u32 {
                    let candidate_name = format!("{stem} ({idx}){ext}");
                    let candidate = SafeRelativePath::from_parent_and_name(parent, &candidate_name);
                    if !self.root_dir.exists(candidate.to_path_buf()) {
                        return Ok(Some(candidate));
                    }
                }
                Err(CoreError::AlreadyExists(rel.as_posix()))
            }
        }
    }

    fn apply_permissions_on_file(&self, std_file: &std::fs::File, entry: &ArchiveEntry) {
        if !self.options.preserve_permissions {
            return;
        }
        #[cfg(unix)]
        if let Some(mode) = entry.unix_mode {
            use std::fs::Permissions;
            use std::os::unix::fs::PermissionsExt;
            let sanitized_mode = mode & 0o0777;
            if sanitized_mode != 0 {
                let _ = std_file.set_permissions(Permissions::from_mode(sanitized_mode));
            }
        }
        #[cfg(windows)]
        if let Some(attrs) = entry.win_attrs
            && (attrs & 0x0000_0001) != 0
            && let Ok(md) = std_file.metadata()
        {
            let mut perms = md.permissions();
            perms.set_readonly(true);
            let _ = std_file.set_permissions(perms);
        }
        #[cfg(not(any(unix, windows)))]
        let _ = (std_file, entry);
    }

    fn apply_mtime_on_file(std_file: &std::fs::File, entry: &ArchiveEntry) {
        if let Some(ns) = entry.mtime_unix_ns {
            let st = if ns >= 0 {
                let dur = std::time::Duration::from_nanos(u64::try_from(ns).unwrap_or(u64::MAX));
                std::time::UNIX_EPOCH.checked_add(dur)
            } else {
                let abs = u64::try_from(ns.saturating_abs()).unwrap_or(u64::MAX);
                std::time::UNIX_EPOCH.checked_sub(std::time::Duration::from_nanos(abs))
            };
            if let Some(mtime) = st {
                let _ = std_file.set_modified(mtime);
            }
        }
    }
}

impl SafeEntrySink for CapStdExtractionSink {
    fn create_dir(&self, decoded_path: &str) -> Result<(), CoreError> {
        let Some(safe) = self.normalize_entry_path(decoded_path)? else {
            return Ok(());
        };
        self.create_dir_tracked(safe.components())
    }

    fn write_file(
        &self,
        entry: &ArchiveEntry,
        decoded_path: &str,
        reader: &mut dyn Read,
        cancel: &CancelToken,
    ) -> Result<u64, CoreError> {
        cancel.check_or_wait()?;
        let Some(safe) = self.normalize_entry_path(decoded_path)? else {
            return Ok(0);
        };
        let Some(target_rel) = self.resolve_overwrite_path(&safe, entry.mtime_unix_ns)? else {
            return Ok(0);
        };
        let (parent_segs, _file_name) = target_rel
            .split_parent_and_name()
            .ok_or_else(|| CoreError::InvalidArgument("empty file path".to_owned()))?;

        let parent_buf = if parent_segs.is_empty() {
            PathBuf::from(".")
        } else {
            self.create_dir_tracked(parent_segs)?;
            let mut pb = PathBuf::new();
            for s in parent_segs {
                pb.push(s);
            }
            pb
        };

        let target_buf = target_rel.to_path_buf();
        let seq = self.temp_seq.fetch_add(1, Ordering::Relaxed);
        let short_id = Uuid::new_v4().simple().to_string();
        let short_prefix = short_id.get(..8).unwrap_or("tmp");
        // Keep staging filename independent of `file_name` length to avoid ENAMETOOLONG.
        let temp_name = format!(".rsrar-part-{seq}-{short_prefix}");
        let temp_rel = if parent_segs.is_empty() {
            PathBuf::from(&temp_name)
        } else {
            parent_buf.join(&temp_name)
        };

        let mut opts = OpenOptions::new();
        opts.create_new(true).write(true);
        let temp_file = self.root_dir.open_with(&temp_rel, &opts)?;
        self.tx.lock().temp_files.push(temp_rel.clone());

        let mut crc_hasher = crc32fast::Hasher::new();
        let mut blake_hasher = blake3::Hasher::new();
        let need_blake = matches!(entry.checksum, Some(EntryChecksum::Blake3(_)));

        let mut guard = QuotaGuardWriter::new(
            temp_file,
            Arc::clone(&self.quota_counters),
            self.options.quota.clone(),
        );
        let mut buf = vec![0u8; 64 * 1024];
        let mut total = 0u64;

        let copy_result: Result<(), CoreError> = (|| {
            loop {
                cancel.check_or_wait()?;
                let n = reader.read(&mut buf)?;
                if n == 0 {
                    break;
                }
                let Some(chunk) = buf.get(..n) else {
                    break;
                };
                guard.write_all(chunk)?;
                crc_hasher.update(chunk);
                if need_blake {
                    blake_hasher.update(chunk);
                }
                total = total.saturating_add(n as u64);
            }
            guard.flush()?;
            Ok(())
        })();

        if let Err(err) = copy_result {
            drop(guard);
            let _ = self.root_dir.remove_file(&temp_rel);
            self.tx.lock().temp_files.retain(|p| p != &temp_rel);
            // Preserve CoreError::Security wrapped inside QuotaGuardWriter's io::Error,
            // while keeping genuine OS io::Error kind/errno intact.
            if let CoreError::Io(io_err) = err {
                if io_err
                    .get_ref()
                    .is_some_and(<dyn std::error::Error + Send + Sync + 'static>::is::<CoreError>)
                {
                    let kind = io_err.kind();
                    if let Some(inner) = io_err.into_inner() {
                        match inner.downcast::<CoreError>() {
                            Ok(core_err) => return Err(*core_err),
                            Err(other) => return Err(CoreError::Io(io::Error::new(kind, other))),
                        }
                    }
                    return Err(CoreError::Io(io::Error::from(kind)));
                }
                return Err(CoreError::Io(io_err));
            }
            return Err(err);
        }

        // Verify expected checksum before atomic rename.
        if let Some(expected) = entry.checksum {
            match expected {
                EntryChecksum::Crc32(exp) => {
                    let actual = crc_hasher.finalize();
                    if actual != exp {
                        drop(guard);
                        let _ = self.root_dir.remove_file(&temp_rel);
                        self.tx.lock().temp_files.retain(|p| p != &temp_rel);
                        return Err(CoreError::ChecksumMismatch {
                            entry: target_rel.as_posix(),
                            expected: format!("{exp:08X}"),
                            actual: format!("{actual:08X}"),
                        });
                    }
                }
                EntryChecksum::Blake3(exp) => {
                    let actual = *blake_hasher.finalize().as_bytes();
                    if actual != exp {
                        drop(guard);
                        let _ = self.root_dir.remove_file(&temp_rel);
                        self.tx.lock().temp_files.retain(|p| p != &temp_rel);
                        return Err(CoreError::ChecksumMismatch {
                            entry: target_rel.as_posix(),
                            expected: "blake3".to_owned(),
                            actual: "mismatch".to_owned(),
                        });
                    }
                }
            }
        }

        let cap_file = guard.into_inner();
        let std_file = cap_file.into_std();

        // Invariant (ADR 0003): stamp MOTW/quarantine BEFORE Read-Only permissions and BEFORE rename.
        if self.options.preserve_motw
            && let Some(origin) = &self.options.taint_origin
        {
            let abs_temp = self.root_path.join(&temp_rel);
            if let Err(e) = stamp_taint_on_file(&std_file, &abs_temp, origin) {
                self.tx.lock().warnings.push(ArchiveWarning::new(
                    "MOTW_STAMP_FAILED",
                    Some(target_rel.as_posix()),
                    e.to_string(),
                ));
            }
        }

        Self::apply_mtime_on_file(&std_file, entry);
        // Invariant (ADR 0003): apply permissions directly on the open temp fd AFTER MOTW/quarantine
        // and BEFORE atomic rename (avoids TOCTOU).
        self.apply_permissions_on_file(&std_file, entry);
        let _ = std_file.sync_data();
        drop(std_file);

        // Atomic rename inside the capability-scoped directory handle.
        if let Err(e) = self.root_dir.rename(&temp_rel, &self.root_dir, &target_buf) {
            let _ = self.root_dir.remove_file(&temp_rel);
            self.tx.lock().temp_files.retain(|p| p != &temp_rel);
            return Err(e.into());
        }

        let mut tx = self.tx.lock();
        tx.temp_files.retain(|p| p != &temp_rel);
        tx.created_files.push(target_buf);
        tx.files_extracted += 1;
        Ok(total)
    }

    fn queue_symlink(&self, decoded_path: &str, target: &str) -> Result<(), CoreError> {
        let Some(safe) = self.normalize_entry_path(decoded_path)? else {
            return Ok(());
        };
        self.tx.lock().pending_links.push(PendingLink::Symlink {
            link_path: safe,
            target: target.to_owned(),
        });
        Ok(())
    }

    fn queue_hardlink(&self, decoded_path: &str, target_path: &str) -> Result<(), CoreError> {
        let Some(safe_link) = self.normalize_entry_path(decoded_path)? else {
            return Ok(());
        };
        let Some(safe_target) = self.normalize_entry_path(target_path)? else {
            return Err(SecurityViolation::SymlinkEscape {
                link_path: safe_link.as_posix(),
                target: target_path.to_owned(),
            }
            .into());
        };
        self.tx.lock().pending_links.push(PendingLink::Hardlink {
            link_path: safe_link,
            target_path: safe_target,
        });
        Ok(())
    }

    fn finalize_links(&self) -> Result<ExtractionReport, CoreError> {
        let pending = {
            let mut tx = self.tx.lock();
            std::mem::take(&mut tx.pending_links)
        };
        let mut known_symlinks: HashSet<PathBuf> = HashSet::new();
        for link in &pending {
            if let PendingLink::Symlink { link_path, .. } = link {
                insert_symlink_path(&mut known_symlinks, &link_path.to_path_buf());
            }
        }

        for link in pending {
            match link {
                PendingLink::Symlink { link_path, target } => {
                    if !self.options.allow_unsafe_links {
                        if !link_path.resolves_within_root(&target) {
                            return Err(SecurityViolation::SymlinkEscape {
                                link_path: link_path.as_posix(),
                                target,
                            }
                            .into());
                        }
                        if let Some((parent, _)) = link_path.split_parent_and_name() {
                            self.ensure_no_symlink_ancestors(
                                parent,
                                &known_symlinks,
                                &link_path.as_posix(),
                                &target,
                            )?;
                        }
                        if self.target_touches_symlink(&link_path, &target, &known_symlinks) {
                            return Err(SecurityViolation::SymlinkEscape {
                                link_path: link_path.as_posix(),
                                target,
                            }
                            .into());
                        }
                    }
                    let Some(resolved_link) = self.resolve_overwrite_path(&link_path, None)? else {
                        continue;
                    };
                    if let Some((parent, _)) = resolved_link.split_parent_and_name()
                        && !parent.is_empty()
                    {
                        self.create_dir_tracked(parent)?;
                    }
                    let link_buf = resolved_link.to_path_buf();
                    if self.options.overwrite == OverwritePolicy::Always {
                        let _ = self.root_dir.remove_file(&link_buf);
                    }
                    #[cfg(unix)]
                    {
                        self.root_dir.symlink(&target, &link_buf)?;
                        insert_symlink_path(&mut known_symlinks, &link_buf);
                        let mut tx = self.tx.lock();
                        tx.created_files.push(link_buf);
                        tx.links_created += 1;
                    }
                    #[cfg(not(unix))]
                    {
                        self.tx.lock().warnings.push(ArchiveWarning::new(
                            "SYMLINK_SKIPPED_PLATFORM",
                            Some(resolved_link.as_posix()),
                            "Skipped creating symlink on non-Unix platform",
                        ));
                    }
                }
                PendingLink::Hardlink {
                    link_path,
                    target_path,
                } => {
                    let target_buf = target_path.to_path_buf();
                    if !self.options.allow_unsafe_links {
                        if let Some((parent, _)) = link_path.split_parent_and_name() {
                            self.ensure_no_symlink_ancestors(
                                parent,
                                &known_symlinks,
                                &link_path.as_posix(),
                                &target_path.as_posix(),
                            )?;
                        }
                        if let Some((tparent, _)) = target_path.split_parent_and_name() {
                            self.ensure_no_symlink_ancestors(
                                tparent,
                                &known_symlinks,
                                &link_path.as_posix(),
                                &target_path.as_posix(),
                            )?;
                        }
                        if contains_symlink_path(&known_symlinks, &target_buf) {
                            return Err(SecurityViolation::SymlinkEscape {
                                link_path: link_path.as_posix(),
                                target: target_path.as_posix(),
                            }
                            .into());
                        }
                    }
                    let Ok(target_md) = self.root_dir.symlink_metadata(&target_buf) else {
                        return Err(SecurityViolation::SymlinkEscape {
                            link_path: link_path.as_posix(),
                            target: target_path.as_posix(),
                        }
                        .into());
                    };
                    if !self.options.allow_unsafe_links && target_md.is_symlink() {
                        return Err(SecurityViolation::SymlinkEscape {
                            link_path: link_path.as_posix(),
                            target: target_path.as_posix(),
                        }
                        .into());
                    }
                    let Some(resolved_link) = self.resolve_overwrite_path(&link_path, None)? else {
                        continue;
                    };
                    if let Some((parent, _)) = resolved_link.split_parent_and_name()
                        && !parent.is_empty()
                    {
                        self.create_dir_tracked(parent)?;
                    }
                    let link_buf = resolved_link.to_path_buf();
                    if self.options.overwrite == OverwritePolicy::Always {
                        let _ = self.root_dir.remove_file(&link_buf);
                    }
                    match self
                        .root_dir
                        .hard_link(&target_buf, &self.root_dir, &link_buf)
                    {
                        Ok(()) => {
                            let mut tx = self.tx.lock();
                            tx.created_files.push(link_buf);
                            tx.links_created += 1;
                        }
                        Err(e) if e.kind() == io::ErrorKind::Unsupported => {
                            self.tx.lock().warnings.push(ArchiveWarning::new(
                                "HARDLINK_UNSUPPORTED",
                                Some(resolved_link.as_posix()),
                                e.to_string(),
                            ));
                        }
                        Err(e) => return Err(e.into()),
                    }
                }
            }
        }

        let tx = self.tx.lock();
        Ok(ExtractionReport {
            files_extracted: tx.files_extracted,
            dirs_created: tx.dirs_created,
            links_created: tx.links_created,
            entries_skipped: tx.entries_skipped,
            bytes_written: self.quota_counters.total_written(),
            warnings: tx.warnings.clone(),
        })
    }

    fn rollback(&self) {
        let mut tx = self.tx.lock();
        for tmp in tx.temp_files.drain(..) {
            let _ = self.root_dir.remove_file(tmp);
        }
        for file in tx.created_files.drain(..).rev() {
            let _ = self.root_dir.remove_file(file);
        }
        for dir in tx.created_dirs.drain(..).rev() {
            let _ = self.root_dir.remove_dir(dir);
        }
        tx.pending_links.clear();
    }
}

fn insert_symlink_path(set: &mut HashSet<PathBuf>, path: &Path) {
    set.insert(path.to_path_buf());
    #[cfg(any(target_os = "macos", windows))]
    {
        set.insert(PathBuf::from(path.to_string_lossy().to_lowercase()));
    }
}

fn contains_symlink_path(set: &HashSet<PathBuf>, path: &Path) -> bool {
    #[cfg(any(target_os = "macos", windows))]
    {
        set.contains(path) || set.contains(&PathBuf::from(path.to_string_lossy().to_lowercase()))
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        set.contains(path)
    }
}

fn system_time_to_unix_ns(st: std::time::SystemTime) -> Option<i128> {
    match st.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => i128::try_from(d.as_nanos()).ok(),
        Err(e) => i128::try_from(e.duration().as_nanos())
            .ok()
            .and_then(i128::checked_neg),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::expect_used)]
mod tests {
    use super::*;
    use bytes::Bytes;
    use rsrar_core::{CompressionMethod, EntryKind};

    fn make_entry(path: &str, data: &[u8]) -> ArchiveEntry {
        ArchiveEntry {
            index: 0,
            raw_path: Bytes::copy_from_slice(path.as_bytes()),
            is_utf8_flagged: true,
            kind: EntryKind::File,
            uncompressed_size: data.len() as u64,
            compressed_size: data.len() as u64,
            mtime_unix_ns: None,
            ctime_unix_ns: None,
            unix_mode: Some(0o444), // read-only to test MOTW-before-chmod!
            win_attrs: None,
            checksum: Some(EntryChecksum::Crc32(crc32fast::hash(data))),
            method: CompressionMethod::Store,
            is_encrypted: false,
            solid_block_id: None,
            header_offset: 0,
        }
    }

    #[test]
    fn blocks_two_stage_symlink_escape() {
        let td = tempfile::tempdir().unwrap();
        let sink = CapStdExtractionSink::new(td.path(), ExtractionOptions::default()).unwrap();

        sink.queue_symlink("sub", "..").unwrap();
        let err = sink.finalize_links().unwrap_err();
        assert!(matches!(
            err,
            CoreError::Security(SecurityViolation::SymlinkEscape { .. })
        ));
    }

    #[test]
    fn stamps_taint_before_readonly_and_verifies_crc() {
        let td = tempfile::tempdir().unwrap();
        let opts = ExtractionOptions {
            taint_origin: Some(TaintOrigin::from_remote_url("https://example.com/a.zip")),
            ..Default::default()
        };
        let sink = CapStdExtractionSink::new(td.path(), opts).unwrap();
        let payload = b"hello safe world";
        let entry = make_entry("dir/readme.txt", payload);
        let cancel = CancelToken::new();

        let written = sink
            .write_file(&entry, "dir/readme.txt", &mut &payload[..], &cancel)
            .unwrap();
        assert_eq!(written, payload.len() as u64);
        let report = sink.finalize_links().unwrap();
        assert_eq!(report.files_extracted, 1);

        let extracted = td.path().join("dir/readme.txt");
        assert_eq!(std::fs::read(&extracted).unwrap(), payload);

        #[cfg(target_os = "macos")]
        {
            let q = xattr::get(&extracted, "com.apple.quarantine").unwrap();
            assert!(q.is_some());
        }
    }

    #[test]
    fn rollback_removes_extracted_files() {
        let td = tempfile::tempdir().unwrap();
        let sink = CapStdExtractionSink::new(td.path(), ExtractionOptions::default()).unwrap();
        let payload = b"temp data";
        let entry = make_entry("a/b/c.bin", payload);
        let cancel = CancelToken::new();
        sink.write_file(&entry, "a/b/c.bin", &mut &payload[..], &cancel)
            .unwrap();
        assert!(td.path().join("a/b/c.bin").exists());
        sink.rollback();
        assert!(!td.path().join("a/b/c.bin").exists());
    }

    #[test]
    fn overwrite_newer_skips_older_and_replaces_with_newer() {
        let td = tempfile::tempdir().unwrap();
        let target = td.path().join("doc.txt");
        std::fs::write(&target, b"existing").unwrap();
        let existing_ns =
            system_time_to_unix_ns(target.metadata().unwrap().modified().unwrap()).unwrap();

        let opts = ExtractionOptions {
            overwrite: OverwritePolicy::Newer,
            ..Default::default()
        };
        let sink = CapStdExtractionSink::new(td.path(), opts).unwrap();
        let cancel = CancelToken::new();

        let mut older_entry = make_entry("doc.txt", b"older");
        older_entry.mtime_unix_ns = Some(existing_ns - 60_000_000_000);
        let written_old = sink
            .write_file(&older_entry, "doc.txt", &mut &b"older"[..], &cancel)
            .unwrap();
        assert_eq!(written_old, 0);
        assert_eq!(std::fs::read(&target).unwrap(), b"existing");

        let mut newer_entry = make_entry("doc.txt", b"newer");
        newer_entry.mtime_unix_ns = Some(existing_ns + 60_000_000_000);
        let written_new = sink
            .write_file(&newer_entry, "doc.txt", &mut &b"newer"[..], &cancel)
            .unwrap();
        assert_eq!(written_new, 5);
        assert_eq!(std::fs::read(&target).unwrap(), b"newer");
    }

    #[cfg(unix)]
    #[test]
    fn blocks_chained_symlink_escape_vectors() {
        // Vector 1: `a/b -> ..` then `a/b/escape -> ../..`
        let td1 = tempfile::tempdir().unwrap();
        let sink1 = CapStdExtractionSink::new(td1.path(), ExtractionOptions::default()).unwrap();
        sink1.queue_symlink("a/b", "..").unwrap();
        sink1.queue_symlink("a/b/escape", "../..").unwrap();
        let err1 = sink1.finalize_links().unwrap_err();
        assert!(matches!(
            err1,
            CoreError::Security(SecurityViolation::SymlinkEscape { .. })
        ));

        // Vector 2: `a/b -> ..` then `a/escape -> b/..`
        let td2 = tempfile::tempdir().unwrap();
        let sink2 = CapStdExtractionSink::new(td2.path(), ExtractionOptions::default()).unwrap();
        sink2.queue_symlink("a/b", "..").unwrap();
        sink2.queue_symlink("a/escape", "b/..").unwrap();
        let err2 = sink2.finalize_links().unwrap_err();
        assert!(matches!(
            err2,
            CoreError::Security(SecurityViolation::SymlinkEscape { .. })
        ));

        // Vector 3 (reverse order): `a/b/escape -> c/../../etc/passwd` BEFORE `a/b/c -> ../..`
        let td3 = tempfile::tempdir().unwrap();
        let sink3 = CapStdExtractionSink::new(td3.path(), ExtractionOptions::default()).unwrap();
        sink3
            .queue_symlink("a/b/escape", "c/../../etc/passwd")
            .unwrap();
        sink3.queue_symlink("a/b/c", "../..").unwrap();
        let err3 = sink3.finalize_links().unwrap_err();
        assert!(matches!(
            err3,
            CoreError::Security(SecurityViolation::SymlinkEscape { .. })
        ));
    }

    #[test]
    fn write_file_preserves_original_io_error_kind() {
        struct FailingReader;
        impl Read for FailingReader {
            fn read(&mut self, _buf: &mut [u8]) -> io::Result<usize> {
                Err(io::Error::new(
                    io::ErrorKind::BrokenPipe,
                    "synthetic disk/stream error",
                ))
            }
        }

        let td = tempfile::tempdir().unwrap();
        let sink = CapStdExtractionSink::new(td.path(), ExtractionOptions::default()).unwrap();
        let entry = make_entry("fail.bin", b"");
        let err = sink
            .write_file(&entry, "fail.bin", &mut FailingReader, &CancelToken::new())
            .unwrap_err();
        let CoreError::Io(io_err) = err else {
            unreachable!("expected CoreError::Io(BrokenPipe), got {err:?}");
        };
        assert_eq!(io_err.kind(), io::ErrorKind::BrokenPipe);
        assert!(io_err.to_string().contains("synthetic disk/stream error"));
    }

    #[test]
    fn junk_path_traversal_is_rejected() {
        let td = tempfile::tempdir().unwrap();
        let sink = CapStdExtractionSink::new(td.path(), ExtractionOptions::default()).unwrap();
        let payload = b"evil";
        let entry = make_entry("__MACOSX/../../etc/passwd", payload);
        let err = sink
            .write_file(
                &entry,
                "__MACOSX/../../etc/passwd",
                &mut &payload[..],
                &CancelToken::new(),
            )
            .unwrap_err();
        assert!(matches!(
            err,
            CoreError::Security(SecurityViolation::PathTraversal { .. })
        ));
    }

    #[test]
    fn quota_guard_preserves_security_error() {
        let td = tempfile::tempdir().unwrap();
        let opts = ExtractionOptions {
            quota: QuotaConfig {
                max_total_bytes: Some(4),
                ..Default::default()
            },
            ..Default::default()
        };
        let sink = CapStdExtractionSink::new(td.path(), opts).unwrap();
        let payload = b"0123456789";
        let entry = make_entry("big.bin", payload);
        let err = sink
            .write_file(&entry, "big.bin", &mut &payload[..], &CancelToken::new())
            .unwrap_err();
        assert!(matches!(
            err,
            CoreError::Security(SecurityViolation::WriteQuotaExceeded { .. })
        ));
    }
}
