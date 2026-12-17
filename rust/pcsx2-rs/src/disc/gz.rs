// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Gzip (and zlib) images with random access, the counterpart of
//! pcsx2/CDVD/GzippedFileReader.cpp and zlib_indexed.h (Mark Adler's zran).
//!
//! The whole stream is inflated once to record access points about every
//! `span` bytes of output: the input offset and bit of a deflate block start
//! plus the 32 KiB window before it. A read starts inflating at the closest
//! point. The index is saved next to the image in the same file format as the
//! C++ reader ("PCSX2.index.gzip.v1|" + packed `Access` + packed `Point`s,
//! little-endian), so existing index files keep working in both directions.
//!
//! zlib comes from libz-rs-sys (zlib-rs, pure Rust) built without exported C
//! symbols, so it cannot clash with the system zlib PCSX2 links.

use std::fmt;
use std::fs::File;
use std::io::{self, Write};
use std::os::unix::fs::FileExt;
use std::path::Path;

use libz_rs_sys as z;

pub const WINSIZE: usize = 32768;
/// Same span as the C++ reader (GZFILE_SPAN_DEFAULT).
pub const DEFAULT_SPAN: u32 = 4 << 20;
const CHUNK: usize = 64 * 1024;

const INDEX_ID: &[u8] = b"PCSX2.index.gzip.v1|";
/// Packed `struct access`: have, size (i32), list pointer (8), span (i32), uncompressed_size (i64).
const ACCESS_SIZE: usize = 4 + 4 + 8 + 4 + 8;
/// Packed `struct point`: out (i64), in (i64), bits (i32), window.
const POINT_SIZE: usize = 8 + 8 + 4 + WINSIZE;

#[derive(Debug)]
pub enum GzError {
    Io(io::Error),
    /// zlib return code.
    Zlib(i32, &'static str),
    /// The index file is missing parts or does not fit the image.
    BadIndex(&'static str),
    Empty,
    Cancelled,
    OutOfRange,
}

impl fmt::Display for GzError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Zlib(code, what) => write!(f, "zlib error {code} while {what}"),
            Self::BadIndex(why) => write!(f, "invalid gzip index: {why}"),
            Self::Empty => f.write_str("The gzip stream holds no data."),
            Self::Cancelled => f.write_str("Index generation was cancelled."),
            Self::OutOfRange => f.write_str("read past the end of the image"),
        }
    }
}

impl From<io::Error> for GzError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// An access point.
#[derive(Clone)]
pub struct Point {
    /// Offset in the uncompressed data.
    pub out: u64,
    /// Offset in the file of the first full byte.
    pub input: u64,
    /// Bits (1-7) used from the byte at `input - 1`, or 0.
    pub bits: u8,
    pub window: Box<[u8; WINSIZE]>,
}

pub struct Index {
    pub span: u32,
    pub uncompressed_size: u64,
    pub points: Vec<Point>,
}

/// A zlib inflate stream. Boxed because zlib keeps a pointer to it.
struct Inflater(Box<z::z_stream>);

impl Inflater {
    /// `window_bits`: -15 for raw deflate, 47 for automatic zlib/gzip.
    fn new(window_bits: i32) -> Result<Self, GzError> {
        let mut strm = Box::new(z::z_stream::default());
        // SAFETY: strm is a valid, default-initialized z_stream that stays at a fixed address.
        let ret = unsafe {
            z::inflateInit2_(
                &mut *strm,
                window_bits,
                z::zlibVersion(),
                std::mem::size_of::<z::z_stream>() as i32,
            )
        };
        if ret != z::Z_OK {
            return Err(GzError::Zlib(ret, "initializing inflate"));
        }
        Ok(Self(strm))
    }

    fn prime(&mut self, bits: i32, value: i32) -> Result<(), GzError> {
        // SAFETY: initialized stream.
        let ret = unsafe { z::inflatePrime(&mut *self.0, bits, value) };
        if ret != z::Z_OK {
            return Err(GzError::Zlib(ret, "priming inflate"));
        }
        Ok(())
    }

    fn set_dictionary(&mut self, dict: &[u8]) -> Result<(), GzError> {
        // SAFETY: initialized stream; dict is valid for its length.
        let ret =
            unsafe { z::inflateSetDictionary(&mut *self.0, dict.as_ptr(), dict.len() as u32) };
        if ret != z::Z_OK {
            return Err(GzError::Zlib(ret, "setting the dictionary"));
        }
        Ok(())
    }

