//! Lock-free `Read + Seek` backend cursor, bounded sub-slice views, and channel pipe adapters.

use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::mpsc;
use std::thread::JoinHandle;

use bytes::Bytes;
use rsrar_core::{CancelToken, CoreError, StorageBackend};

/// Sequential `Read + Seek` cursor over a positional [`StorageBackend`] (lock-free & cloneable).
#[derive(Clone)]
pub struct BackendReadSeek {
    backend: Arc<dyn StorageBackend>,
    pos: u64,
}

impl std::fmt::Debug for BackendReadSeek {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BackendReadSeek")
            .field("pos", &self.pos)
            .field("len", &self.backend.len())
            .finish()
    }
}

impl BackendReadSeek {
    /// Creates a new cursor at offset 0.
    pub fn new(backend: Arc<dyn StorageBackend>) -> Self {
        Self { backend, pos: 0 }
    }
}

impl Read for BackendReadSeek {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self
            .backend
            .read_at(self.pos, buf)
            .map_err(|e| io::Error::other(e.to_string()))?;
        self.pos = self.pos.saturating_add(n as u64);
        Ok(n)
    }
}

impl io::Seek for BackendReadSeek {
    fn seek(&mut self, style: io::SeekFrom) -> io::Result<u64> {
        let len = i128::from(self.backend.len());
        let next = match style {
            io::SeekFrom::Start(p) => i128::from(p),
            io::SeekFrom::End(delta) => len.saturating_add(i128::from(delta)),
            io::SeekFrom::Current(delta) => i128::from(self.pos).saturating_add(i128::from(delta)),
        };
        if next < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid seek to negative offset",
            ));
        }
        self.pos = u64::try_from(next).unwrap_or(u64::MAX);
        Ok(self.pos)
    }
}

/// Bounded positional view `[start..start+len)` over an existing [`StorageBackend`].
#[derive(Clone)]
pub(crate) struct SubSliceBackend {
    backend: Arc<dyn StorageBackend>,
    start: u64,
    len: u64,
}

impl std::fmt::Debug for SubSliceBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SubSliceBackend")
            .field("start", &self.start)
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

impl SubSliceBackend {
    pub(crate) fn new(backend: Arc<dyn StorageBackend>, start: u64, len: u64) -> Self {
        let available = backend.len().saturating_sub(start);
        Self {
            backend,
            start,
            len: len.min(available),
        }
    }
}

impl StorageBackend for SubSliceBackend {
    fn len(&self) -> u64 {
        self.len
    }

    fn is_remote(&self) -> bool {
        self.backend.is_remote()
    }

    fn read_at(&self, offset: u64, buf: &mut [u8]) -> Result<usize, CoreError> {
        if offset >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let rem = self.len - offset;
        let cap = usize::try_from(rem).unwrap_or(buf.len()).min(buf.len());
        let Some(slice) = buf.get_mut(..cap) else {
            return Ok(0);
        };
        self.backend
            .read_at(self.start.saturating_add(offset), slice)
    }

    fn bytes_transferred(&self) -> u64 {
        self.backend.bytes_transferred()
    }
}

/// Bounded sequential `Read + Seek` view `[start..start+len)` over a [`StorageBackend`].
#[derive(Clone)]
pub(crate) struct SubSliceReadSeek {
    backend: Arc<dyn StorageBackend>,
    start: u64,
    len: u64,
    pos: u64,
}

impl SubSliceReadSeek {
    pub(crate) fn new(backend: Arc<dyn StorageBackend>, start: u64, len: u64) -> Self {
        let available = backend.len().saturating_sub(start);
        Self {
            backend,
            start,
            len: len.min(available),
            pos: 0,
        }
    }
}

impl Read for SubSliceReadSeek {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || buf.is_empty() {
            return Ok(0);
        }
        let rem = self.len - self.pos;
        let cap = usize::try_from(rem).unwrap_or(buf.len()).min(buf.len());
        let Some(slice) = buf.get_mut(..cap) else {
            return Ok(0);
        };
        let n = self
            .backend
            .read_at(self.start.saturating_add(self.pos), slice)
            .map_err(|e| io::Error::other(e.to_string()))?;
        self.pos = self.pos.saturating_add(n as u64);
        Ok(n)
    }
}

