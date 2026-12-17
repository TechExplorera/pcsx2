// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! CHD (MAME Compressed Hunks of Data) reader on top of the `chd` crate.
//!
//! Mirrors pcsx2/CDVD/ChdFileReader.cpp: parent CHDs are looked up in the
//! same directory, the image size comes from the CD track metadata (track 1
//! only) when there is any, and precaching loads every file of the chain
//! into memory.

use std::fmt;
use std::fs::File;
use std::io::{self, Cursor, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use chd::header::Header;
use chd::Chd;

/// Same limit as the C++ reader.
const MAX_PARENTS: u32 = 32;

const TAG_CHTR: u32 = u32::from_be_bytes(*b"CHTR");
const TAG_CHT2: u32 = u32::from_be_bytes(*b"CHT2");

#[derive(Debug)]
pub enum ChdError {
    Io(io::Error),
    Chd(chd::Error),
    TooManyParents,
    ParentNotFound,
    HunkOutOfRange(u32),
    BufferTooSmall,
    Cancelled,
    /// The decoder panicked on bad data.
    Corrupt,
}

impl fmt::Display for ChdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::Chd(e) => write!(f, "{e}"),
            Self::TooManyParents => f.write_str("Too many parent files"),
            Self::ParentNotFound => {
                f.write_str("Failed to find parent CHD, it must be in the same directory.")
            }
            Self::HunkOutOfRange(h) => write!(f, "hunk {h} out of range"),
            Self::BufferTooSmall => f.write_str("destination buffer is smaller than a hunk"),
            Self::Cancelled => f.write_str("Precaching was cancelled."),
            Self::Corrupt => f.write_str("The CHD file is corrupt."),
        }
    }
}

impl From<io::Error> for ChdError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

impl From<chd::Error> for ChdError {
    fn from(e: chd::Error) -> Self {
        Self::Chd(e)
    }
}

/// Runs `f`, turning a panic in the `chd` crate (bad input it does not check)
/// into an error. The crate keeps no state across hunks that a panic could
/// leave half-updated in a harmful way; at worst the next read fails too.
fn guard<T>(f: impl FnOnce() -> Result<T, ChdError>) -> Result<T, ChdError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(Err(ChdError::Corrupt))
}

/// A file of the CHD chain: on disk until precached, then in memory.
enum Backing {
    File(File),
    Memory(Cursor<Vec<u8>>),
}

impl Read for Backing {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        match self {
            Self::File(f) => f.read(buf),
            Self::Memory(c) => c.read(buf),
        }
    }
}

impl Seek for Backing {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        match self {
            Self::File(f) => f.seek(pos),
            Self::Memory(c) => c.seek(pos),
        }
    }
}

/// Same test as IsHeaderParentCHD() in the C++ reader: a hash only counts
/// when both sides have one.
fn is_parent_of(child: &Header, parent: &Header) -> bool {
    fn matches<const N: usize>(want: Option<[u8; N]>, have: Option<[u8; N]>) -> bool {
        let want = want.unwrap_or([0; N]);
        let have = have.unwrap_or([0; N]);
        want == [0; N] || have == [0; N] || want == have
    }
    matches(child.parent_md5(), parent.md5()) && matches(child.parent_sha1(), parent.sha1())
}

fn has_chd_extension(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("chd"))
}