    /// One inflate call. Returns (zlib code, input consumed, output written).
    fn run(&mut self, input: &[u8], output: &mut [u8], flush: i32) -> (i32, usize, usize) {
        let in_len = input.len().min(u32::MAX as usize);
        let out_len = output.len().min(u32::MAX as usize);
        self.0.next_in = input.as_ptr();
        self.0.avail_in = in_len as u32;
        self.0.next_out = output.as_mut_ptr();
        self.0.avail_out = out_len as u32;
        // SAFETY: initialized stream; next_in/next_out point into live slices of the given lengths.
        let ret = unsafe { z::inflate(&mut *self.0, flush) };
        let used = in_len - self.0.avail_in as usize;
        let wrote = out_len - self.0.avail_out as usize;
        // Never leave pointers to the caller's buffers behind.
        self.0.next_in = std::ptr::null();
        self.0.avail_in = 0;
        self.0.next_out = std::ptr::null_mut();
        self.0.avail_out = 0;
        (ret, used, wrote)
    }

    fn data_type(&self) -> i32 {
        self.0.data_type
    }
}

impl Drop for Inflater {
    fn drop(&mut self) {
        // SAFETY: initialized stream, ended once.
        unsafe { z::inflateEnd(&mut *self.0) };
    }
}

/// Reads compressed input from the file at a moving offset.
struct Input {
    buf: Box<[u8]>,
    pos: usize,
    len: usize,
    /// File offset of buf[len].
    file_pos: u64,
}

impl Input {
    fn new(file_pos: u64) -> Self {
        Self {
            buf: vec![0; CHUNK].into_boxed_slice(),
            pos: 0,
            len: 0,
            file_pos,
        }
    }

    /// Unconsumed input, refilled from the file when empty. Empty at EOF.
    fn fill(&mut self, file: &File) -> io::Result<&[u8]> {
        if self.pos == self.len {
            let n = loop {
                match file.read_at(&mut self.buf, self.file_pos) {
                    Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                    r => break r?,
                }
            };
            self.pos = 0;
            self.len = n;
            self.file_pos += n as u64;
        }
        Ok(&self.buf[self.pos..self.len])
    }

    fn consume(&mut self, n: usize) {
        self.pos += n;
    }

    /// File offset of the next unconsumed byte.
    fn offset(&self) -> u64 {
        self.file_pos - (self.len - self.pos) as u64
    }
}

/// Inflates the whole stream once and records access points about every
/// `span` output bytes (build_index() in zlib_indexed.h). `progress(done,
/// total)` reports compressed bytes and returns false to cancel.
pub fn build_index(
    file: &File,
    span: u32,
    mut progress: impl FnMut(u64, u64) -> bool,
) -> Result<Index, GzError> {
    let total = file.metadata()?.len();
    let mut inf = Inflater::new(47)?;
    let mut input = Input::new(0);
    let mut window = vec![0u8; WINSIZE].into_boxed_slice();
    let mut win_pos = WINSIZE; // forces a reset before the first call, like avail_out = 0
    let mut totout = 0u64;
    let mut last = 0u64;
    let mut points: Vec<Point> = Vec::new();
    let mut next_report = 0u64;

    loop {
        if input.offset() >= next_report {
            if !progress(input.offset(), total) {
                return Err(GzError::Cancelled);
            }
            next_report = input.offset() + (16 << 20);
        }
        let avail = input.fill(file)?;
        if avail.is_empty() {
            return Err(GzError::Zlib(z::Z_DATA_ERROR, "reading a truncated stream"));
        }
        if win_pos == WINSIZE {
            win_pos = 0;
        }
        let (ret, used, wrote) = inf.run(avail, &mut window[win_pos..], z::Z_BLOCK);
        input.consume(used);
        win_pos += wrote;
        totout += wrote as u64;
        match ret {
            z::Z_OK | z::Z_BUF_ERROR => {}
            z::Z_STREAM_END => break,
            code => return Err(GzError::Zlib(code, "building the index")),
        }

        // End of a block that is not the last one: maybe add an access point.
        let dt = inf.data_type();
        if dt & 128 != 0 && dt & 64 == 0 && (totout == 0 || totout - last > u64::from(span)) {
            // `left` = bytes still free in the window (avail_out in zran); the
            // window is circular with its oldest byte at win_pos.
            let left = WINSIZE - win_pos;
            let mut w = Box::new([0u8; WINSIZE]);
            w[..left].copy_from_slice(&window[WINSIZE - left..]);
            w[left..].copy_from_slice(&window[..WINSIZE - left]);
            points.push(Point {
                out: totout,
                input: input.offset(),
                bits: (dt & 7) as u8,
                window: w,
            });
            last = totout;
        }
    }
    progress(total, total);

    if points.is_empty() || totout == 0 {
        return Err(GzError::Empty);
    }
    Ok(Index {
        span,
        uncompressed_size: totout,
        points,
    })
}

