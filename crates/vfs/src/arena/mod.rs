//! Flat 48-byte-per-node SoA archive index arena supporting 2M+ entries (ADR 0002).

use std::collections::HashMap;

mod query;
pub use query::{BreadcrumbNode, FilterMode, FolderTreeNode, SortField, SortSpec};
use rsrar_core::{ArchiveEntry, EntryKind};

use crate::encoding::{EncodingId, decode_name};

/// Sentinel index meaning "no parent / no child / no sibling".
pub const NONE_NODE: u32 = u32::MAX;

/// Entry node flag: directory.
pub const FLAG_DIR: u16 = 1 << 0;
/// Entry node flag: symbolic link.
pub const FLAG_SYMLINK: u16 = 1 << 1;
/// Entry node flag: encrypted payload or header.
pub const FLAG_ENCRYPTED: u16 = 1 << 2;
/// Entry node flag: belongs to a solid compression block.
pub const FLAG_SOLID: u16 = 1 << 3;
/// Entry node flag: archive explicitly flagged UTF-8.
pub const FLAG_UTF8: u16 = 1 << 4;
/// Entry node flag: virtual directory synthesized for missing parent entries.
pub const FLAG_SYNTHETIC: u16 = 1 << 5;

/// Compact 48-byte node record stored contiguously inside [`ArchiveIndex`].
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NodeRecord {
    pub parent_idx: u32,
    pub first_child: u32,
    pub next_sibling: u32,
    pub name_offset: u32,
    pub name_len: u16,
    pub flags: u16,
    pub crc32: u32,
    pub uncompressed_size: u64,
    pub compressed_size: u64,
    pub mtime_unix: i64,
}

const _: () = assert!(std::mem::size_of::<NodeRecord>() == 48);

/// Structure-of-Arrays archive tree living exclusively in Rust memory.
///
/// For 2,000,000 files, `nodes` takes ~96 MiB and `names_arena` takes ~45–56 MiB (~145 MiB total,
/// `0 bytes` on the JS heap).
#[derive(Debug)]
pub struct ArchiveIndex {
    pub nodes: Vec<NodeRecord>,
    pub entry_indices: Vec<u32>,
    pub method_codes: Vec<u16>,
    pub mode_shorts: Vec<u16>,
    pub ctime_unix: Vec<i64>,
    pub dir_child_counts: HashMap<u32, u32>,
    pub names_arena: Vec<u8>,
    /// Last-inserted child per parent for O(1) sibling append.
    last_child: Vec<u32>,
    /// Lookup `(parent_id, dir_name_bytes) -> node_id` during construction.
    dir_lookup: HashMap<(u32, Vec<u8>), u32>,
    pub active_encoding: EncodingId,
}

impl Default for ArchiveIndex {
    fn default() -> Self {
        Self::new()
    }
}

impl ArchiveIndex {
    /// Creates an empty index with a synthetic root directory at node ID `0`.
    pub fn new() -> Self {
        Self::with_capacity(64)
    }

    /// Creates an index pre-allocated for approximately `estimated_entries` items.
    pub fn with_capacity(estimated_entries: usize) -> Self {
        let mut idx = Self {
            nodes: Vec::with_capacity(estimated_entries.saturating_add(1)),
            entry_indices: Vec::with_capacity(estimated_entries.saturating_add(1)),
            method_codes: Vec::with_capacity(estimated_entries.saturating_add(1)),
            mode_shorts: Vec::with_capacity(estimated_entries.saturating_add(1)),
            ctime_unix: Vec::with_capacity(estimated_entries.saturating_add(1)),
            dir_child_counts: HashMap::new(),
            names_arena: Vec::with_capacity(estimated_entries.saturating_mul(24)),
            last_child: Vec::with_capacity(estimated_entries.saturating_add(1)),
            dir_lookup: HashMap::new(),
            active_encoding: EncodingId::Utf8,
        };
        // Root node 0
        idx.nodes.push(NodeRecord {
            parent_idx: NONE_NODE,
            first_child: NONE_NODE,
            next_sibling: NONE_NODE,
            name_offset: 0,
            name_len: 0,
            flags: FLAG_DIR | FLAG_UTF8 | FLAG_SYNTHETIC,
            crc32: 0,
            uncompressed_size: 0,
            compressed_size: 0,
            mtime_unix: 0,
        });
        idx.entry_indices.push(NONE_NODE);
        idx.method_codes.push(0);
        idx.mode_shorts.push(0o755);
        idx.ctime_unix.push(0);
        idx.last_child.push(NONE_NODE);
        idx
    }