/// Opens `path` and, if it needs one, its parent chain.
fn open_chain(path: &Path, depth: u32) -> Result<Chd<Backing>, ChdError> {
    let mut file = File::open(path)?;
    let header = Header::try_read_header(&mut file)?;
    if !header.has_parent() {
        return Ok(Chd::open(Backing::File(file), None)?);
    }
    if depth >= MAX_PARENTS {
        return Err(ChdError::TooManyParents);
    }

    let dir = match path.parent() {
        Some(d) if !d.as_os_str().is_empty() => d.to_path_buf(),
        _ => PathBuf::from("."),
    };
    let mut candidates: Vec<PathBuf> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file() || t.is_symlink()))
        .map(|e| e.path())
        .filter(|p| has_chd_extension(p))
        .collect();
    // readdir order is arbitrary; keep the choice reproducible.
    candidates.sort();

    let mut last_err = ChdError::ParentNotFound;
    for candidate in candidates {
        let Ok(mut f) = File::open(&candidate) else {
            continue;
        };
        let Ok(parent_header) = Header::try_read_header(&mut f) else {
            continue;
        };
        // The chd crate (like libchdr) indexes parent hunks with the child's
        // hunk size, so a parent with other hunks would read garbage.
        if !is_parent_of(&header, &parent_header) || parent_header.hunk_size() != header.hunk_size()
        {
            continue;
        }
        drop(f);
        // The chd crate checks the exact hashes when given the parent, so a
        // loose match above that turns out wrong just moves on to the next file.
        let parent = match open_chain(&candidate, depth + 1) {
            Ok(p) => p,
            Err(e) => {
                last_err = e;
                continue;
            }
        };
        file.seek(SeekFrom::Start(0))?;
        match Chd::open(Backing::File(file.try_clone()?), Some(Box::new(parent))) {
            Ok(chd) => return Ok(chd),
            Err(e) => last_err = e.into(),
        }
    }
    Err(last_err)
}

/// Parses `TRACK:%d TYPE:%s SUBTYPE:%s FRAMES:%d [PREGAP:%d PGTYPE:%s PGSUB:%s POSTGAP:%d]`.
/// Returns (track, pregap + frames + postgap).
fn parse_track(text: &str, v2: bool) -> Option<(i64, u64)> {
    let keys: &[&str] = if v2 {
        &[
            "TRACK:", "TYPE:", "SUBTYPE:", "FRAMES:", "PREGAP:", "PGTYPE:", "PGSUB:", "POSTGAP:",
        ]
    } else {
        &["TRACK:", "TYPE:", "SUBTYPE:", "FRAMES:"]
    };
    let mut fields = text.split_whitespace();
    let mut values = Vec::with_capacity(keys.len());
    for key in keys {
        let v = fields.next()?.strip_prefix(key)?;
        if v.is_empty() {
            return None;
        }
        values.push(v);
    }
    let num = |i: usize| -> Option<u64> { values[i].parse::<u64>().ok() };
    let track: i64 = values[0].parse().ok()?;
    let frames = if v2 {
        num(4)?.checked_add(num(3)?)?.checked_add(num(7)?)?
    } else {
        num(3)?
    };
    Some((track, frames))
}

/// Frame count of track 1, like ChdFileReader::ParseTOC(). `None` when there
/// is no usable CD track metadata (DVD images have none).
fn toc_frames(chd: &mut Chd<Backing>) -> Option<u64> {
    let mut v1 = Vec::new();
    let mut v2 = Vec::new();
    let refs: Vec<_> = chd.metadata_refs().collect::<Result<_, _>>().ok()?;
    for r in refs {
        let tag = chd::metadata::MetadataTag::metatag(&r);
        if tag != TAG_CHT2 && tag != TAG_CHTR {
            continue;
        }
        let meta = r.read(chd.inner()).ok()?;
        let end = meta
            .value
            .iter()
            .position(|&b| b == 0)
            .unwrap_or(meta.value.len());
        let text = String::from_utf8_lossy(&meta.value[..end]).into_owned();
        if tag == TAG_CHT2 {
            v2.push(text);
        } else {
            v1.push(text);
        }
    }

    let mut total = 0u64;
    let mut found = false;
    for i in 0.. {
        let (track, frames) = if let Some(t) = v2.get(i) {
            parse_track(t, true)?
        } else if let Some(t) = v1.get(i) {
            parse_track(t, false)?
        } else {
            break;
        };
        // PCSX2 only supports one track for CDs.
        if track != 1 {
            continue;
        }
        total = total.checked_add(frames)?;
        found = true;
    }
    found.then_some(total)
}

