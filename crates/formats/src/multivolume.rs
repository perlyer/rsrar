//! Multi-volume split archive writer (`SplitVolumeWriter`) and seamless concatenating reader
//! (`MultiVolumeBackend`) for `.001`, `.002`, `.003`, ... archive sets (`#![forbid(unsafe_code)]`).

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use parking_lot::Mutex;
use rsrar_core::{CoreError, StorageBackend};
use uuid::Uuid;

struct VolumeSlot {
    tmp_path: PathBuf,
    final_path: PathBuf,
    file: Option<File>,
}

struct SplitVolumeState {
    base_path: PathBuf,
    volume_size: u64,
    nonce: String,
    pos: u64,
    total_len: u64,
    volumes: Vec<VolumeSlot>,
    committed: bool,
}

impl SplitVolumeState {
    fn ensure_volume(&mut self, index: usize) -> io::Result<&mut VolumeSlot> {
        while self.volumes.len() <= index {
            let vol_num = self.volumes.len() + 1;
            let final_path = volume_part_path(&self.base_path, vol_num);
            let tmp_path = final_path.with_extension(format!(
                "{}.rsrar-tmp-{}",
                final_path
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("part"),
                self.nonce
            ));
            let file = OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(true)
                .open(&tmp_path)?;
            self.volumes.push(VolumeSlot {
                tmp_path,
                final_path,
                file: Some(file),
            });
        }
        self.volumes
            .get_mut(index)
            .ok_or_else(|| io::Error::other("volume slot missing"))
    }
}

impl Drop for SplitVolumeState {
    fn drop(&mut self) {
        if !self.committed {
            for slot in &mut self.volumes {
                drop(slot.file.take());
                let _ = std::fs::remove_file(&slot.tmp_path);
            }
        }
    }
}

/// Transactional commit handle returned alongside [`SplitVolumeWriter`].
pub struct SplitVolumeCommitHandle {
    state: Arc<Mutex<SplitVolumeState>>,
}

impl std::fmt::Debug for SplitVolumeCommitHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SplitVolumeCommitHandle")
            .field("volume_count", &self.state.lock().volumes.len())
            .finish()
    }
}

impl SplitVolumeCommitHandle {
    /// Flushes, `fsync`s, closes all handles, and atomically renames split volumes to `.001`, `.002`, ...
    pub fn commit(self) -> Result<Vec<PathBuf>, CoreError> {
        let mut st = self.state.lock();
        let mut finals = Vec::with_capacity(st.volumes.len());
        for slot in &mut st.volumes {
            if let Some(ref mut f) = slot.file {
                f.flush()?;
                f.sync_all()?;
            }
            drop(slot.file.take());
        }
        for slot in &st.volumes {
            std::fs::rename(&slot.tmp_path, &slot.final_path)?;
            finals.push(slot.final_path.clone());
        }
        st.committed = true;
        Ok(finals)
    }
}

/// Virtual `Write + Seek` stream that transparently splits output across `.001`, `.002`, ... files.
#[derive(Clone)]
pub struct SplitVolumeWriter {
    state: Arc<Mutex<SplitVolumeState>>,
}

impl std::fmt::Debug for SplitVolumeWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let st = self.state.lock();
        f.debug_struct("SplitVolumeWriter")
            .field("base_path", &st.base_path)
            .field("volume_size", &st.volume_size)
            .field("total_len", &st.total_len)
            .finish()
    }
}

impl SplitVolumeWriter {
    /// Creates a split volume writer targeting `<base_path>.001`, `<base_path>.002`, ...
    pub fn create(
        base_path: &Path,
        volume_size: u64,
    ) -> Result<(Self, SplitVolumeCommitHandle), CoreError> {
        if volume_size == 0 {
            return Err(CoreError::InvalidArgument(
                "split volume size must be greater than zero".to_owned(),
            ));
        }
        if let Some(parent) = base_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let state = Arc::new(Mutex::new(SplitVolumeState {
            base_path: base_path.to_path_buf(),
            volume_size,
            nonce: Uuid::new_v4().simple().to_string(),
            pos: 0,
            total_len: 0,
            volumes: Vec::new(),
            committed: false,
        }));
        {
            let mut st = state.lock();
            let _ = st.ensure_volume(0)?;
        }
        Ok((
            Self {
                state: Arc::clone(&state),
            },
            SplitVolumeCommitHandle { state },
        ))
    }
}

impl Write for SplitVolumeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let mut st = self.state.lock();
        let vsz = st.volume_size;
        let mut written = 0usize;
        while written < buf.len() {
            let cur_pos = st.pos;
            let vol_idx = usize::try_from(cur_pos / vsz)
                .map_err(|_| io::Error::other("volume index overflow"))?;
            let in_vol = cur_pos % vsz;
            let room = usize::try_from(vsz - in_vol).unwrap_or(buf.len() - written);
            let take = room.min(buf.len() - written);
            let slice = buf.get(written..written + take).unwrap_or(&[]);
            let slot = st.ensure_volume(vol_idx)?;
            let file = slot
                .file
                .as_mut()
                .ok_or_else(|| io::Error::other("volume already closed"))?;
            file.seek(SeekFrom::Start(in_vol))?;
            file.write_all(slice)?;
            st.pos = cur_pos.saturating_add(take as u64);
            st.total_len = st.total_len.max(st.pos);
            written += take;
        }
        Ok(written)
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut st = self.state.lock();
        for slot in &mut st.volumes {
            if let Some(ref mut f) = slot.file {
                f.flush()?;
            }
        }
        Ok(())
    }
}

