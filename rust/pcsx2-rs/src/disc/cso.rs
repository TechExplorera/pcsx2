// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! CSO (v1 and v2) and ZSO compressed disc image reader.
//!
//! Formats follow maxcso's README_CSO.md and README_ZSO.md:
//!
//! - 24-byte header, then `ceil(total / frame_size) + 1` little-endian u32
//!   index entries. `(entry & 0x7FFF_FFFF) << index_shift` is the file
//!   position of a frame, and the next entry gives its end, alignment padding
//!   included.
//! - CSO v0/v1: high bit set means stored; otherwise raw deflate.
//! - ZSO: same, with LZ4 blocks instead of deflate.
//! - CSO v2: a span of at least `frame_size` bytes is stored; otherwise the
//!   high bit selects LZ4 (set) or deflate (clear).
//!
//! Unlike the C++ reader this replaces, the whole index is validated when the
//! file is opened, and frame reads are bounded by the frame size. A corrupt
//! index therefore cannot cause reads past the scratch buffer or copies
//! larger than the destination.

use std::fmt;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::path::Path;

use miniz_oxide::inflate::core::{decompress, inflate_flags, DecompressorOxide};
use miniz_oxide::inflate::TINFLStatus;

use super::lz4;

pub const HEADER_SIZE: usize = 24;
/// Largest frame size accepted (maxcso allows up to 256 KiB in practice).
pub const MAX_FRAME_SIZE: u32 = 1 << 24;
const MIN_FRAME_SIZE: u32 = 2048;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    CsoV1,
    CsoV2,
    Zso,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub format: Format,
    pub total_bytes: u64,
    pub frame_size: u32,
    pub index_shift: u8,
}

#[derive(Debug)]
pub enum CsoError {
    Io(std::io::Error),
    NotCso,
    UnsupportedVersion(u8),
    BadHeader(&'static str),
    BadIndex(String),
    FrameOutOfRange(u32),
    Decompress { frame: u32, what: String },
    Cancelled,
}

impl fmt::Display for CsoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CsoError::Io(e) => write!(f, "I/O error: {e}"),
            CsoError::NotCso => write!(f, "File is not a CSO or ZSO."),
            CsoError::UnsupportedVersion(v) => write!(f, "Unsupported CSO version {v}."),
            CsoError::BadHeader(what) => write!(f, "Invalid CSO header: {what}."),
            CsoError::BadIndex(what) => write!(f, "Invalid CSO index: {what}."),
            CsoError::FrameOutOfRange(n) => write!(f, "CSO frame {n} is out of range."),
            CsoError::Decompress { frame, what } => {
                write!(f, "Unable to decompress CSO frame {frame}: {what}.")
            }
            CsoError::Cancelled => write!(f, "Cancelled."),
        }
    }
}

impl std::error::Error for CsoError {}

impl From<std::io::Error> for CsoError {
    fn from(e: std::io::Error) -> Self {
        CsoError::Io(e)
    }
}

/// Parses and validates the 24-byte header.
pub fn parse_header(h: &[u8; HEADER_SIZE]) -> Result<Header, CsoError> {
    let magic = &h[0..4];
    let header_size = u32::from_le_bytes(h[4..8].try_into().unwrap());
    let total_bytes = u64::from_le_bytes(h[8..16].try_into().unwrap());
    let frame_size = u32::from_le_bytes(h[16..20].try_into().unwrap());
    let version = h[20];
    let index_shift = h[21];

    let format = match (magic, version) {
        (b"CISO", 0 | 1) => Format::CsoV1,
        (b"CISO", 2) => Format::CsoV2,
        (b"ZISO", 0 | 1) => Format::Zso,
        (b"CISO" | b"ZISO", v) => return Err(CsoError::UnsupportedVersion(v)),
        _ => return Err(CsoError::NotCso),
    };
    if format == Format::CsoV2 && header_size as usize != HEADER_SIZE {
        return Err(CsoError::BadHeader("v2 header size must be 0x18"));
    }
    if !frame_size.is_power_of_two() || frame_size < MIN_FRAME_SIZE {
        return Err(CsoError::BadHeader(
            "frame size must be a power of two of at least 2048",
        ));
    }
    if frame_size > MAX_FRAME_SIZE {
        return Err(CsoError::BadHeader("frame size is too large"));
    }
    if index_shift >= 32 {
        return Err(CsoError::BadHeader("index shift is too large"));
    }
    if total_bytes == 0 {
        return Err(CsoError::BadHeader("image is empty"));
    }
    Ok(Header {
        format,
        total_bytes,
        frame_size,
        index_shift,
    })
}