    /// Returns total node count (including synthetic root `0`).
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Approximate heap memory footprint in bytes.
    pub fn approx_memory_bytes(&self) -> usize {
        self.nodes.len() * std::mem::size_of::<NodeRecord>()
            + self.entry_indices.len() * 4
            + self.method_codes.len() * 2
            + self.mode_shorts.len() * 2
            + self.ctime_unix.len() * 8
            + self.dir_child_counts.len() * std::mem::size_of::<(u32, u32)>()
            + self.names_arena.len()
            + self.last_child.len() * 4
    }

    /// Inserts a scanned [`ArchiveEntry`] into the tree, synthesizing missing parent directories.
    pub fn insert_entry(&mut self, entry: &ArchiveEntry) {
        let mut raw_segs: Vec<&[u8]> = split_archive_path_segments(&entry.raw_path);
        if raw_segs.is_empty() {
            return;
        }
        let Some(leaf_name) = raw_segs.pop() else {
            return;
        };
        let mut parent = 0u32;
        for seg in raw_segs {
            parent = self.ensure_dir(parent, seg);
        }

        let is_dir = matches!(entry.kind, EntryKind::Directory);
        let ctime = entry
            .ctime_unix_ns
            .and_then(|ns| i64::try_from(ns / 1_000_000_000).ok())
            .unwrap_or(0);
        if is_dir {
            let id = self.ensure_dir(parent, leaf_name);
            if let Some(node) = self.nodes.get_mut(id as usize) {
                node.flags &= !FLAG_SYNTHETIC;
                if entry.is_utf8_flagged {
                    node.flags |= FLAG_UTF8;
                }
                if entry.is_encrypted {
                    node.flags |= FLAG_ENCRYPTED;
                }
                if let Some(ns) = entry.mtime_unix_ns {
                    node.mtime_unix = i64::try_from(ns / 1_000_000_000).unwrap_or(0);
                }
            }
            if ctime != 0
                && let Some(slot) = self.ctime_unix.get_mut(id as usize)
            {
                *slot = ctime;
            }
            if let Some(m) = entry.unix_mode
                && let Some(slot) = self.mode_shorts.get_mut(id as usize)
            {
                *slot = u16::try_from(m & 0xFFFF).unwrap_or(0o755);
            } else if let Some(wa) = entry.win_attrs
                && (wa & 0x01) != 0
                && let Some(slot) = self.mode_shorts.get_mut(id as usize)
            {
                *slot = 0o555;
            }
            if let Some(slot) = self.entry_indices.get_mut(id as usize) {
                *slot = entry.index;
            }
            return;
        }

        let mut flags = 0u16;
        if matches!(entry.kind, EntryKind::Symlink { .. }) {
            flags |= FLAG_SYMLINK;
        }
        if entry.is_encrypted {
            flags |= FLAG_ENCRYPTED;
        }
        if entry.solid_block_id.is_some() {
            flags |= FLAG_SOLID;
        }
        if entry.is_utf8_flagged {
            flags |= FLAG_UTF8;
        }
        let mtime = entry
            .mtime_unix_ns
            .and_then(|ns| i64::try_from(ns / 1_000_000_000).ok())
            .unwrap_or(0);
        let crc32 = entry
            .checksum
            .map_or(0, rsrar_core::EntryChecksum::crc32_or_prefix);
        let default_mode = if matches!(entry.kind, EntryKind::Symlink { .. }) {
            0o777
        } else if entry.win_attrs.is_some_and(|w| (w & 0x01) != 0) {
            0o444
        } else {
            0o644
        };
        let mode_short = entry
            .unix_mode
            .filter(|&m| (m & 0o777) != 0)
            .map_or(default_mode, |m| {
                u16::try_from(m & 0xFFFF).unwrap_or(default_mode)
            });
        let _ = self.append_node(
            parent,
            leaf_name,
            NodeRecord {
                parent_idx: parent,
                first_child: NONE_NODE,
                next_sibling: NONE_NODE,
                name_offset: 0,
                name_len: 0,
                flags,
                crc32,
                uncompressed_size: entry.uncompressed_size,
                compressed_size: entry.compressed_size,
                mtime_unix: mtime,
            },
            entry.index,
            entry.method as u16,
            mode_short,
            ctime,
        );
    }