pub struct ChdReader {
    /// Always `Some` between calls; taken apart only while precaching.
    chd: Option<Chd<Backing>>,
    hunk_bytes: u32,
    hunk_count: u32,
    unit_bytes: u32,
    total_bytes: u64,
    toc_valid: bool,
    /// Size of every file in the chain, child first.
    file_sizes: Vec<u64>,
    cmp_buf: Vec<u8>,
}

impl ChdReader {
    pub fn open(path: &Path) -> Result<Self, ChdError> {
        guard(|| Self::open_inner(path))
    }

    fn open_inner(path: &Path) -> Result<Self, ChdError> {
        let mut chd = open_chain(path, 0)?;
        let header = chd.header();
        let hunk_bytes = header.hunk_size();
        let hunk_count = header.hunk_count();
        let unit_bytes = header.unit_bytes();
        let unit_count = header.unit_count();
        if hunk_bytes == 0 || unit_bytes == 0 {
            return Err(chd::Error::InvalidParameter.into());
        }

        // The header size is padded per track (see chdman); prefer the TOC.
        let toc = toc_frames(&mut chd);
        let total_bytes = toc
            .and_then(|f| f.checked_mul(u64::from(unit_bytes)))
            .unwrap_or(u64::from(unit_bytes).saturating_mul(unit_count));

        let mut backings = take_apart(chd);
        let mut file_sizes = Vec::with_capacity(backings.len());
        for b in &mut backings {
            file_sizes.push(b.seek(SeekFrom::End(0))?);
        }

        Ok(Self {
            chd: Some(build_chain(backings)?),
            hunk_bytes,
            hunk_count,
            unit_bytes,
            total_bytes,
            toc_valid: toc.is_some(),
            file_sizes,
            cmp_buf: Vec::new(),
        })
    }

    pub fn hunk_bytes(&self) -> u32 {
        self.hunk_bytes
    }

    pub fn unit_bytes(&self) -> u32 {
        self.unit_bytes
    }

    /// Size of the image in bytes (frames from the TOC times unit size).
    pub fn total_bytes(&self) -> u64 {
        self.total_bytes
    }

    /// False when the size had to come from the header (no CD track metadata).
    pub fn toc_valid(&self) -> bool {
        self.toc_valid
    }

    pub fn hunk_count(&self) -> u32 {
        self.hunk_count
    }

    /// Sum of the sizes of the file and its parents (what precaching needs).
    pub fn file_size(&self) -> u64 {
        self.file_sizes.iter().sum()
    }

    pub fn parent_count(&self) -> usize {
        self.file_sizes.len().saturating_sub(1)
    }

    fn chd(&mut self) -> Result<&mut Chd<Backing>, ChdError> {
        // Only empty if rebuilding the chain after a failed precache failed too.
        self.chd
            .as_mut()
            .ok_or_else(|| io::Error::other("CHD reader is no longer usable").into())
    }

    /// Decompresses hunk `hunk` into the first `hunk_bytes` bytes of `dst`.
    pub fn read_hunk(&mut self, hunk: u32, dst: &mut [u8]) -> Result<usize, ChdError> {
        if hunk >= self.hunk_count {
            return Err(ChdError::HunkOutOfRange(hunk));
        }
        let len = self.hunk_bytes as usize;
        let Some(dst) = dst.get_mut(..len) else {
            return Err(ChdError::BufferTooSmall);
        };
        let mut cmp_buf = std::mem::take(&mut self.cmp_buf);
        let chd = self.chd()?;
        let result = guard(|| Ok(chd.hunk(hunk)?.read_hunk_in(&mut cmp_buf, dst)?));
        self.cmp_buf = cmp_buf;
        result.map(|_| len)
    }