enum Backing {
    File(File),
    Memory(Vec<u8>),
}

impl Backing {
    /// Reads as much of `buf` as is available at `pos`; short only at EOF.
    fn read_at(&self, pos: u64, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Backing::Memory(data) => {
                let Ok(start) = usize::try_from(pos) else {
                    return Ok(0);
                };
                if start >= data.len() {
                    return Ok(0);
                }
                let n = buf.len().min(data.len() - start);
                buf[..n].copy_from_slice(&data[start..start + n]);
                Ok(n)
            }
            Backing::File(f) => {
                let mut done = 0;
                while done < buf.len() {
                    match f.read_at(&mut buf[done..], pos + done as u64) {
                        Ok(0) => break,
                        Ok(n) => done += n,
                        Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                        Err(e) => return Err(e),
                    }
                }
                Ok(done)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Encoding {
    Stored,
    Deflate,
    Lz4,
}

pub struct CsoReader {
    header: Header,
    /// Raw index entries, `frames + 1` of them.
    index: Vec<u32>,
    backing: Backing,
    file_size: u64,
    scratch: Vec<u8>,
    inflater: Box<DecompressorOxide>,
}

impl CsoReader {
    pub fn open(path: &Path) -> Result<Self, CsoError> {
        let file = File::open(path)?;
        let file_size = file.metadata()?.len();
        Self::from_backing(Backing::File(file), file_size)
    }

    /// Opens an image held in memory (used by tests).
    pub fn from_bytes(data: Vec<u8>) -> Result<Self, CsoError> {
        let size = data.len() as u64;
        Self::from_backing(Backing::Memory(data), size)
    }

    fn from_backing(backing: Backing, file_size: u64) -> Result<Self, CsoError> {
        let mut raw = [0u8; HEADER_SIZE];
        if backing.read_at(0, &mut raw)? != HEADER_SIZE {
            return Err(CsoError::NotCso);
        }
        let header = parse_header(&raw)?;

        let frames = header.total_bytes.div_ceil(header.frame_size as u64);
        let entries = frames + 1;
        let index_bytes = entries
            .checked_mul(4)
            .ok_or(CsoError::BadHeader("image is too large"))?;
        // The index must fit in the file; this also bounds the allocation.
        if HEADER_SIZE as u64 + index_bytes > file_size {
            return Err(CsoError::BadIndex(format!(
                "{entries} entries do not fit in a {file_size}-byte file"
            )));
        }
        let mut bytes = vec![0u8; index_bytes as usize];
        if backing.read_at(HEADER_SIZE as u64, &mut bytes)? != bytes.len() {
            return Err(CsoError::BadIndex("truncated".into()));
        }
        let index: Vec<u32> = bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|c| u32::from_le_bytes(*c))
            .collect();

        let reader = Self {
            header,
            index,
            backing,
            file_size,
            scratch: Vec::new(),
            inflater: Box::default(),
        };
        reader.validate_index()?;
        Ok(reader)
    }

    fn position(&self, entry: usize) -> u64 {
        ((self.index[entry] & 0x7FFF_FFFF) as u64) << self.header.index_shift
    }

    fn validate_index(&self) -> Result<(), CsoError> {
        let data_start = HEADER_SIZE as u64 + self.index.len() as u64 * 4;
        if self.position(0) < data_start {
            return Err(CsoError::BadIndex("first frame overlaps the index".into()));
        }
        for i in 1..self.index.len() {
            if self.position(i) < self.position(i - 1) {
                return Err(CsoError::BadIndex(format!("entry {i} goes backwards")));
            }
        }
        if self.header.format == Format::CsoV2
            && self.index[self.index.len() - 1] & 0x8000_0000 != 0
        {
            return Err(CsoError::BadIndex(
                "v2 final entry has the high bit set".into(),
            ));
        }
        // Data may end a little before the final position (unwritten padding),
        // but a frame starting past the end of the file means truncation.
        let last_start = self.position(self.index.len() - 2);
        if last_start > self.file_size {
            return Err(CsoError::BadIndex("file is truncated".into()));
        }
        Ok(())
    }

    pub fn header(&self) -> &Header {
        &self.header
    }

    pub fn frame_count(&self) -> u32 {
        (self.index.len() - 1) as u32
    }

    pub fn file_size(&self) -> u64 {
        self.file_size
    }

    fn encoding(&self, frame: usize, span: u64) -> Encoding {
        let high = self.index[frame] & 0x8000_0000 != 0;
        match self.header.format {
            Format::CsoV1 if high => Encoding::Stored,
            Format::CsoV1 => Encoding::Deflate,
            Format::Zso if high => Encoding::Stored,
            Format::Zso => Encoding::Lz4,
            Format::CsoV2 if span >= self.header.frame_size as u64 => Encoding::Stored,
            Format::CsoV2 if high => Encoding::Lz4,
            Format::CsoV2 => Encoding::Deflate,
        }
    }

    /// Reads one frame into `dst`, which must hold at least `frame_size`
    /// bytes. Returns `frame_size` for compressed frames (a short final frame
    /// is zero-filled past the image end, as the C++ reader did) and the
    /// stored byte count for stored frames.
    pub fn read_frame(&mut self, frame: u32, dst: &mut [u8]) -> Result<usize, CsoError> {
        if frame >= self.frame_count() {
            return Err(CsoError::FrameOutOfRange(frame));
        }
        let fs = self.header.frame_size as usize;
        if dst.len() < fs {
            return Err(CsoError::Decompress {
                frame,
                what: format!("destination holds {} bytes, frame is {fs}", dst.len()),
            });
        }
        let dst = &mut dst[..fs];
        let f = frame as usize;
        let pos = self.position(f);
        let span = self.position(f + 1) - pos;
        let expected = (self.header.total_bytes - frame as u64 * fs as u64).min(fs as u64) as usize;
        let err = |what: String| CsoError::Decompress { frame, what };

        let encoding = self.encoding(f, span);
        if encoding == Encoding::Stored {
            let want = span.min(fs as u64) as usize;
            let n = self.backing.read_at(pos, &mut dst[..want])?;
            if n < expected {
                return Err(err(format!("stored frame has {n} of {expected} bytes")));
            }
            return Ok(n.min(fs));
        }

        // Compressed data is smaller than a frame in v2; v1 writers may have
        // produced slightly larger deflate output. Anything beyond twice the
        // frame size plus padding is a corrupt index.
        let limit = 2 * fs as u64 + (1u64 << self.header.index_shift);
        if span > limit {
            return Err(err(format!("compressed span of {span} bytes is too large")));
        }
        self.scratch.resize(span as usize, 0);
        let got = self.backing.read_at(pos, &mut self.scratch)?;
        let src = &self.scratch[..got];

        match encoding {
            Encoding::Lz4 => {
                let n = lz4::decompress_partial(src, &mut dst[..expected])
                    .map_err(|e| err(format!("lz4: {e:?}")))?;
                if n < expected {
                    return Err(err(format!("lz4 produced {n} of {expected} bytes")));
                }
                dst[expected..].fill(0);
                Ok(fs)
            }
            Encoding::Deflate => {
                self.inflater.init();
                let flags = inflate_flags::TINFL_FLAG_USING_NON_WRAPPING_OUTPUT_BUF;
                let (status, _, n) = decompress(&mut self.inflater, src, dst, 0, flags);
                if status != TINFLStatus::Done {
                    return Err(err(format!("deflate: {status:?}")));
                }
                if n < expected {
                    return Err(err(format!("deflate produced {n} of {expected} bytes")));
                }
                dst[n..].fill(0);
                Ok(fs)
            }
            Encoding::Stored => unreachable!(),
        }
    }

    /// Loads the whole file into memory. `progress(done, total)` returns
    /// false to cancel, which keeps reading from the file.
    pub fn precache(&mut self, mut progress: impl FnMut(u64, u64) -> bool) -> Result<(), CsoError> {
        if matches!(self.backing, Backing::Memory(_)) {
            return Ok(());
        }
        let total = self.file_size;
        let len = usize::try_from(total)
            .map_err(|_| CsoError::BadHeader("file is too large to precache"))?;
        let mut data = Vec::new();
        data.try_reserve_exact(len)
            .map_err(|_| CsoError::Io(std::io::ErrorKind::OutOfMemory.into()))?;
        data.resize(len, 0);
        const CHUNK: usize = 16 << 20;
        let mut done = 0usize;
        while done < len {
            if !progress(done as u64, total) {
                return Err(CsoError::Cancelled);
            }
            let end = (done + CHUNK).min(len);
            let n = self.backing.read_at(done as u64, &mut data[done..end])?;
            if n == 0 {
                return Err(CsoError::Io(std::io::ErrorKind::UnexpectedEof.into()));
            }
            done += n;
        }
        progress(total, total);
        self.backing = Backing::Memory(data);
        Ok(())
    }

    pub fn is_precached(&self) -> bool {
        matches!(self.backing, Backing::Memory(_))
    }
}

/// Test helper: builds CSO/ZSO images. Kept in the library so integration
/// tests and the C interface tests can share it.
#[cfg(test)]
pub(crate) mod writer {
    use super::*;

    /// How a writer should store each frame.
    #[derive(Clone, Copy)]
    pub enum Choice {
        /// Compress if it helps, as real tools do.
        Auto,
        Stored,
    }

    pub fn build(
        format: Format,
        data: &[u8],
        frame_size: u32,
        index_shift: u8,
        choice: Choice,
    ) -> Vec<u8> {
        let fs = frame_size as usize;
        let frames = data.len().div_ceil(fs);
        let align = 1usize << index_shift;
        let mut out = vec![0u8; HEADER_SIZE + (frames + 1) * 4];
        out[0..4].copy_from_slice(if format == Format::Zso {
            b"ZISO"
        } else {
            b"CISO"
        });
        out[4..8].copy_from_slice(&(HEADER_SIZE as u32).to_le_bytes());
        out[8..16].copy_from_slice(&(data.len() as u64).to_le_bytes());
        out[16..20].copy_from_slice(&frame_size.to_le_bytes());
        out[20] = if format == Format::CsoV2 { 2 } else { 1 };
        out[21] = index_shift;

        let pad = |out: &mut Vec<u8>| {
            while !out.len().is_multiple_of(align) {
                out.push(0);
            }
        };
        pad(&mut out);
        let mut index = Vec::with_capacity(frames + 1);
        for (i, chunk) in data.chunks(fs).enumerate() {
            // Real writers pad the final frame to a full frame before compressing.
            let mut block = chunk.to_vec();
            block.resize(fs, 0);
            let lz4 = format == Format::Zso || (format == Format::CsoV2 && i % 2 == 1);
            let compressed = if lz4 {
                lz4_flex::block::compress(&block)
            } else {
                miniz_oxide::deflate::compress_to_vec(&block, 6)
            };
            let pos = (out.len() >> index_shift) as u32;
            let stored = matches!(choice, Choice::Stored) || compressed.len() + align >= fs;
            if stored {
                let high = if format == Format::CsoV2 {
                    0
                } else {
                    0x8000_0000
                };
                index.push(pos | high);
                out.extend_from_slice(chunk);
                if format == Format::CsoV2 {
                    // v2 detects stored frames by span size.
                    let start = (pos as usize) << index_shift;
                    if out.len() - start < fs {
                        out.resize(start + fs, 0);
                    }
                }
            } else {
                let high = if format == Format::CsoV2 && lz4 {
                    0x8000_0000
                } else {
                    0
                };
                index.push(pos | high);
                out.extend_from_slice(&compressed);
            }
            pad(&mut out);
        }
        index.push((out.len() >> index_shift) as u32);
        for (i, e) in index.iter().enumerate() {
            out[HEADER_SIZE + i * 4..HEADER_SIZE + i * 4 + 4].copy_from_slice(&e.to_le_bytes());
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::writer::{build, Choice};
    use super::*;

    fn image(len: usize) -> Vec<u8> {
        // Sectors with text-like runs and pseudo-random sectors, so some frames
        // compress and others are stored.
        let mut v = Vec::with_capacity(len);
        let mut x = 0xDEAD_BEEFu32;
        let mut sector = 0u32;
        while v.len() < len {
            if sector % 3 == 2 {
                for _ in 0..2048 {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    v.push(x as u8);
                }
            } else {
                for i in 0..2048u32 {
                    v.push(b"PLAYSTATION 2 SECTOR "[(i % 21) as usize] ^ (sector as u8));
                }
            }
            sector += 1;
        }
        v.truncate(len);
        v
    }

    fn read_all(r: &mut CsoReader) -> Vec<u8> {
        let fs = r.header().frame_size as usize;
        let mut out = Vec::new();
        let mut buf = vec![0u8; fs];
        for f in 0..r.frame_count() {
            let n = r.read_frame(f, &mut buf).unwrap();
            out.extend_from_slice(&buf[..n]);
        }
        out.truncate(r.header().total_bytes as usize);
        out
    }

    #[test]
    fn roundtrip_all_formats() {
        // Odd length makes the final frame short.
        let data = image(2048 * 37 + 1000);
        for format in [Format::CsoV1, Format::CsoV2, Format::Zso] {
            for (fs, shift) in [(2048u32, 0u8), (2048, 2), (8192, 4), (16384, 0)] {
                for choice in [Choice::Auto, Choice::Stored] {
                    let cso = build(format, &data, fs, shift, choice);
                    let mut r = CsoReader::from_bytes(cso).unwrap();
                    assert_eq!(r.header().format, format);
                    assert_eq!(read_all(&mut r), data, "{format:?} fs={fs} shift={shift}");
                }
            }
        }
    }

    #[test]
    fn file_backing_and_precache() {
        let data = image(2048 * 20);
        let cso = build(Format::Zso, &data, 2048, 2, Choice::Auto);
        let path = std::env::temp_dir().join(format!("pcsx2rs-cso-{}.zso", std::process::id()));
        std::fs::write(&path, &cso).unwrap();

        let mut r = CsoReader::open(&path).unwrap();
        assert_eq!(r.file_size(), cso.len() as u64);
        assert_eq!(read_all(&mut r), data);

        let mut calls = 0;
        r.precache(|done, total| {
            calls += 1;
            assert!(done <= total);
            true
        })
        .unwrap();
        assert!(calls >= 2 && r.is_precached());
        std::fs::remove_file(&path).unwrap();
        // Reads now come from memory.
        assert_eq!(read_all(&mut r), data);

        let mut r = CsoReader::from_bytes(cso.clone()).unwrap();
        assert!(r.precache(|_, _| true).is_ok());

        std::fs::write(&path, &cso).unwrap();
        let mut r = CsoReader::open(&path).unwrap();
        assert!(matches!(r.precache(|_, _| false), Err(CsoError::Cancelled)));
        assert!(!r.is_precached());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn header_validation() {
        let good = build(Format::CsoV1, &image(4096), 2048, 0, Choice::Auto);
        let hdr = |f: &dyn Fn(&mut Vec<u8>)| {
            let mut v = good.clone();
            f(&mut v);
            CsoReader::from_bytes(v).err().map(|e| e.to_string())
        };
        assert!(hdr(&|_| {}).is_none());
        assert!(hdr(&|v| v[0] = b'X').unwrap().contains("not a CSO"));
        assert!(hdr(&|v| v[20] = 3).unwrap().contains("version 3"));
        assert!(hdr(&|v| v[16..20].copy_from_slice(&3000u32.to_le_bytes())).is_some());
        assert!(hdr(&|v| v[16..20].copy_from_slice(&1024u32.to_le_bytes())).is_some());
        assert!(hdr(&|v| v[16..20].copy_from_slice(&(1u32 << 30).to_le_bytes())).is_some());
        assert!(hdr(&|v| v[21] = 40).is_some());
        assert!(hdr(&|v| v[8..16].copy_from_slice(&0u64.to_le_bytes())).is_some());
        // Absurd size: index cannot fit in the file.
        assert!(
            hdr(&|v| v[8..16].copy_from_slice(&(1u64 << 40).to_le_bytes()))
                .unwrap()
                .contains("do not fit")
        );
        // v2 requires header size 0x18.
        let mut v2 = build(Format::CsoV2, &image(4096), 2048, 0, Choice::Auto);
        v2[4] = 0;
        assert!(CsoReader::from_bytes(v2).is_err());
        assert!(CsoReader::from_bytes(vec![0u8; 10]).is_err());
    }

    #[test]
    fn index_validation() {
        let data = image(2048 * 8);
        let good = build(Format::CsoV1, &data, 2048, 0, Choice::Auto);
        let set = |v: &mut Vec<u8>, i: usize, val: u32| {
            v[HEADER_SIZE + i * 4..HEADER_SIZE + i * 4 + 4].copy_from_slice(&val.to_le_bytes())
        };
        // Backwards entry.
        let mut v = good.clone();
        set(&mut v, 3, 30);
        assert!(CsoReader::from_bytes(v)
            .err()
            .unwrap()
            .to_string()
            .contains("backwards"));
        // First frame inside the index.
        let mut v = good.clone();
        set(&mut v, 0, 4);
        assert!(CsoReader::from_bytes(v)
            .err()
            .unwrap()
            .to_string()
            .contains("overlaps"));
        // Truncated file.
        let mut v = good.clone();
        v.truncate(HEADER_SIZE + 9 * 4 + 10);
        assert!(CsoReader::from_bytes(v).is_err());
    }

    #[test]
    fn corrupt_frames_fail_cleanly() {
        let data = image(2048 * 6);
        let cso = build(Format::CsoV1, &data, 2048, 0, Choice::Auto);
        let mut r = CsoReader::from_bytes(cso.clone()).unwrap();
        let mut buf = vec![0u8; 2048];
        assert!(matches!(
            r.read_frame(6, &mut buf),
            Err(CsoError::FrameOutOfRange(6))
        ));
        assert!(r.read_frame(0, &mut [0u8; 100]).is_err());

        // Garbage instead of deflate data in every compressed frame.
        let mut bad = cso;
        let data_start = HEADER_SIZE + 7 * 4;
        for b in &mut bad[data_start..] {
            *b = 0xFF;
        }
        let mut r = CsoReader::from_bytes(bad).unwrap();
        let mut failures = 0;
        for f in 0..r.frame_count() {
            if r.read_frame(f, &mut buf).is_err() {
                failures += 1;
            }
        }
        assert!(failures > 0);
    }

    /// Writes sample images for cross-checking against other readers:
    /// `PCSX2RS_CSO_DUMP_DIR=dir cargo test dump_images -- --ignored`
    #[test]
    #[ignore]
    fn dump_images() {
        let dir = std::path::PathBuf::from(
            std::env::var("PCSX2RS_CSO_DUMP_DIR").expect("PCSX2RS_CSO_DUMP_DIR"),
        );
        let data = image(2048 * 300 + 1000);
        std::fs::write(dir.join("raw.iso"), &data).unwrap();
        for (name, format, fs, shift) in [
            ("v1_2k.cso", Format::CsoV1, 2048u32, 0u8),
            ("v1_16k_s2.cso", Format::CsoV1, 16384, 2),
            ("v2_2k_s1.cso", Format::CsoV2, 2048, 1),
            ("zso_2k.zso", Format::Zso, 2048, 0),
            ("zso_8k_s3.zso", Format::Zso, 8192, 3),
        ] {
            std::fs::write(
                dir.join(name),
                build(format, &data, fs, shift, Choice::Auto),
            )
            .unwrap();
        }
    }

    #[test]
    fn huge_span_is_rejected_not_read() {
        // A compressed frame whose span claims hundreds of MB must not be read
        // into the scratch buffer (the C++ reader overflowed here).
        let data = image(2048 * 2);
        let mut v = build(Format::CsoV1, &data, 2048, 0, Choice::Auto);
        let last = HEADER_SIZE + 2 * 4;
        v[last..last + 4].copy_from_slice(&0x0FFF_FFFFu32.to_le_bytes());
        // Make the file "large enough" for validation without allocating: the
        // final position may exceed the file size (padding is allowed).
        let mut r = CsoReader::from_bytes(v).unwrap();
        let mut buf = vec![0u8; 2048];
        assert!(r.read_frame(0, &mut buf).is_ok());
        let e = r.read_frame(1, &mut buf).unwrap_err().to_string();
        assert!(e.contains("too large"), "{e}");
    }
}