impl io::Seek for SubSliceReadSeek {
    fn seek(&mut self, style: io::SeekFrom) -> io::Result<u64> {
        let len = i128::from(self.len);
        let next = match style {
            io::SeekFrom::Start(p) => i128::from(p),
            io::SeekFrom::End(delta) => len.saturating_add(i128::from(delta)),
            io::SeekFrom::Current(delta) => i128::from(self.pos).saturating_add(i128::from(delta)),
        };
        if next < 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid seek to negative offset",
            ));
        }
        self.pos = u64::try_from(next).unwrap_or(u64::MAX);
        Ok(self.pos)
    }
}

/// `'static + Send + Write` pipe backed by a bounded channel (`O(1)` memory) to bridge
/// lifetime-bound encoders like `mzstd::Compressor::writer` and `mbrotli::Compressor::writer`.
pub struct ChannelPipeWriter {
    tx: Option<mpsc::SyncSender<Vec<u8>>>,
    handle: Option<JoinHandle<Result<(), CoreError>>>,
}

impl std::fmt::Debug for ChannelPipeWriter {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ChannelPipeWriter").finish_non_exhaustive()
    }
}

struct ChannelPipeReader {
    rx: mpsc::Receiver<Vec<u8>>,
    cur: Vec<u8>,
    pos: usize,
}

impl Read for ChannelPipeReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.pos >= self.cur.len() {
            match self.rx.recv() {
                Ok(buf) => {
                    self.cur = buf;
                    self.pos = 0;
                }
                Err(_) => return Ok(0),
            }
        }
        let avail = self.cur.len() - self.pos;
        let n = avail.min(out.len());
        if let (Some(src), Some(dst)) = (self.cur.get(self.pos..self.pos + n), out.get_mut(..n)) {
            dst.copy_from_slice(src);
            self.pos += n;
            Ok(n)
        } else {
            Ok(0)
        }
    }
}

impl ChannelPipeWriter {
    /// Spawns a background encoding stage that consumes raw bytes and finishes into `sink`.
    pub fn spawn<F>(worker: F) -> Self
    where
        F: FnOnce(&mut dyn Read) -> Result<(), CoreError> + Send + 'static,
    {
        let (tx, rx) = mpsc::sync_channel::<Vec<u8>>(4);
        let handle = std::thread::spawn(move || {
            let mut reader = ChannelPipeReader {
                rx,
                cur: Vec::new(),
                pos: 0,
            };
            worker(&mut reader)
        });
        Self {
            tx: Some(tx),
            handle: Some(handle),
        }
    }

    /// Closes the pipe and waits for the background codec thread to flush and finish.
    pub fn finish(mut self) -> Result<(), CoreError> {
        drop(self.tx.take());
        if let Some(h) = self.handle.take() {
            return h
                .join()
                .map_err(|_| CoreError::Internal("codec pipe thread panicked".to_owned()))?;
        }
        Ok(())
    }
}

impl Drop for ChannelPipeWriter {
    fn drop(&mut self) {
        // Always close channel and join worker so aborted/errored writers cannot leak background writes.
        drop(self.tx.take());
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Write for ChannelPipeWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        let Some(tx) = &self.tx else {
            return Err(io::Error::new(
                io::ErrorKind::BrokenPipe,
                "codec pipe closed",
            ));
        };
        tx.send(buf.to_vec())
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "codec worker terminated"))?;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Bounded-channel `Read` adapter propagating `CoreError` chunks directly into `SafeEntrySink`.
pub(crate) struct ResultChannelReader {
    rx: mpsc::Receiver<Result<Bytes, CoreError>>,
    cur: Bytes,
    pos: usize,
}

impl ResultChannelReader {
    pub(crate) fn new(rx: mpsc::Receiver<Result<Bytes, CoreError>>) -> Self {
        Self {
            rx,
            cur: Bytes::new(),
            pos: 0,
        }
    }
}