impl Index {
    /// Parses an index file and checks it against the image size.
    pub fn parse(data: &[u8], image_size: u64) -> Result<Self, GzError> {
        let rest = data
            .strip_prefix(INDEX_ID)
            .ok_or(GzError::BadIndex("wrong header"))?;
        if rest.len() < ACCESS_SIZE {
            return Err(GzError::BadIndex("truncated"));
        }
        let le_i32 = |b: &[u8]| i32::from_le_bytes(b[..4].try_into().unwrap());
        let le_i64 = |b: &[u8]| i64::from_le_bytes(b[..8].try_into().unwrap());
        let have = le_i32(&rest[0..]);
        let span = le_i32(&rest[16..]);
        let size = le_i64(&rest[20..]);
        let have = usize::try_from(have)
            .ok()
            .filter(|&h| h > 0)
            .ok_or(GzError::BadIndex("no access points"))?;
        let span = u32::try_from(span)
            .ok()
            .filter(|&s| s > 0)
            .ok_or(GzError::BadIndex("bad span"))?;
        let uncompressed_size = u64::try_from(size)
            .ok()
            .filter(|&s| s > 0)
            .ok_or(GzError::BadIndex("bad size"))?;
        let body = &rest[ACCESS_SIZE..];
        if have.checked_mul(POINT_SIZE) != Some(body.len()) {
            return Err(GzError::BadIndex("unexpected size"));
        }
        let mut points: Vec<Point> = Vec::with_capacity(have);
        for p in body.as_chunks::<POINT_SIZE>().0 {
            let out = u64::try_from(le_i64(&p[0..])).map_err(|_| GzError::BadIndex("bad point"))?;
            let input =
                u64::try_from(le_i64(&p[8..])).map_err(|_| GzError::BadIndex("bad point"))?;
            let bits = u8::try_from(le_i32(&p[16..]))
                .ok()
                .filter(|&b| b <= 7)
                .ok_or(GzError::BadIndex("bad point"))?;
            let ordered = points
                .last()
                .is_none_or(|prev| out > prev.out && input > prev.input);
            if !ordered
                || out >= uncompressed_size
                || input > image_size
                || (bits > 0 && input == 0)
            {
                return Err(GzError::BadIndex(
                    "access points out of order or out of range",
                ));
            }
            let mut window = Box::new([0u8; WINSIZE]);
            window.copy_from_slice(&p[20..]);
            points.push(Point {
                out,
                input,
                bits,
                window,
            });
        }
        if points[0].out != 0 {
            return Err(GzError::BadIndex("first access point is not at the start"));
        }
        Ok(Self {
            span,
            uncompressed_size,
            points,
        })
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v =
            Vec::with_capacity(INDEX_ID.len() + ACCESS_SIZE + self.points.len() * POINT_SIZE);
        v.extend_from_slice(INDEX_ID);
        let have = self.points.len() as i32;
        v.extend_from_slice(&have.to_le_bytes());
        v.extend_from_slice(&have.to_le_bytes()); // size: allocated entries, equal once built
        v.extend_from_slice(&0u64.to_le_bytes()); // list pointer, 0 on disk
        v.extend_from_slice(&(self.span as i32).to_le_bytes());
        v.extend_from_slice(&(self.uncompressed_size as i64).to_le_bytes());
        for p in &self.points {
            v.extend_from_slice(&(p.out as i64).to_le_bytes());
            v.extend_from_slice(&(p.input as i64).to_le_bytes());
            v.extend_from_slice(&i32::from(p.bits).to_le_bytes());
            v.extend_from_slice(&p.window[..]);
        }
        v
    }

