//! Lock-free `Read + Seek` backend cursor and bounded channel pipe adapters.

use std::io::{self, Read, Write};
use std::sync::Arc;
use std::sync::mpsc;
use std::thread::JoinHandle;

use rsrar_core::{CoreError, StorageBackend};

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

pub(super) struct ResultChannelReader {
    pub(super) rx: mpsc::Receiver<Result<Vec<u8>, String>>,
    pub(super) cur: Vec<u8>,
    pub(super) pos: usize,
}

impl Read for ResultChannelReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.pos >= self.cur.len() {
            match self.rx.recv() {
                Ok(Ok(buf)) => {
                    self.cur = buf;
                    self.pos = 0;
                }
                Ok(Err(e)) => return Err(io::Error::new(io::ErrorKind::InvalidData, e)),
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