impl Seek for SplitVolumeWriter {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let mut st = self.state.lock();
        let target: i128 = match pos {
            SeekFrom::Start(n) => i128::from(n),
            SeekFrom::End(d) => i128::from(st.total_len) + i128::from(d),
            SeekFrom::Current(d) => i128::from(st.pos) + i128::from(d),
        };
        if target < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "negative seek position",
            ));
        }
        let next = u64::try_from(target)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "seek overflow"))?;
        st.pos = next;
        Ok(next)
    }
}

/// Computes `<base_path>.001`, `<base_path>.002`, ... path for 1-based `index`.
pub fn volume_part_path(base_path: &Path, one_based_index: usize) -> PathBuf {
    let mut os = base_path.as_os_str().to_os_string();
    os.push(format!(".{one_based_index:03}"));
    PathBuf::from(os)
}

/// Seamless positional [`StorageBackend`] spanning ordered split volume files.
#[derive(Debug)]
pub struct MultiVolumeBackend {
    parts: Vec<(u64 /* start */, u64 /* len */, Arc<File>)>,
    total_len: u64,
    transferred: AtomicU64,
}

impl MultiVolumeBackend {
    /// Opens an ordered list of volume part files.
    pub fn open_parts(paths: &[PathBuf]) -> Result<Self, CoreError> {
        let mut parts = Vec::with_capacity(paths.len());
        let mut offset = 0u64;
        for p in paths {
            let file = File::open(p)?;
            let len = file.metadata()?.len();
            parts.push((offset, len, Arc::new(file)));
            offset = offset.saturating_add(len);
        }
        Ok(Self {
            parts,
            total_len: offset,
            transferred: AtomicU64::new(0),
        })
    }

    /// Returns the number of volumes stitched together.
    pub fn volume_count(&self) -> usize {
        self.parts.len()
    }
}

impl StorageBackend for MultiVolumeBackend {
    fn len(&self) -> u64 {
        self.total_len
    }

    fn is_remote(&self) -> bool {
        false
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, CoreError> {
        if offset >= self.total_len || buf.is_empty() {
            return Ok(0);
        }
        let mut filled = 0usize;
        while filled < buf.len() {
            let cur = offset.saturating_add(filled as u64);
            if cur >= self.total_len {
                break;
            }
            let Some(&(start, len, ref file)) = self
                .parts
                .iter()
                .find(|&&(s, l, _)| cur >= s && cur < s.saturating_add(l))
            else {
                break;
            };
            let in_part = cur - start;
            let avail = usize::try_from(len - in_part).unwrap_or(buf.len() - filled);
            let want = (buf.len() - filled).min(avail);
            let Some(dst) = buf.get_mut(filled..filled + want) else {
                break;
            };
            let n = read_file_positional(file, in_part, dst)?;
            if n == 0 {
                break;
            }
            filled += n;
        }
        self.transferred.fetch_add(filled as u64, Ordering::Relaxed);
        Ok(filled)
    }

    fn bytes_transferred(&self) -> u64 {
        self.transferred.load(Ordering::Relaxed)
    }
}

fn read_file_positional(file: &File, offset: u64, dst: &mut [u8]) -> Result<usize, CoreError> {
    #[cfg(unix)]
    {
        Ok(std::os::unix::fs::FileExt::read_at(file, dst, offset)?)
    }
    #[cfg(windows)]
    {
        Ok(std::os::windows::fs::FileExt::seek_read(file, dst, offset)?)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let mut clone = file.try_clone()?;
        clone.seek(SeekFrom::Start(offset))?;
        Ok(clone.read(dst)?)
    }
}

/// If `path` ends in `.001`, discovers sequential `.001`, `.002`, ... volumes and returns
/// `(MultiVolumeBackend, logical_inner_path_hint)` (e.g. `archive.tar.zst.001` -> `archive.tar.zst`).
pub fn try_open_multivolume(
    first_part: &Path,
) -> Result<Option<(MultiVolumeBackend, PathBuf)>, CoreError> {
    let fname = first_part
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("");
    let Some(base_name) = fname.strip_suffix(".001") else {
        return Ok(None);
    };
    let parent = first_part.parent().unwrap_or_else(|| Path::new("."));
    let base_path = parent.join(base_name);
    let mut parts = Vec::new();
    for idx in 1..=999 {
        let p = volume_part_path(&base_path, idx);
        if p.is_file() {
            parts.push(p);
        } else {
            break;
        }
    }
    if parts.is_empty() {
        return Ok(None);
    }
    let backend = MultiVolumeBackend::open_parts(&parts)?;
    Ok(Some((backend, base_path)))
}

// Re-export Read to silence unused import when only unix/windows targets are built.
#[allow(unused_imports)]
use Read as _;