impl Read for ResultChannelReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.pos >= self.cur.len() {
            match self.rx.recv() {
                Ok(Ok(buf)) => {
                    self.cur = buf;
                    self.pos = 0;
                }
                Ok(Err(e)) => return Err(io::Error::other(e)),
                Err(_) => return Ok(0),
            }
        }
        let avail = self.cur.len() - self.pos;
        let n = avail.min(out.len());
        if let (Some(src), Some(dst)) = (self.cur.get(self.pos..self.pos + n), out.get_mut(..n)) {
            dst.copy_from_slice(src);
            self.pos += n;
            Ok(n)
        } else {
            Ok(0)
        }
    }
}

/// Bounded-channel `Write` adapter feeding 64 KiB chunks into a [`ResultChannelReader`].
pub(crate) struct ChannelChunkWriter {
    tx: mpsc::SyncSender<Result<Bytes, CoreError>>,
    buf: Vec<u8>,
}

impl ChannelChunkWriter {
    pub(crate) fn new(tx: mpsc::SyncSender<Result<Bytes, CoreError>>) -> Self {
        Self {
            tx,
            buf: Vec::with_capacity(64 * 1024),
        }
    }

    pub(crate) fn send_error(self, err: CoreError) {
        let _ = self.tx.send(Err(err));
    }

    fn flush_buf(&mut self) -> io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let chunk = std::mem::replace(&mut self.buf, Vec::with_capacity(64 * 1024));
        self.tx
            .send(Ok(Bytes::from(chunk)))
            .map_err(|_| io::Error::new(io::ErrorKind::BrokenPipe, "stream consumer closed"))
    }
}

impl Write for ChannelChunkWriter {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let mut rest = data;
        while !rest.is_empty() {
            let room = (64 * 1024usize).saturating_sub(self.buf.len());
            let take = room.min(rest.len());
            let Some((head, tail)) = rest.split_at_checked(take) else {
                break;
            };
            self.buf.extend_from_slice(head);
            rest = tail;
            if self.buf.len() >= 64 * 1024 {
                self.flush_buf()?;
            }
        }
        Ok(data.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.flush_buf()
    }
}

/// `Write` wrapper that enforces an optional `max_bytes` preview ceiling and [`CancelToken`].
pub(crate) struct LimitedStreamWriter<'a> {
    inner: &'a mut dyn Write,
    max_bytes: Option<u64>,
    written: u64,
    limit_reached: bool,
    cancel: &'a CancelToken,
}

impl<'a> LimitedStreamWriter<'a> {
    pub(crate) fn new(
        inner: &'a mut dyn Write,
        max_bytes: Option<u64>,
        cancel: &'a CancelToken,
    ) -> Self {
        Self {
            inner,
            max_bytes,
            written: 0,
            limit_reached: false,
            cancel,
        }
    }

    pub(crate) const fn written(&self) -> u64 {
        self.written
    }

    pub(crate) const fn limit_reached(&self) -> bool {
        self.limit_reached
    }
}

impl Write for LimitedStreamWriter<'_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Err(e) = self.cancel.check_or_wait() {
            return Err(io::Error::other(e));
        }
        if buf.is_empty() {
            return Ok(0);
        }
        let Some(limit) = self.max_bytes else {
            self.inner.write_all(buf)?;
            self.written = self.written.saturating_add(buf.len() as u64);
            return Ok(buf.len());
        };
        let rem = limit.saturating_sub(self.written);
        if rem == 0 {
            self.limit_reached = true;
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "max_bytes limit reached",
            ));
        }
        let take = usize::try_from(rem).unwrap_or(buf.len()).min(buf.len());
        if let Some(slice) = buf.get(..take) {
            self.inner.write_all(slice)?;
            self.written = self.written.saturating_add(slice.len() as u64);
        }
        if self.written >= limit {
            self.limit_reached = true;
            return Err(io::Error::new(
                io::ErrorKind::WriteZero,
                "max_bytes limit reached",
            ));
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        self.inner.flush()
    }
}