    fn ensure_dir(&mut self, parent: u32, seg: &[u8]) -> u32 {
        let key = (parent, seg.to_vec());
        if let Some(&existing) = self.dir_lookup.get(&key) {
            return existing;
        }
        let id = self.append_node(
            parent,
            seg,
            NodeRecord {
                parent_idx: parent,
                first_child: NONE_NODE,
                next_sibling: NONE_NODE,
                name_offset: 0,
                name_len: 0,
                flags: FLAG_DIR | FLAG_SYNTHETIC,
                crc32: 0,
                uncompressed_size: 0,
                compressed_size: 0,
                mtime_unix: 0,
            },
            NONE_NODE,
            0,
            0o755,
            0,
        );
        self.dir_lookup.insert(key, id);
        id
    }

    fn append_node(
        &mut self,
        parent: u32,
        raw_name: &[u8],
        mut node: NodeRecord,
        entry_idx: u32,
        method: u16,
        mode: u16,
        ctime: i64,
    ) -> u32 {
        let name_offset = u32::try_from(self.names_arena.len()).unwrap_or(u32::MAX);
        let name_len = u16::try_from(raw_name.len().min(usize::from(u16::MAX))).unwrap_or(u16::MAX);
        if let Some(slice) = raw_name.get(..usize::from(name_len)) {
            self.names_arena.extend_from_slice(slice);
        }
        node.name_offset = name_offset;
        node.name_len = name_len;
        node.parent_idx = parent;

        let new_id = u32::try_from(self.nodes.len()).unwrap_or(u32::MAX);
        self.nodes.push(node);
        self.entry_indices.push(entry_idx);
        self.method_codes.push(method);
        self.mode_shorts.push(mode);
        self.ctime_unix.push(ctime);
        self.last_child.push(NONE_NODE);

        let p_usize = parent as usize;
        if let Some(&prev_last) = self.last_child.get(p_usize) {
            if prev_last == NONE_NODE {
                if let Some(pnode) = self.nodes.get_mut(p_usize) {
                    pnode.first_child = new_id;
                }
            } else if let Some(prev_node) = self.nodes.get_mut(prev_last as usize) {
                prev_node.next_sibling = new_id;
            }
            if let Some(slot) = self.last_child.get_mut(p_usize) {
                *slot = new_id;
            }
        }
        new_id
    }

    /// Generates a synthetic flat/nested archive index for stress tests and Criterion benchmarks.
    pub fn generate_synthetic(count: usize) -> Self {
        let mut idx = Self::with_capacity(count);
        let folders = [
            "src", "assets", "docs", "tests", "vendor", "dist", "config", "bin",
        ];
        let mut dir_ids = Vec::with_capacity(folders.len());
        for f in folders {
            dir_ids.push(idx.ensure_dir(0, f.as_bytes()));
        }
        for i in 0..count {
            let parent = dir_ids.get(i % dir_ids.len()).copied().unwrap_or(0);
            let name = format!("file_{i:07}.rs");
            let size = u64::from(u32::try_from((i % 65_536) + 128).unwrap_or(1024));
            let _ = idx.append_node(
                parent,
                name.as_bytes(),
                NodeRecord {
                    parent_idx: parent,
                    first_child: NONE_NODE,
                    next_sibling: NONE_NODE,
                    name_offset: 0,
                    name_len: 0,
                    flags: FLAG_UTF8,
                    crc32: u32::try_from(i).unwrap_or(0).wrapping_mul(2_654_435_761),
                    uncompressed_size: size,
                    compressed_size: size / 2,
                    mtime_unix: 1_766_654_000,
                },
                u32::try_from(i).unwrap_or(0),
                6,
                0o644,
                1_766_654_000,
            );
        }
        idx.finalize();
        idx
    }

