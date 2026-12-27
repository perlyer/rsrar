//! Transactional archive file creation (`{target}.rsrar-tmp-{uuid}` -> `sync_all` -> atomic `rename`).

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};

use rsrar_core::CoreError;
use uuid::Uuid;

/// Guard owning a temporary output archive file until explicitly committed.
///
/// Dropping without calling [`Self::commit`] removes the temporary file so target archives
/// are never left corrupted or partially written.
#[derive(Debug)]
pub struct TransactionalFile {
    temp_path: PathBuf,
    final_path: PathBuf,
    committed: bool,
}

impl TransactionalFile {
    /// Creates a new temp file alongside `final_path` and returns both handle and guard.
    pub fn create(final_path: &Path) -> Result<(File, Self), CoreError> {
        if let Some(parent) = final_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let fname = final_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("archive");
        let id = Uuid::new_v4().simple().to_string();
        let short = id.get(..8).unwrap_or("tmp");
        let temp_name = format!("{fname}.rsrar-tmp-{short}");
        let temp_path = final_path.with_file_name(temp_name);
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp_path)?;
        Ok((
            file,
            Self {
                temp_path,
                final_path: final_path.to_path_buf(),
                committed: false,
            },
        ))
    }

    /// Returns the temporary staging path.
    pub fn temp_path(&self) -> &Path {
        &self.temp_path
    }

    /// Flushes OS buffers and atomically renames temp file to final destination.
    pub fn commit(mut self) -> Result<(), CoreError> {
        let f = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&self.temp_path)?;
        f.sync_all()?;
        drop(f);
        std::fs::rename(&self.temp_path, &self.final_path)?;
        self.committed = true;
        Ok(())
    }
}

impl Drop for TransactionalFile {
    fn drop(&mut self) {
        if !self.committed {
            let _ = std::fs::remove_file(&self.temp_path);
        }
    }
}
