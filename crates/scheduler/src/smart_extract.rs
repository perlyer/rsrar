//! Smart Extract root-folder planner (avoids desktop clutter and double-nested folders).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use rsrar_core::SmartExtractMode;
use rsrar_security::is_os_junk_path;

/// Planned extraction root directory and explanation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SmartExtractPlan {
    pub destination: PathBuf,
    pub created_subfolder: bool,
    pub root_item_count: usize,
    pub reason: String,
}

/// Strips compound archive suffixes (`photos.tar.zst`, `backup.part01.rar`, `data.7z.001`).
pub fn archive_stem(archive_path: &Path) -> String {
    let name = archive_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("archive");
    let lower = name.to_ascii_lowercase();
    for suffix in [
        ".tar.zst.rsrar",
        ".tar.gz.rsrar",
        ".tar.zst",
        ".tar.gz",
        ".tar.xz",
        ".tar.bz2",
        ".tar.lz4",
        ".tar.br",
        ".rsrar",
        ".tgz",
        ".txz",
        ".tzst",
        ".tbz2",
        ".zip",
        ".7z",
        ".rar",
        ".tar",
        ".zst",
        ".gz",
        ".xz",
        ".bz2",
        ".lz4",
        ".br",
        ".iso",
        ".cab",
        ".deb",
        ".rpm",
        ".dmg",
    ] {
        if lower.ends_with(suffix) {
            let mut stem = name.get(..name.len() - suffix.len()).unwrap_or(name);
            // Strip `.part01` / `.part1` multi-volume markers.
            let sl = stem.to_ascii_lowercase();
            if let Some(idx) = sl.rfind(".part")
                && sl.get(idx + 5..).is_some_and(|rest| {
                    !rest.is_empty() && rest.chars().all(|c| c.is_ascii_digit())
                })
            {
                stem = stem.get(..idx).unwrap_or(stem);
            }
            if !stem.is_empty() && stem != "." && stem != ".." {
                return stem.to_owned();
            }
            return "archive".to_owned();
        }
    }
    // Strip numeric split `.001` suffix.
    if let Some((base, ext)) = name.rsplit_once('.')
        && ext.len() == 3
        && ext.chars().all(|c| c.is_ascii_digit())
    {
        return archive_stem(Path::new(base));
    }
    let fallback = archive_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("archive");
    if fallback.is_empty() || fallback == "." || fallback == ".." {
        "archive".to_owned()
    } else {
        fallback.to_owned()
    }
}

/// Computes the optimal extraction target folder from top-level entry paths.
pub fn plan_smart_extract(
    base_dir: &Path,
    archive_path: &Path,
    entry_paths: &[&str],
    mode: SmartExtractMode,
) -> SmartExtractPlan {
    let mut top_items = HashSet::new();
    for raw in entry_paths {
        if is_os_junk_path(raw) {
            continue;
        }
        if let Some(first) = raw.split(['/', '\\']).find(|s| !s.is_empty() && *s != ".") {
            top_items.insert(first);
        }
    }
    let root_count = top_items.len();

    let need_subfolder = match mode {
        SmartExtractMode::Always => true,
        SmartExtractMode::Never => false,
        SmartExtractMode::Auto => root_count >= 2,
    };

    if !need_subfolder {
        return SmartExtractPlan {
            destination: base_dir.to_path_buf(),
            created_subfolder: false,
            root_item_count: root_count,
            reason: if root_count <= 1 {
                "Single top-level item — extracting directly".to_owned()
            } else {
                "Smart Extract disabled — extracting directly".to_owned()
            },
        };
    }

    let stem = archive_stem(archive_path);
    let mut candidate = base_dir.join(&stem);
    if candidate.exists() {
        let mut found = None;
        for idx in 2..=999u32 {
            let next = base_dir.join(format!("{stem} ({idx})"));
            if !next.exists() {
                found = Some(next);
                break;
            }
        }
        candidate = found.unwrap_or_else(|| {
            let id = uuid::Uuid::new_v4().simple().to_string();
            let short = id.get(..8).unwrap_or("tmp");
            base_dir.join(format!("{stem}-{short}"))
        });
    }
    SmartExtractPlan {
        destination: candidate,
        created_subfolder: true,
        root_item_count: root_count,
        reason: format!("Archive root contains {root_count} items — created dedicated subfolder"),
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    #[test]
    fn archive_stem_guards_dot_and_dotdot() {
        assert_eq!(archive_stem(Path::new(".zip")), "archive");
        assert_eq!(archive_stem(Path::new("..tar.gz")), "archive");
        assert_eq!(archive_stem(Path::new("photos.part01.rar")), "photos");
        assert_eq!(archive_stem(Path::new("data.7z.001")), "data");
    }

    #[test]
    fn plan_smart_extract_falls_back_to_unique_uuid_when_suffixes_exhausted() {
        let td = tempfile::tempdir().unwrap();
        let base = td.path();
        std::fs::create_dir_all(base.join("arc")).unwrap();
        for i in 2..=999u32 {
            std::fs::create_dir_all(base.join(format!("arc ({i})"))).unwrap();
        }
        let plan = plan_smart_extract(
            base,
            Path::new("arc.zip"),
            &["a.txt", "b.txt"],
            SmartExtractMode::Auto,
        );
        assert!(plan.created_subfolder);
        assert!(!plan.destination.exists());
    }
}