    /// Writes the index through a temporary file and a rename, so a crash
    /// never leaves a half-written index behind.
    pub fn save(&self, path: &Path) -> io::Result<()> {
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(format!(".{}.part", std::process::id()));
        let tmp = std::path::PathBuf::from(tmp);
        let result = (|| {
            let mut f = File::create(&tmp)?;
            f.write_all(&self.to_bytes())?;
            f.sync_all()?;
            std::fs::rename(&tmp, path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(&tmp);
        }
        result
    }
}

/// A stream left after a read, to continue sequential reads without going
/// back to an access point (the zstate of the C++ reader).
struct Live {
    inf: Inflater,
    input: Input,
    /// Uncompressed offset of the next byte the stream produces.
    out: u64,
}

pub struct GzReader {
    file: File,
    index: Index,
    live: Option<Live>,
    discard: Box<[u8]>,
}

/// How the index was obtained.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IndexSource {
    Loaded,
    Built,
    /// Built, but saving it failed (the reader still works).
    BuiltNotSaved,
}

impl GzReader {
    /// Opens `path`, loading the index from `index_path` when it is valid and
    /// not older than the image, otherwise building and saving it.
    pub fn open(
        path: &Path,
        index_path: Option<&Path>,
        progress: impl FnMut(u64, u64) -> bool,
    ) -> Result<(Self, IndexSource), GzError> {
        let file = File::open(path)?;
        let meta = file.metadata()?;
        let size = meta.len();

        if let Some(ip) = index_path {
            if let Some(index) = Self::load_index(ip, size, meta.modified().ok()) {
                return Ok((Self::with_index(file, index), IndexSource::Loaded));
            }
        }

        let index = build_index(&file, DEFAULT_SPAN, progress)?;
        let source = match index_path.map(|ip| index.save(ip)) {
            Some(Ok(())) => IndexSource::Built,
            _ => IndexSource::BuiltNotSaved,
        };
        Ok((Self::with_index(file, index), source))
    }

    fn load_index(
        path: &Path,
        image_size: u64,
        image_mtime: Option<std::time::SystemTime>,
    ) -> Option<Index> {
        let meta = std::fs::metadata(path).ok()?;
        // An index older than the image belongs to an earlier version of it.
        if let (Some(img), Ok(idx)) = (image_mtime, meta.modified()) {
            if idx < img {
                return None;
            }
        }
        Index::parse(&std::fs::read(path).ok()?, image_size).ok()
    }

    pub fn with_index(file: File, index: Index) -> Self {
        Self {
            file,
            index,
            live: None,
            discard: vec![0; WINSIZE].into_boxed_slice(),
        }
    }

    pub fn index(&self) -> &Index {
        &self.index
    }

    pub fn uncompressed_size(&self) -> u64 {
        self.index.uncompressed_size
    }

    pub fn span(&self) -> u32 {
        self.index.span
    }