    /// Loads every file of the chain into memory. `progress(done, total)`
    /// returns false to cancel; on failure the reader keeps using the files.
    pub fn precache(&mut self, mut progress: impl FnMut(u64, u64) -> bool) -> Result<(), ChdError> {
        if self.is_precached() {
            return Ok(());
        }
        let chd = self.chd.take().ok_or(ChdError::Cancelled)?;
        let mut backings = take_apart(chd);

        let total = self.file_size();
        let loaded = (|| -> Result<Vec<Vec<u8>>, ChdError> {
            let mut datas = Vec::with_capacity(backings.len());
            let mut base = 0u64;
            for b in &mut backings {
                let size = b.seek(SeekFrom::End(0))?;
                let len = usize::try_from(size)
                    .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
                let mut data = Vec::new();
                data.try_reserve_exact(len)
                    .map_err(|_| io::Error::from(io::ErrorKind::OutOfMemory))?;
                data.resize(len, 0);
                b.seek(SeekFrom::Start(0))?;
                const CHUNK: usize = 16 << 20;
                let mut done = 0usize;
                while done < len {
                    if !progress(base + done as u64, total) {
                        return Err(ChdError::Cancelled);
                    }
                    let end = (done + CHUNK).min(len);
                    let n = b.read(&mut data[done..end])?;
                    if n == 0 {
                        return Err(io::Error::from(io::ErrorKind::UnexpectedEof).into());
                    }
                    done += n;
                }
                base += size;
                datas.push(data);
            }
            progress(total, total);
            Ok(datas)
        })();

        let rebuilt = loaded.and_then(|datas| {
            build_chain(
                datas
                    .into_iter()
                    .map(|d| Backing::Memory(Cursor::new(d)))
                    .collect(),
            )
        });
        match rebuilt {
            Ok(chd) => {
                self.chd = Some(chd);
                Ok(())
            }
            Err(e) => {
                // Keep reading from the files.
                self.chd = Some(build_chain(backings)?);
                Err(e)
            }
        }
    }

    pub fn is_precached(&mut self) -> bool {
        self.chd
            .as_mut()
            .is_some_and(|c| matches!(c.inner(), Backing::Memory(_)))
    }
}

/// Splits a chain into its files, child first.
fn take_apart(chd: Chd<Backing>) -> Vec<Backing> {
    let mut out = Vec::new();
    let mut next = Some(chd);
    while let Some(c) = next {
        let (file, parent) = c.into_inner();
        out.push(file);
        next = parent.map(|p| *p);
    }
    out
}

