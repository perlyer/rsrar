//! Parallel sorting, fuzzy/glob/regex filtering, breadcrumbs, and folder tree extraction.

use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;
use globset::GlobBuilder;
use rayon::prelude::*;
use regex::Regex;

use super::{ArchiveIndex, FLAG_DIR, NONE_NODE};

/// Sort column for directory and search views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SortField {
    #[default]
    Name,
    Kind,
    Size,
    Compressed,
    Ratio,
    Modified,
    Created,
    Attrs,
    Crc32,
    Method,
}

/// Sort specification passed from GUI or CLI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct SortSpec {
    pub field: SortField,
    pub ascending: bool,
}

/// Filter mode for instant parallel filtering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FilterMode {
    None,
    Fuzzy(String),
    Glob(String),
    Regex(String),
}

/// Summary of a folder node for the sidebar tree view.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FolderTreeNode {
    pub node_id: u32,
    pub parent_id: Option<u32>,
    pub name: String,
    pub has_children: bool,
}

/// Clickable path segment returned by [`ArchiveIndex::breadcrumbs`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BreadcrumbNode {
    pub node_id: u32,
    pub name: String,
}

impl ArchiveIndex {
    /// Returns ancestor chain from root (`0`) down to `dir_node` (inclusive).
    pub fn breadcrumbs(&self, dir_node: u32) -> Vec<BreadcrumbNode> {
        let mut chain = Vec::new();
        let mut cur = dir_node;
        let mut guard = 0usize;
        while let Some(node) = self.nodes.get(cur as usize) {
            if cur == NONE_NODE || guard >= 1024 {
                break;
            }
            chain.push(BreadcrumbNode {
                node_id: cur,
                name: if cur == 0 {
                    "/".to_owned()
                } else {
                    self.decoded_name(cur)
                },
            });
            if cur == 0 {
                break;
            }
            cur = node.parent_idx;
            guard += 1;
        }
        chain.reverse();
        chain
    }

    pub fn query_view(&self, dir_node: u32, filter: &FilterMode, sort: SortSpec) -> Vec<u32> {
        let mut candidates: Vec<u32> = match filter {
            FilterMode::None => self.direct_children(dir_node),
            FilterMode::Fuzzy(q) if q.trim().is_empty() => self.direct_children(dir_node),
            FilterMode::Glob(pat) if pat.trim().is_empty() => self.direct_children(dir_node),
            FilterMode::Regex(pat) if pat.trim().is_empty() => self.direct_children(dir_node),
            FilterMode::Fuzzy(q) => self.filter_fuzzy_parallel(q),
            FilterMode::Glob(pat) => self.filter_glob_parallel(pat),
            FilterMode::Regex(pat) => self.filter_regex_parallel(pat),
        };

        self.sort_nodes_parallel(&mut candidates, sort);
        candidates
    }

    /// Parallel fuzzy/substring filter over all nodes using `rayon` + `fuzzy-matcher` (`MIT`).
    pub fn filter_fuzzy_parallel(&self, query: &str) -> Vec<u32> {
        let q_bytes = query.as_bytes();
        let q_is_ascii = query.is_ascii();
        let matcher = SkimMatcherV2::default();
        let count = self.nodes.len();
        (1..count)
            .into_par_iter()
            .filter_map(|i| {
                let id = u32::try_from(i).ok()?;
                let raw = self.raw_name(id);
                if raw.is_ascii() && q_is_ascii {
                    // Zero-alloc ASCII subsequence check skips heavy fuzzy DP on guaranteed misses.
                    if !is_subseq_ignore_ascii_case(raw, q_bytes) {
                        return None;
                    }
                    let ascii = std::str::from_utf8(raw).ok()?;
                    matcher.fuzzy_match(ascii, query).map(|_| id)
                } else {
                    let dec = self.decoded_name(id);
                    matcher.fuzzy_match(&dec, query).map(|_| id)
                }
            })
            .collect()
    }

    /// Parallel glob filter across all entries (matches full path if pattern contains `/`).
    pub fn filter_glob_parallel(&self, pattern: &str) -> Vec<u32> {
        let match_full = pattern.contains('/') || pattern.contains('\\');
        let Ok(glob) = GlobBuilder::new(pattern).case_insensitive(true).build() else {
            return Vec::new();
        };
        let matcher = glob.compile_matcher();
        (1..self.nodes.len())
            .into_par_iter()
            .filter_map(|i| {
                let id = u32::try_from(i).ok()?;
                let target = if match_full {
                    self.full_path(id)
                } else {
                    self.decoded_name(id)
                };
                matcher.is_match(&target).then_some(id)
            })
            .collect()
    }

    /// Parallel regex filter across all entries (matches full path if pattern contains `/`).
    pub fn filter_regex_parallel(&self, pattern: &str) -> Vec<u32> {
        let match_full = pattern.contains('/');
        let Ok(re) = Regex::new(pattern) else {
            return Vec::new();
        };
        (1..self.nodes.len())
            .into_par_iter()
            .filter_map(|i| {
                let id = u32::try_from(i).ok()?;
                let target = if match_full {
                    self.full_path(id)
                } else {
                    self.decoded_name(id)
                };
                re.is_match(&target).then_some(id)
            })
            .collect()
    }