    /// Releases construction-time lookup tables and aggregates folder sizes, child counts, and timestamps.
    pub fn finalize(&mut self) {
        self.dir_lookup.clear();
        self.dir_lookup.shrink_to_fit();
        self.last_child.clear();
        self.last_child.shrink_to_fit();
        self.dir_child_counts.clear();

        // Reset directory totals so repeated calls to `finalize()` are idempotent.
        for node in &mut self.nodes {
            if (node.flags & FLAG_DIR) != 0 {
                node.uncompressed_size = 0;
                node.compressed_size = 0;
            }
        }

        // `ensure_dir` always allocates parents before children, so reverse order is strictly bottom-up.
        for id in (1..self.nodes.len()).rev() {
            let (parent, child_uncomp, child_comp, child_mtime) = match self.nodes.get(id) {
                Some(n) => (
                    n.parent_idx,
                    n.uncompressed_size,
                    n.compressed_size,
                    n.mtime_unix,
                ),
                None => continue,
            };
            if parent == NONE_NODE {
                continue;
            }
            let child_ctime = self.ctime_unix.get(id).copied().unwrap_or(0);
            *self.dir_child_counts.entry(parent).or_insert(0) += 1;
            if let Some(pnode) = self.nodes.get_mut(parent as usize) {
                pnode.uncompressed_size = pnode.uncompressed_size.saturating_add(child_uncomp);
                pnode.compressed_size = pnode.compressed_size.saturating_add(child_comp);
                let is_synthetic = (pnode.flags & FLAG_SYNTHETIC) != 0;
                if child_mtime > 0
                    && (pnode.mtime_unix == 0 || (is_synthetic && child_mtime > pnode.mtime_unix))
                {
                    pnode.mtime_unix = child_mtime;
                }
                if child_ctime > 0
                    && let Some(pct) = self.ctime_unix.get_mut(parent as usize)
                    && (*pct == 0 || (is_synthetic && child_ctime < *pct))
                {
                    *pct = child_ctime;
                }
            }
        }
    }

    /// Returns the raw undecoded byte slice for node `node_id`.
    pub fn raw_name(&self, node_id: u32) -> &[u8] {
        let Some(node) = self.nodes.get(node_id as usize) else {
            return &[];
        };
        let start = node.name_offset as usize;
        let end = start.saturating_add(usize::from(node.name_len));
        self.names_arena.get(start..end).unwrap_or(&[])
    }

    /// Decodes a node's display name using the active encoding (zero disk I/O!).
    pub fn decoded_name(&self, node_id: u32) -> String {
        let raw = self.raw_name(node_id);
        let has_non_ascii = raw.iter().any(|&b| b >= 0x80);
        if self.active_encoding != EncodingId::Utf8 && has_non_ascii {
            return decode_name(raw, self.active_encoding);
        }
        let is_utf8 = self
            .nodes
            .get(node_id as usize)
            .is_some_and(|n| (n.flags & FLAG_UTF8) != 0);
        if is_utf8 {
            String::from_utf8_lossy(raw).into_owned()
        } else {
            decode_name(raw, self.active_encoding)
        }
    }