/// Rebuilds a chain from its files, child first.
fn build_chain(backings: Vec<Backing>) -> Result<Chd<Backing>, ChdError> {
    let mut parent: Option<Box<Chd<Backing>>> = None;
    for b in backings.into_iter().rev() {
        parent = Some(Box::new(Chd::open(b, parent)?));
    }
    parent
        .map(|p| *p)
        .ok_or(ChdError::Chd(chd::Error::InvalidParameter))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Deterministic test sectors: zeros, noise and text. The fixtures in
    /// tests/data/chd were made from exactly this data with MAME's chdman
    /// (see `write_fixture_sources`).
    pub fn sector(i: u32, variant: u32) -> [u8; 2048] {
        let mut s = [0u8; 2048];
        match (i + variant) % 8 {
            0 => {}
            1 => {
                let mut x = 0x9E37_79B9u32 ^ i.wrapping_mul(0x85EB_CA6B) ^ variant;
                for b in s.iter_mut() {
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    *b = x as u8;
                }
            }
            _ => {
                let text = format!("sector {i} variant {variant} PCSX2 CHD test ");
                for (b, t) in s.iter_mut().zip(text.bytes().cycle()) {
                    *b = t;
                }
            }
        }
        s
    }

    pub const DVD_SECTORS: u32 = 160;
    pub const CD_SECTORS: u32 = 120;
    pub const CD_AUDIO_FRAMES: u32 = 40;

    pub fn dvd_image(variant: u32) -> Vec<u8> {
        (0..DVD_SECTORS)
            .flat_map(|i| {
                // The child image differs from the parent in a few sectors only.
                let v = if variant != 0 && i % 9 == 4 {
                    variant
                } else {
                    0
                };
                sector(i, v)
            })
            .collect()
    }

    pub fn cd_sector(i: u32) -> [u8; 2352] {
        let mut s = [0u8; 2352];
        s[1..11].fill(0xff);
        s[15] = 2; // mode 2
        s[24..24 + 2048].copy_from_slice(&sector(i, 0));
        s
    }

    pub fn cd_audio() -> Vec<u8> {
        (0..CD_AUDIO_FRAMES as usize * 2352)
            .map(|i| (i * 7 % 13) as u8)
            .collect()
    }

    fn data_dir() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/chd")
    }

    /// Writes the source images the fixtures are built from. Run with
    /// `PCSX2RS_CHD_SRC_DIR=dir cargo test write_fixture_sources -- --ignored`,
    /// then tests/data/chd/make.sh in that directory.
    #[test]
    #[ignore]
    fn write_fixture_sources() {
        let dir = PathBuf::from(std::env::var("PCSX2RS_CHD_SRC_DIR").unwrap());
        std::fs::write(dir.join("dvd.iso"), dvd_image(0)).unwrap();
        std::fs::write(dir.join("dvd_child.iso"), dvd_image(3)).unwrap();
        let mut cd: Vec<u8> = (0..CD_SECTORS).flat_map(cd_sector).collect();
        std::fs::write(dir.join("cd1.bin"), &cd).unwrap();
        cd.extend(cd_audio());
        std::fs::write(dir.join("cd2.bin"), &cd).unwrap();
    }

    fn open(name: &str) -> ChdReader {
        ChdReader::open(&data_dir().join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    /// Unpacks the image the way ThreadedFileReader does: total_bytes, cut into hunks.
    fn read_all(r: &mut ChdReader) -> Vec<u8> {
        let mut out = Vec::new();
        let mut buf = vec![0u8; r.hunk_bytes() as usize];
        for h in 0..r.hunk_count() {
            assert_eq!(r.read_hunk(h, &mut buf).unwrap(), buf.len());
            out.extend_from_slice(&buf);
        }
        assert!(out.len() as u64 >= r.total_bytes());
        out.truncate(r.total_bytes() as usize);
        out
    }

    #[test]
    fn tags_match_crate() {
        use chd::metadata::KnownMetadata;
        assert_eq!(TAG_CHT2, KnownMetadata::CdRomTrack2 as u32);
        assert_eq!(TAG_CHTR, KnownMetadata::CdRomTrack as u32);
    }

    #[test]
    fn dvd_codecs() {
        let want = dvd_image(0);
        for name in [
            "dvd_lzma.chd",
            "dvd_zlib.chd",
            "dvd_zstd.chd",
            "dvd_none.chd",
            "dvd_hs8k.chd",
        ] {
            let mut r = open(name);
            assert_eq!(r.unit_bytes(), 2048, "{name}");
            assert!(!r.toc_valid(), "{name}");
            assert_eq!(r.total_bytes(), want.len() as u64, "{name}");
            assert_eq!(r.parent_count(), 0);
            assert!(read_all(&mut r) == want, "{name}: data differs");
        }
    }

    #[test]
    fn dvd_child_finds_parent() {
        let mut r = open("dvd_child.chd");
        assert_eq!(r.parent_count(), 1);
        // dvd_lzma/zlib/zstd/none hold the same data, so all have the parent's
        // SHA-1 and any of them works; dvd_hs8k too but its hunk size differs.
        let own_size = std::fs::metadata(data_dir().join("dvd_child.chd"))
            .unwrap()
            .len();
        let parent_size = r.file_size() - own_size;
        let candidates: Vec<u64> = [
            "dvd_lzma.chd",
            "dvd_zlib.chd",
            "dvd_zstd.chd",
            "dvd_none.chd",
        ]
        .iter()
        .map(|n| std::fs::metadata(data_dir().join(n)).unwrap().len())
        .collect();
        assert!(candidates.contains(&parent_size), "{parent_size}");
        assert!(read_all(&mut r) == dvd_image(3));
    }

    #[test]
    fn cd_track_one_only() {
        let units = |r: &mut ChdReader| {
            let all = read_all(r);
            assert_eq!(all.len() % 2448, 0);
            all.chunks(2448).map(|u| u.to_vec()).collect::<Vec<_>>()
        };
        for name in ["cd_default.chd", "cd_zstd.chd", "cd_2track.chd"] {
            let mut r = open(name);
            assert_eq!(r.unit_bytes(), 2448, "{name}");
            assert!(r.toc_valid(), "{name}");
            // Track 1 frames only; the audio track and the header padding are left out.
            assert_eq!(r.total_bytes(), u64::from(CD_SECTORS) * 2448, "{name}");
            let u = units(&mut r);
            for (i, unit) in u.iter().enumerate() {
                assert!(unit[..2352] == cd_sector(i as u32), "{name}: sector {i}");
                assert!(unit[2352..].iter().all(|&b| b == 0), "{name}: subcode {i}");
            }
        }
        // The audio track is still in the hunks after track 1 (padded to 4 frames).
        let mut r = open("cd_2track.chd");
        let first_audio = CD_SECTORS.div_ceil(4) * 4;
        let mut buf = vec![0u8; r.hunk_bytes() as usize];
        let per_hunk = r.hunk_bytes() / 2448;
        r.read_hunk(first_audio / per_hunk, &mut buf).unwrap();
        let at = (first_audio % per_hunk) as usize * 2448;
        // chdman stores audio big-endian; compare byte-swapped.
        let mut want = cd_audio()[..2352].to_vec();
        want.chunks_mut(2).for_each(|p| p.swap(0, 1));
        assert!(buf[at..at + 2352] == want[..]);
    }

    #[test]
    fn precache_keeps_data() {
        for name in ["dvd_child.chd", "cd_default.chd"] {
            let mut r = open(name);
            let before = read_all(&mut r);
            let mut calls = 0;
            let mut last = (0, 0);
            r.precache(|d, t| {
                calls += 1;
                last = (d, t);
                true
            })
            .unwrap();
            assert!(calls > 0 && last.0 == last.1 && last.1 == r.file_size());
            assert!(r.is_precached());
            assert!(read_all(&mut r) == before, "{name}");
            r.precache(|_, _| panic!("already cached")).unwrap();
        }
    }

    #[test]
    fn precache_cancel_keeps_files() {
        let mut r = open("dvd_child.chd");
        let before = read_all(&mut r);
        assert!(matches!(r.precache(|_, _| false), Err(ChdError::Cancelled)));
        assert!(!r.is_precached());
        assert!(read_all(&mut r) == before);
    }

    #[test]
    fn errors() {
        let mut r = open("dvd_lzma.chd");
        let mut buf = vec![0u8; r.hunk_bytes() as usize];
        assert!(matches!(
            r.read_hunk(r.hunk_count(), &mut buf),
            Err(ChdError::HunkOutOfRange(_))
        ));
        assert!(matches!(
            r.read_hunk(0, &mut buf[1..]),
            Err(ChdError::BufferTooSmall)
        ));
        // Bigger buffers are fine.
        let mut big = vec![0u8; buf.len() + 100];
        assert_eq!(r.read_hunk(0, &mut big).unwrap(), buf.len());

        assert!(ChdReader::open(Path::new("/nonexistent/x.chd")).is_err());
        let tmp = std::env::temp_dir().join(format!("pcsx2rs-chd-{}", std::process::id()));
        std::fs::create_dir_all(&tmp).unwrap();
        // Child without its parent.
        std::fs::copy(data_dir().join("dvd_child.chd"), tmp.join("child.chd")).unwrap();
        let e = ChdReader::open(&tmp.join("child.chd")).err().unwrap();
        assert!(matches!(e, ChdError::ParentNotFound), "{e}");
        // CHDs with other hashes, or the right hash but another hunk size, are skipped.
        std::fs::copy(data_dir().join("cd_default.chd"), tmp.join("other.CHD")).unwrap();
        std::fs::copy(data_dir().join("dvd_hs8k.chd"), tmp.join("hs8k.chd")).unwrap();
        assert!(matches!(
            ChdReader::open(&tmp.join("child.chd")),
            Err(ChdError::ParentNotFound)
        ));
        // Right parent, upper-case extension.
        std::fs::copy(data_dir().join("dvd_lzma.chd"), tmp.join("PARENT.CHD")).unwrap();
        let mut r = ChdReader::open(&tmp.join("child.chd")).unwrap();
        assert!(read_all(&mut r) == dvd_image(3));
        // Not a CHD.
        std::fs::write(tmp.join("junk.chd"), b"not a chd at all").unwrap();
        assert!(ChdReader::open(&tmp.join("junk.chd")).is_err());
        std::fs::remove_dir_all(&tmp).unwrap();
    }

    #[test]
    fn track_metadata_parser() {
        let v2 = "TRACK:1 TYPE:MODE2_RAW SUBTYPE:NONE FRAMES:1234 PREGAP:2 PGTYPE:MODE2 PGSUB:RW POSTGAP:3";
        assert_eq!(parse_track(v2, true), Some((1, 1239)));
        assert_eq!(
            parse_track("TRACK:2 TYPE:AUDIO SUBTYPE:NONE FRAMES:10", false),
            Some((2, 10))
        );
        assert_eq!(parse_track("TRACK:1 TYPE:AUDIO SUBTYPE:NONE", false), None);
        assert_eq!(
            parse_track("TRACK:1 TYPE:X SUBTYPE:Y FRAMES:-1", false),
            None
        );
        assert_eq!(parse_track("TRACK:1 TYPE: SUBTYPE:Y FRAMES:1", false), None);
        assert_eq!(
            parse_track(&v2.replace("POSTGAP:3", "POSTGAP:x"), true),
            None
        );
    }

    /// Corrupts bytes all over small images and truncates them: opening and
    /// reading must fail cleanly, never panic out of the reader.
    #[test]
    fn corrupt_images_do_not_panic() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CORRUPT: AtomicUsize = AtomicUsize::new(0);
        let poke = |path: &Path, max_hunks: u32| {
            if let Ok(mut r) = ChdReader::open(path) {
                let mut buf = vec![0u8; r.hunk_bytes() as usize];
                for h in 0..r.hunk_count().min(max_hunks) {
                    if let Err(ChdError::Corrupt) = r.read_hunk(h, &mut buf) {
                        CORRUPT.fetch_add(1, Ordering::Relaxed);
                    }
                }
            }
        };
        // Keep the expected decoder panics from flooding the test output.
        let hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(|_| {}));
        let mut escaped = Vec::new();
        for name in [
            "dvd_lzma.chd",
            "cd_default.chd",
            "dvd_zstd.chd",
            "dvd_child.chd",
        ] {
            let orig = std::fs::read(data_dir().join(name)).unwrap();
            let tmp = std::env::temp_dir()
                .join(format!("pcsx2rs-chd-fuzz-{}-{name}", std::process::id()));
            let step = (orig.len() / 250).max(1);
            for pos in (0..orig.len()).step_by(step).chain(0..128) {
                for flip in [0xffu8, 0x80, 0x01] {
                    let mut img = orig.clone();
                    img[pos] ^= flip;
                    std::fs::write(&tmp, &img).unwrap();
                    if std::panic::catch_unwind(|| poke(&tmp, 64)).is_err() {
                        escaped.push(format!("{name}: byte {pos} ^ {flip:#x}"));
                    }
                }
            }
            for len in (0..orig.len()).step_by(step) {
                std::fs::write(&tmp, &orig[..len]).unwrap();
                if std::panic::catch_unwind(|| poke(&tmp, u32::MAX)).is_err() {
                    escaped.push(format!("{name}: cut at {len}"));
                }
            }
            let _ = std::fs::remove_file(&tmp);
        }
        std::panic::set_hook(hook);
        assert!(escaped.is_empty(), "panics escaped: {escaped:?}");
        eprintln!(
            "decoder panics turned into errors: {}",
            CORRUPT.load(Ordering::Relaxed)
        );
    }
}
