// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Uncompressed images (ISO, BIN, IMG, ...), the counterpart of
//! pcsx2/CDVD/FlatFileReader.cpp.
//!
//! Reads use pread(2) at the requested offset: no stdio buffer (so no extra
//! copy and no seek per chunk) and no shared file position.

use std::fmt;
use std::fs::File;
use std::io;
use std::os::unix::fs::FileExt;
use std::path::Path;

/// Same chunk size as the C++ reader.
pub const CHUNK_SIZE: u32 = 128 * 1024;

#[derive(Debug)]
pub enum FlatError {
    Io(io::Error),
    Empty,
    ChunkOutOfRange(u64),
    BufferTooSmall,
    Cancelled,
}

impl fmt::Display for FlatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Empty => f.write_str("Failed to determine file size."),
            Self::ChunkOutOfRange(c) => write!(f, "chunk {c} out of range"),
            Self::BufferTooSmall => f.write_str("destination buffer is smaller than the chunk"),
            Self::Cancelled => f.write_str("Precaching was cancelled."),
        }
    }
}

impl From<io::Error> for FlatError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

enum Backing {
    File(File),
    Memory(Vec<u8>),
}

pub struct FlatReader {
    backing: Backing,
    size: u64,
}

impl FlatReader {
    pub fn open(path: &Path) -> Result<Self, FlatError> {
        let file = File::open(path)?;
        let size = file.metadata()?.len();
        if size == 0 {
            return Err(FlatError::Empty);
        }
        Ok(Self {
            backing: Backing::File(file),
            size,
        })
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn chunk_count(&self) -> u64 {
        self.size.div_ceil(u64::from(CHUNK_SIZE))
    }

    /// Length of chunk `chunk` (only the last one can be short).
    pub fn chunk_len(&self, chunk: u64) -> Option<usize> {
        let start = chunk.checked_mul(u64::from(CHUNK_SIZE))?;
        (start < self.size).then(|| (self.size - start).min(u64::from(CHUNK_SIZE)) as usize)
    }

    /// Reads chunk `chunk` into the start of `dst`; returns its length.
    pub fn read_chunk(&self, chunk: u64, dst: &mut [u8]) -> Result<usize, FlatError> {
        let len = self
            .chunk_len(chunk)
            .ok_or(FlatError::ChunkOutOfRange(chunk))?;
        let dst = dst.get_mut(..len).ok_or(FlatError::BufferTooSmall)?;
        let start = chunk * u64::from(CHUNK_SIZE);
        match &self.backing {
            // read_exact_at retries on EINTR and short reads.
            Backing::File(f) => f.read_exact_at(dst, start)?,
            Backing::Memory(data) => dst.copy_from_slice(&data[start as usize..][..len]),
        }
        Ok(len)
    }

    /// Loads the whole file into memory. `progress(done, total)` returns
    /// false to cancel; on failure the reader keeps using the file.
    pub fn precache(
        &mut self,
        mut progress: impl FnMut(u64, u64) -> bool,
    ) -> Result<(), FlatError> {
        let Backing::File(file) = &self.backing else {
            return Ok(());
        };
        let total = self.size;
        let len =
            usize::try_from(total).map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
        let mut data = Vec::new();
        data.try_reserve_exact(len)
            .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
        data.resize(len, 0);
        const STEP: usize = 16 << 20;
        let mut done = 0usize;
        while done < len {
            if !progress(done as u64, total) {
                return Err(FlatError::Cancelled);
            }
            let end = (done + STEP).min(len);
            file.read_exact_at(&mut data[done..end], done as u64)?;
            done = end;
        }
        progress(total, total);
        self.backing = Backing::Memory(data);
        Ok(())
    }

    pub fn is_precached(&self) -> bool {
        matches!(self.backing, Backing::Memory(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_file(name: &str, data: &[u8]) -> std::path::PathBuf {
        let p = std::env::temp_dir().join(format!("pcsx2rs-flat-{}-{name}", std::process::id()));
        std::fs::write(&p, data).unwrap();
        p
    }

    fn pattern(len: usize) -> Vec<u8> {
        (0..len).map(|i| (i * 31 + i / 4096) as u8).collect()
    }

    fn read_all(r: &FlatReader) -> Vec<u8> {
        let mut out = Vec::new();
        let mut buf = vec![0u8; CHUNK_SIZE as usize];
        for c in 0..r.chunk_count() {
            let n = r.read_chunk(c, &mut buf).unwrap();
            out.extend_from_slice(&buf[..n]);
        }
        out
    }

    #[test]
    fn reads_whole_and_partial_chunks() {
        for len in [
            1,
            2048,
            CHUNK_SIZE as usize,
            CHUNK_SIZE as usize + 1,
            3 * CHUNK_SIZE as usize + 2048 * 5,
        ] {
            let data = pattern(len);
            let p = temp_file(&format!("len{len}"), &data);
            let mut r = FlatReader::open(&p).unwrap();
            assert_eq!(r.size(), len as u64);
            assert_eq!(
                r.chunk_count(),
                (len as u64).div_ceil(u64::from(CHUNK_SIZE))
            );
            assert!(read_all(&r) == data, "len {len}");
            let mut calls = 0;
            r.precache(|d, t| {
                calls += 1;
                assert!(d <= t);
                true
            })
            .unwrap();
            assert!(calls >= 2 && r.is_precached());
            assert!(read_all(&r) == data, "len {len} precached");
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn errors_and_cancel() {
        assert!(matches!(
            FlatReader::open(Path::new("/nonexistent/x.iso")),
            Err(FlatError::Io(_))
        ));
        let p = temp_file("empty", b"");
        assert!(matches!(FlatReader::open(&p), Err(FlatError::Empty)));
        std::fs::remove_file(p).unwrap();

        let data = pattern(CHUNK_SIZE as usize + 100);
        let p = temp_file("err", &data);
        let mut r = FlatReader::open(&p).unwrap();
        let mut buf = vec![0u8; CHUNK_SIZE as usize];
        assert!(matches!(
            r.read_chunk(2, &mut buf),
            Err(FlatError::ChunkOutOfRange(2))
        ));
        assert!(matches!(
            r.read_chunk(u64::MAX, &mut buf),
            Err(FlatError::ChunkOutOfRange(_))
        ));
        assert!(matches!(
            r.read_chunk(0, &mut buf[1..]),
            Err(FlatError::BufferTooSmall)
        ));
        assert_eq!(r.read_chunk(1, &mut buf[..100]).unwrap(), 100);
        assert!(matches!(
            r.precache(|_, _| false),
            Err(FlatError::Cancelled)
        ));
        assert!(!r.is_precached());
        assert!(read_all(&r) == data);

        // A file that shrinks after opening reports an error instead of stale data.
        std::fs::write(&p, &data[..10]).unwrap();
        assert!(r.read_chunk(0, &mut buf).is_err());
        std::fs::remove_file(p).unwrap();
    }
}