    /// Reconstructs the full POSIX path of `node_id` by walking `parent_idx`.
    pub fn full_path(&self, node_id: u32) -> String {
        let mut parts = Vec::new();
        let mut cur = node_id;
        let mut guard = 0usize;
        while cur != 0 && cur != NONE_NODE && guard < 256 {
            parts.push(self.decoded_name(cur));
            cur = self
                .nodes
                .get(cur as usize)
                .map_or(NONE_NODE, |n| n.parent_idx);
            guard += 1;
        }
        parts.reverse();
        parts.join("/")
    }

    /// Returns the first non-ASCII raw name slice for encoding detection / live preview.
    pub fn sample_non_ascii_names(&self, max_samples: usize) -> Vec<&[u8]> {
        let mut out = Vec::new();
        for i in 1..self.nodes.len() {
            if out.len() >= max_samples {
                break;
            }
            let raw = self.raw_name(u32::try_from(i).unwrap_or(0));
            if raw.iter().any(|&b| b >= 0x80) {
                out.push(raw);
            }
        }
        out
    }

    /// Collects direct children of `dir_node`.
    pub fn direct_children(&self, dir_node: u32) -> Vec<u32> {
        let mut out = Vec::new();
        let mut cur = self
            .nodes
            .get(dir_node as usize)
            .map_or(NONE_NODE, |n| n.first_child);
        while cur != NONE_NODE {
            out.push(cur);
            cur = self
                .nodes
                .get(cur as usize)
                .map_or(NONE_NODE, |n| n.next_sibling);
        }
        out
    }

    /// Expands `roots` recursively to include every descendant VFS node ID (deduplicated).
    pub fn collect_subtree_nodes(&self, roots: &[u32]) -> Vec<u32> {
        let mut out = Vec::new();
        let mut visited = std::collections::HashSet::new();
        let mut stack: Vec<u32> = roots.iter().rev().copied().collect();
        while let Some(nid) = stack.pop() {
            if nid == 0 || nid == NONE_NODE || !visited.insert(nid) {
                continue;
            }
            let Some(node) = self.nodes.get(nid as usize) else {
                continue;
            };
            out.push(nid);
            let mut children = Vec::new();
            let mut cur = node.first_child;
            while cur != NONE_NODE {
                children.push(cur);
                cur = self
                    .nodes
                    .get(cur as usize)
                    .map_or(NONE_NODE, |n| n.next_sibling);
            }
            for child in children.into_iter().rev() {
                stack.push(child);
            }
        }
        out
    }

    /// Resolves `roots` recursively into concrete archive `entry_indices` (sorted & deduplicated).
    ///
    /// Synthetic parent directories (`entry_idx == NONE_NODE`) automatically expand to all
    /// concrete file and directory entries inside their subtree.
    pub fn collect_entry_indices_recursive(&self, roots: &[u32]) -> Vec<u32> {
        let mut indices: Vec<u32> = self
            .collect_subtree_nodes(roots)
            .into_iter()
            .filter_map(|nid| self.entry_indices.get(nid as usize).copied())
            .filter(|&idx| idx != NONE_NODE)
            .collect();
        indices.sort_unstable();
        indices.dedup();
        indices
    }
}

/// Splits raw archive path bytes into path segments without breaking Shift-JIS / GBK trail `0x5C`.
fn split_archive_path_segments(raw: &[u8]) -> Vec<&[u8]> {
    let maybe_dbcs = std::str::from_utf8(raw).is_err();
    let mut segs = Vec::new();
    let mut start = 0usize;
    let mut i = 0usize;
    while i < raw.len() {
        let b = raw.get(i).copied().unwrap_or(0);
        if maybe_dbcs && matches!(b, 0x81..=0xFE) && raw.get(i + 1) == Some(&b'\\') {
            i += 2;
            continue;
        }
        if b == b'/' || b == b'\\' {
            if let Some(seg) = raw.get(start..i)
                && !seg.is_empty()
                && seg != b"."
            {
                segs.push(seg);
            }
            start = i + 1;
        }
        i += 1;
    }
    if let Some(seg) = raw.get(start..)
        && !seg.is_empty()
        && seg != b"."
    {
        segs.push(seg);
    }
    segs
}