    /// Parallel sort with directories grouped first and filename as deterministic secondary key.
    pub fn sort_nodes_parallel(&self, ids: &mut [u32], sort: SortSpec) {
        ids.par_sort_unstable_by(|&a, &b| {
            let Some(na) = self.nodes.get(a as usize) else {
                return std::cmp::Ordering::Equal;
            };
            let Some(nb) = self.nodes.get(b as usize) else {
                return std::cmp::Ordering::Equal;
            };
            let dir_a = (na.flags & FLAG_DIR) != 0;
            let dir_b = (nb.flags & FLAG_DIR) != 0;
            if dir_a != dir_b {
                return dir_b.cmp(&dir_a);
            }
            let primary = match sort.field {
                SortField::Name => {
                    let ra = self.raw_name(a);
                    let rb = self.raw_name(b);
                    if ra.is_ascii() && rb.is_ascii() {
                        cmp_ascii_ci(ra, rb)
                    } else {
                        self.decoded_name(a)
                            .to_lowercase()
                            .cmp(&self.decoded_name(b).to_lowercase())
                    }
                }
                SortField::Kind => cmp_ascii_ci(ext_of(self.raw_name(a)), ext_of(self.raw_name(b))),
                SortField::Size => na.uncompressed_size.cmp(&nb.uncompressed_size),
                SortField::Compressed => na.compressed_size.cmp(&nb.compressed_size),
                SortField::Ratio => {
                    let ra = ratio_bp(na.compressed_size, na.uncompressed_size);
                    let rb = ratio_bp(nb.compressed_size, nb.uncompressed_size);
                    ra.cmp(&rb)
                }
                SortField::Modified => na.mtime_unix.cmp(&nb.mtime_unix),
                SortField::Created => {
                    let ca = self.ctime_unix.get(a as usize).copied().unwrap_or(0);
                    let cb = self.ctime_unix.get(b as usize).copied().unwrap_or(0);
                    ca.cmp(&cb)
                }
                SortField::Attrs => {
                    let ma = self.mode_shorts.get(a as usize).copied().unwrap_or(0);
                    let mb = self.mode_shorts.get(b as usize).copied().unwrap_or(0);
                    ma.cmp(&mb)
                }
                SortField::Crc32 => na.crc32.cmp(&nb.crc32),
                SortField::Method => {
                    let ma = self.method_codes.get(a as usize).copied().unwrap_or(0);
                    let mb = self.method_codes.get(b as usize).copied().unwrap_or(0);
                    ma.cmp(&mb)
                }
            };
            let ord = if sort.ascending {
                primary
            } else {
                primary.reverse()
            };
            if ord == std::cmp::Ordering::Equal {
                cmp_ascii_ci(self.raw_name(a), self.raw_name(b))
            } else {
                ord
            }
        });
    }

    /// Returns folder nodes up to `max_nodes` for rendering the collapsible left tree.
    pub fn folder_tree(&self, max_nodes: usize) -> Vec<FolderTreeNode> {
        let mut out = Vec::new();
        for (i, node) in self.nodes.iter().enumerate() {
            if out.len() >= max_nodes {
                break;
            }
            if (node.flags & FLAG_DIR) == 0 {
                continue;
            }
            let id = u32::try_from(i).unwrap_or(0);
            let mut has_sub_dir = false;
            let mut c = node.first_child;
            while c != NONE_NODE {
                if let Some(cn) = self.nodes.get(c as usize)
                    && (cn.flags & FLAG_DIR) != 0
                {
                    has_sub_dir = true;
                    break;
                }
                c = self
                    .nodes
                    .get(c as usize)
                    .map_or(NONE_NODE, |n| n.next_sibling);
            }
            out.push(FolderTreeNode {
                node_id: id,
                parent_id: (id != 0).then_some(node.parent_idx),
                name: if id == 0 {
                    "/".to_owned()
                } else {
                    self.decoded_name(id)
                },
                has_children: has_sub_dir,
            });
        }
        out
    }
}

fn ext_of(name: &[u8]) -> &[u8] {
    match name.iter().rposition(|&b| b == b'.') {
        Some(pos) if pos > 0 && pos + 1 < name.len() => name.get(pos + 1..).unwrap_or(&[]),
        _ => &[],
    }
}

fn ratio_bp(compressed: u64, uncompressed: u64) -> u64 {
    if uncompressed == 0 {
        return 10_000;
    }
    compressed.saturating_mul(10_000) / uncompressed
}

fn cmp_ascii_ci(a: &[u8], b: &[u8]) -> std::cmp::Ordering {
    for (&x, &y) in a.iter().zip(b.iter()) {
        let ord = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
        if ord != std::cmp::Ordering::Equal {
            return ord;
        }
    }
    a.len().cmp(&b.len())
}

fn is_subseq_ignore_ascii_case(haystack: &[u8], needle: &[u8]) -> bool {
    let mut j = 0usize;
    for &b in haystack {
        if let Some(&n) = needle.get(j) {
            if b.eq_ignore_ascii_case(&n) {
                j += 1;
            }
        } else {
            return true;
        }
    }
    j == needle.len()
}