    /// Reads `buf.len()` bytes at `offset` (fewer at the end of the data).
    pub fn read(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, GzError> {
        if offset >= self.index.uncompressed_size {
            return Err(GzError::OutOfRange);
        }
        let mut live = match self.live.take() {
            Some(l) if l.out == offset => l,
            _ => self.start_at(offset)?,
        };

        // Skip to `offset`.
        while live.out < offset {
            let want = ((offset - live.out) as usize).min(self.discard.len());
            let (n, end) = inflate_some(&mut live, &self.file, &mut self.discard[..want])?;
            if end && live.out < offset {
                return Err(GzError::Zlib(z::Z_DATA_ERROR, "seeking past the end"));
            }
            if n == 0 && end {
                break;
            }
        }

        let mut done = 0;
        let mut ended = false;
        while done < buf.len() {
            let (n, end) = inflate_some(&mut live, &self.file, &mut buf[done..])?;
            done += n;
            if end {
                ended = true;
                break;
            }
        }
        if !ended {
            self.live = Some(live);
        }
        Ok(done)
    }

    /// A raw inflate stream positioned at the access point before `offset`.
    fn start_at(&self, offset: u64) -> Result<Live, GzError> {
        let points = &self.index.points;
        let i = points
            .partition_point(|p| p.out <= offset)
            .saturating_sub(1);
        let p = &points[i];
        let mut inf = Inflater::new(-15)?;
        if p.bits > 0 {
            let mut byte = [0u8];
            self.file.read_exact_at(&mut byte, p.input - 1)?;
            inf.prime(i32::from(p.bits), i32::from(byte[0] >> (8 - p.bits)))?;
        }
        inf.set_dictionary(&p.window[..])?;
        Ok(Live {
            inf,
            input: Input::new(p.input),
            out: p.out,
        })
    }
}

/// Inflates into `out` until it is full or the stream ends. Returns (bytes, ended).
fn inflate_some(live: &mut Live, file: &File, out: &mut [u8]) -> Result<(usize, bool), GzError> {
    let mut done = 0;
    while done < out.len() {
        let avail = live.input.fill(file)?;
        if avail.is_empty() {
            return Err(GzError::Zlib(z::Z_DATA_ERROR, "reading a truncated stream"));
        }
        let (ret, used, wrote) = live.inf.run(avail, &mut out[done..], z::Z_NO_FLUSH);
        live.input.consume(used);
        done += wrote;
        live.out += wrote as u64;
        match ret {
            z::Z_OK => {}
            // No progress possible with the input given; more input follows.
            z::Z_BUF_ERROR if used == 0 && wrote == 0 => {
                return Err(GzError::Zlib(ret, "inflating"));
            }
            z::Z_BUF_ERROR => {}
            z::Z_STREAM_END => return Ok((done, true)),
            code => return Err(GzError::Zlib(code, "inflating")),
        }
    }
    Ok((done, false))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::path::PathBuf;

    fn tmp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("pcsx2rs-gz-{}-{name}", std::process::id()))
    }

    /// Compressible but not trivial data.
    pub fn image(len: usize) -> Vec<u8> {
        let mut x = 0x1234_5678u32;
        (0..len)
            .map(|i| {
                if (i / 4096) % 3 == 0 {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    x as u8
                } else {
                    (i / 2048) as u8 ^ (i % 7) as u8
                }
            })
            .collect()
    }

    /// gzip-compresses with the system gzip tool, as users make these files.
    fn gzip(data: &[u8], name: &str, level: &str) -> PathBuf {
        let raw = tmp(name);
        std::fs::write(&raw, data).unwrap();
        let st = std::process::Command::new("gzip")
            .args(["-f", "-n", level])
            .arg(&raw)
            .status()
            .expect("gzip must be installed to run these tests");
        assert!(st.success());
        let mut gz = raw.into_os_string();
        gz.push(".gz");
        PathBuf::from(gz)
    }

