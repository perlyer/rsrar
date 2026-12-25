//! ISO 9660 & UDF (`isomage`) read-only archive driver.

use std::io::Write;
use std::sync::Arc;

use crate::stream_drivers::BackendReadSeek;
use crate::tar_driver::copy_limited;
use bytes::Bytes;
use rsrar_core::{
    ArchiveEntry, ArchiveFormatId, ArchiveFormatInfo, ArchiveReader, ArchiveSummary, CancelToken,
    CompressionMethod, CoreError, EntryKind, ExtractionReport, OperationPhase, ProgressSink,
    SafeEntrySink, StorageBackend,
};

/// Read-Only ISO 9660 / UDF reader working over any positional [`StorageBackend`] (including HTTP Range!).
pub struct IsoArchiveReader {
    backend: Arc<dyn StorageBackend>,
    hint: String,
    format: ArchiveFormatId,
}

impl std::fmt::Debug for IsoArchiveReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IsoArchiveReader")
            .field("format", &self.format)
            .field("hint", &self.hint)
            .finish_non_exhaustive()
    }
}

impl IsoArchiveReader {
    pub fn new(
        backend: Arc<dyn StorageBackend>,
        hint: Option<&str>,
        format: ArchiveFormatId,
    ) -> Self {
        Self {
            backend,
            hint: hint.unwrap_or("image.iso").to_owned(),
            format,
        }
    }

    fn collect_nodes(&self) -> Result<Vec<(String, isomage::tree::TreeNode)>, CoreError> {
        let mut cursor = BackendReadSeek::new(Arc::clone(&self.backend));
        let root = isomage::detect_and_parse_filesystem(&mut cursor, &self.hint)
            .map_err(|e| CoreError::CorruptData(format!("ISO/UDF parse error: {e}")))?;
        let mut out = Vec::new();
        walk_iso_tree(&root, "", &mut out);
        Ok(out)
    }
}

fn walk_iso_tree(
    node: &isomage::tree::TreeNode,
    prefix: &str,
    out: &mut Vec<(String, isomage::tree::TreeNode)>,
) {
    for child in &node.children {
        let path = if prefix.is_empty() {
            child.name.clone()
        } else {
            format!("{prefix}/{}", child.name)
        };
        out.push((path.clone(), child.clone()));
        if child.is_directory {
            walk_iso_tree(child, &path, out);
        }
    }
}

impl ArchiveReader for IsoArchiveReader {
    fn format_info(&self) -> ArchiveFormatInfo {
        ArchiveFormatInfo {
            format: self.format,
            is_solid: false,
            is_encrypted_headers: false,
            has_encrypted_entries: false,
            is_multivolume: false,
            dictionary_size: None,
            comment: None,
            volume_count: 1,
            codecs: vec![CompressionMethod::Store],
        }
    }

    fn scan_entries(
        &self,
        sink: &mut dyn FnMut(ArchiveEntry) -> Result<(), CoreError>,
        cancel: &CancelToken,
    ) -> Result<ArchiveSummary, CoreError> {
        let nodes = self.collect_nodes()?;
        let mut summary = ArchiveSummary::default();
        for (i, (path, node)) in nodes.iter().enumerate() {
            cancel.check_or_wait()?;
            let kind = if node.is_directory {
                summary.dir_count = summary.dir_count.saturating_add(1);
                EntryKind::Directory
            } else {
                summary.file_count = summary.file_count.saturating_add(1);
                EntryKind::File
            };
            summary.total_uncompressed = summary.total_uncompressed.saturating_add(node.size);
            summary.total_compressed = summary.total_compressed.saturating_add(node.size);
            summary.total_entries = summary.total_entries.saturating_add(1);
            sink(ArchiveEntry {
                index: u32::try_from(i).unwrap_or(u32::MAX),
                raw_path: Bytes::copy_from_slice(path.as_bytes()),
                is_utf8_flagged: true,
                kind,
                uncompressed_size: node.size,
                compressed_size: node.size,
                mtime_unix_ns: None,
                ctime_unix_ns: None,
                unix_mode: None,
                win_attrs: None,
                checksum: None,
                method: CompressionMethod::Store,
                is_encrypted: false,
                solid_block_id: None,
                header_offset: 0,
            })?;
        }
        Ok(summary)
    }

    fn extract_entries(
        &self,
        indices: &[u32],
        extractor: &dyn SafeEntrySink,
        progress: &dyn ProgressSink,
        cancel: &CancelToken,
    ) -> Result<ExtractionReport, CoreError> {
        progress.on_phase_change(OperationPhase::Extracting);
        let nodes = self.collect_nodes()?;
        let mut cursor = BackendReadSeek::new(Arc::clone(&self.backend));
        for (i, (path, node)) in nodes.iter().enumerate() {
            cancel.check_or_wait()?;
            let idx = u32::try_from(i).unwrap_or(u32::MAX);
            if !indices.is_empty() && !indices.contains(&idx) {
                continue;
            }
            if node.is_directory {
                extractor.create_dir(path)?;
            } else {
                let mut buf = Vec::new();
                isomage::cat_node(&mut cursor, node, &mut buf)
                    .map_err(|e| CoreError::CorruptData(format!("ISO read error: {e}")))?;
                let meta = ArchiveEntry {
                    index: idx,
                    raw_path: Bytes::copy_from_slice(path.as_bytes()),
                    is_utf8_flagged: true,
                    kind: EntryKind::File,
                    uncompressed_size: node.size,
                    compressed_size: node.size,
                    mtime_unix_ns: None,
                    ctime_unix_ns: None,
                    unix_mode: None,
                    win_attrs: None,
                    checksum: None,
                    method: CompressionMethod::Store,
                    is_encrypted: false,
                    solid_block_id: None,
                    header_offset: 0,
                };
                progress.on_entry_start(idx, path, node.size);
                let written = extractor.write_file(&meta, path, &mut &buf[..], cancel)?;
                progress.on_bytes_processed(written, written);
            }
        }
        extractor.finalize_links()
    }

    fn read_entry_stream(
        &self,
        index: u32,
        writer: &mut dyn Write,
        max_bytes: Option<u64>,
        cancel: &CancelToken,
    ) -> Result<u64, CoreError> {
        cancel.check_or_wait()?;
        let nodes = self.collect_nodes()?;
        let (_, node) = nodes
            .get(index as usize)
            .ok_or_else(|| CoreError::NotFound(format!("ISO entry {index}")))?;
        let mut cursor = BackendReadSeek::new(Arc::clone(&self.backend));
        let mut buf = Vec::new();
        isomage::cat_node(&mut cursor, node, &mut buf)
            .map_err(|e| CoreError::CorruptData(format!("ISO read error: {e}")))?;
        copy_limited(&mut &buf[..], writer, max_bytes, cancel)
    }
}