    #[test]
    fn random_and_sequential_reads() {
        let data = image(3 * DEFAULT_SPAN as usize + 12345);
        let gz = gzip(&data, "rw", "-6");
        let idx = tmp("rw.pindex");
        let (mut r, src) = GzReader::open(&gz, Some(&idx), |_, _| true).unwrap();
        assert_eq!(src, IndexSource::Built);
        assert_eq!(r.uncompressed_size(), data.len() as u64);
        assert!(r.index().points.len() >= 3);

        // Sequential chunks, like ThreadedFileReader with chunk = span.
        let span = r.span() as usize;
        let mut buf = vec![0u8; span];
        let mut off = 0;
        while off < data.len() {
            let n = r.read(off as u64, &mut buf).unwrap();
            assert_eq!(n, span.min(data.len() - off));
            assert!(buf[..n] == data[off..off + n], "at {off}");
            off += n;
        }
        // Random reads.
        for i in 0..200u64 {
            let off = (i * 2_654_435_761) % data.len() as u64;
            let len = ((i * 977) % 70_000 + 1) as usize;
            let mut b = vec![0u8; len];
            let n = r.read(off, &mut b).unwrap();
            let end = (off as usize + len).min(data.len());
            assert_eq!(n, end - off as usize);
            assert!(b[..n] == data[off as usize..end], "random {i}");
        }
        assert!(matches!(
            r.read(data.len() as u64, &mut buf),
            Err(GzError::OutOfRange)
        ));

        // Reopen: the saved index is used and gives the same data.
        let (mut r2, src) = GzReader::open(&gz, Some(&idx), |_, _| panic!("no rebuild")).unwrap();
        assert_eq!(src, IndexSource::Loaded);
        let mut b = vec![0u8; 5000];
        r2.read(2 * DEFAULT_SPAN as u64 + 17, &mut b).unwrap();
        let s = 2 * DEFAULT_SPAN as usize + 17;
        assert!(b[..] == data[s..s + 5000]);
        for p in [&gz, &idx] {
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn index_roundtrip_and_validation() {
        let data = image(DEFAULT_SPAN as usize * 2 + 100);
        let gz = gzip(&data, "idx", "-1");
        let f = File::open(&gz).unwrap();
        let size = f.metadata().unwrap().len();
        let index = build_index(&f, DEFAULT_SPAN, |_, _| true).unwrap();
        let bytes = index.to_bytes();
        assert_eq!(
            bytes.len(),
            INDEX_ID.len() + ACCESS_SIZE + index.points.len() * POINT_SIZE
        );
        let back = Index::parse(&bytes, size).unwrap();
        assert_eq!(back.points.len(), index.points.len());
        assert_eq!(back.uncompressed_size, index.uncompressed_size);

        assert!(Index::parse(&bytes[..bytes.len() - 1], size).is_err());
        assert!(Index::parse(b"PCSX2.index.gzip.v1|", size).is_err());
        let mut bad = bytes.clone();
        bad[0] = b'X';
        assert!(Index::parse(&bad, size).is_err());
        // An access point beyond the file is rejected.
        assert!(Index::parse(&bytes, 10).is_err());
        // Points out of order.
        if index.points.len() >= 2 {
            let mut bad = bytes.clone();
            let p1 = INDEX_ID.len() + ACCESS_SIZE + POINT_SIZE;
            bad[p1..p1 + 8].copy_from_slice(&0i64.to_le_bytes());
            assert!(Index::parse(&bad, size).is_err());
        }
        // bits > 7.
        let mut bad = bytes.clone();
        let b0 = INDEX_ID.len() + ACCESS_SIZE + 16;
        bad[b0..b0 + 4].copy_from_slice(&9i32.to_le_bytes());
        assert!(Index::parse(&bad, size).is_err());

        // A stale index (older than the image) is rebuilt.
        let idx = tmp("idx.pindex");
        index.save(&idx).unwrap();
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(3600);
        File::options()
            .write(true)
            .open(&idx)
            .unwrap()
            .set_modified(old)
            .unwrap();
        let (_, src) = GzReader::open(&gz, Some(&idx), |_, _| true).unwrap();
        assert_eq!(src, IndexSource::Built);
        // A corrupt index is rebuilt too.
        std::fs::write(&idx, b"garbage").unwrap();
        let (_, src) = GzReader::open(&gz, Some(&idx), |_, _| true).unwrap();
        assert_eq!(src, IndexSource::Built);
        // Unwritable index location: still works.
        let (_, src) = GzReader::open(&gz, Some(Path::new("/nonexistent/dir/x.pindex")), |_, _| {
            true
        })
        .unwrap();
        assert_eq!(src, IndexSource::BuiltNotSaved);
        for p in [&gz, &idx] {
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn errors() {
        // Not gzip.
        let p = tmp("plain.gz");
        std::fs::write(&p, image(10_000)).unwrap();
        assert!(GzReader::open(&p, None, |_, _| true).is_err());
        // Truncated gzip.
        let data = image(500_000);
        let gz = gzip(&data, "trunc", "-6");
        let full = std::fs::read(&gz).unwrap();
        std::fs::write(&gz, &full[..full.len() / 2]).unwrap();
        assert!(GzReader::open(&gz, None, |_, _| true).is_err());
        // Cancel.
        std::fs::write(&gz, &full).unwrap();
        assert!(matches!(
            GzReader::open(&gz, None, |_, _| false),
            Err(GzError::Cancelled)
        ));
        // Corrupted body after the index was built: reads fail, no panic.
        let (mut r, _) = GzReader::open(&gz, None, |_, _| true).unwrap();
        let mut bad = full.clone();
        for b in bad[full.len() / 3..full.len() / 3 + 64].iter_mut() {
            *b ^= 0x5a;
        }
        std::fs::write(&gz, &bad).unwrap();
        let mut buf = vec![0u8; data.len()];
        let res = r.read(0, &mut buf);
        assert!(res.is_err() || buf[..] != data[..]);
        for p in [&p, &gz] {
            std::fs::remove_file(p).unwrap();
        }
    }
}
