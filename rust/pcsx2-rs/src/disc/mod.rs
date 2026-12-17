// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Disc image readers.

pub mod chd;
pub mod cso;
pub mod flat;
pub mod gz;
pub mod lz4;

use std::ffi::{c_char, c_void, CStr, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

use self::chd::ChdReader;
use crate::ffi_util::write_c_string;
use cso::CsoReader;
use flat::FlatReader;
use gz::{GzReader, IndexSource};

/// Opaque handle for C.
pub struct PCSX2RsCso(CsoReader);

/// Opens a CSO (v1/v2) or ZSO image. Returns null with a message in `err` on failure.
///
/// # Safety
/// `path` must be a NUL-terminated string; `err` null or valid for `err_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_cso_open(
    path: *const c_char,
    err: *mut c_char,
    err_len: usize,
) -> *mut PCSX2RsCso {
    if path.is_null() {
        write_c_string(err, err_len, "No path given.");
        return std::ptr::null_mut();
    }
    let path = Path::new(OsStr::from_bytes(CStr::from_ptr(path).to_bytes()));
    match CsoReader::open(path) {
        Ok(r) => Box::into_raw(Box::new(PCSX2RsCso(r))),
        Err(e) => {
            write_c_string(err, err_len, &e.to_string());
            std::ptr::null_mut()
        }
    }
}

/// # Safety
/// `cso` must be null or a handle from `pcsx2rs_cso_open`, not used afterwards.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_cso_close(cso: *mut PCSX2RsCso) {
    if !cso.is_null() {
        drop(Box::from_raw(cso));
    }
}

/// # Safety
/// `cso` must be a valid handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_cso_frame_size(cso: *const PCSX2RsCso) -> u32 {
    cso.as_ref().map_or(0, |c| c.0.header().frame_size)
}

/// Size of the uncompressed image in bytes.
///
/// # Safety
/// `cso` must be a valid handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_cso_total_bytes(cso: *const PCSX2RsCso) -> u64 {
    cso.as_ref().map_or(0, |c| c.0.header().total_bytes)
}

/// Size of the compressed file in bytes (what precaching needs).
///
/// # Safety
/// `cso` must be a valid handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_cso_file_size(cso: *const PCSX2RsCso) -> u64 {
    cso.as_ref().map_or(0, |c| c.0.file_size())
}

/// Reads frame `frame` into `dst` (at least frame_size bytes). Returns the
/// number of valid bytes, or -1 with a message in `err`.
///
/// # Safety
/// `cso` must be a valid handle, `dst` valid for `dst_len` bytes, `err` null
/// or valid for `err_len` bytes. Not thread-safe per handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_cso_read_frame(
    cso: *mut PCSX2RsCso,
    frame: u32,
    dst: *mut c_void,
    dst_len: usize,
    err: *mut c_char,
    err_len: usize,
) -> i32 {
    let Some(c) = cso.as_mut() else { return -1 };
    if dst.is_null() {
        write_c_string(err, err_len, "No destination buffer.");
        return -1;
    }
    let dst = std::slice::from_raw_parts_mut(dst.cast::<u8>(), dst_len);
    match c.0.read_frame(frame, dst) {
        Ok(n) => n as i32,
        Err(e) => {
            write_c_string(err, err_len, &e.to_string());
            -1
        }
    }
}

/// Progress callback: return false to cancel.
pub type ProgressCallback = extern "C" fn(userdata: *mut c_void, done: u64, total: u64) -> bool;

/// Loads the whole compressed file into memory.
///
/// # Safety
/// `cso` must be a valid handle; `err` null or valid for `err_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_cso_precache(
    cso: *mut PCSX2RsCso,
    progress: Option<ProgressCallback>,
    userdata: *mut c_void,
    err: *mut c_char,
    err_len: usize,
) -> bool {
    let Some(c) = cso.as_mut() else { return false };
    let result =
        c.0.precache(|done, total| progress.is_none_or(|cb| cb(userdata, done, total)));
    match result {
        Ok(()) => true,
        Err(e) => {
            write_c_string(err, err_len, &e.to_string());
            false
        }
    }
}

/// Opaque CHD handle for C.
pub struct PCSX2RsChd(ChdReader);

/// Opens a CHD image, finding parent CHDs in the same directory. Returns null
/// with a message in `err` on failure.
///
/// # Safety
/// `path` must be a NUL-terminated string; `err` null or valid for `err_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_chd_open(
    path: *const c_char,
    err: *mut c_char,
    err_len: usize,
) -> *mut PCSX2RsChd {
    if path.is_null() {
        write_c_string(err, err_len, "No path given.");
        return std::ptr::null_mut();
    }
    let path = Path::new(OsStr::from_bytes(CStr::from_ptr(path).to_bytes()));
    match ChdReader::open(path) {
        Ok(r) => Box::into_raw(Box::new(PCSX2RsChd(r))),
        Err(e) => {
            write_c_string(err, err_len, &e.to_string());
            std::ptr::null_mut()
        }
    }
}

/// # Safety
/// `chd` must be null or a handle from `pcsx2rs_chd_open`, not used afterwards.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_chd_close(chd: *mut PCSX2RsChd) {
    if !chd.is_null() {
        drop(Box::from_raw(chd));
    }
}

/// Bytes per hunk (the unit `pcsx2rs_chd_read_hunk` reads).
///
/// # Safety
/// `chd` must be a valid handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_chd_hunk_bytes(chd: *const PCSX2RsChd) -> u32 {
    chd.as_ref().map_or(0, |c| c.0.hunk_bytes())
}

/// Bytes per sector as stored (2448 for CD images, 2048 for DVD images).
///
/// # Safety
/// `chd` must be a valid handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_chd_unit_bytes(chd: *const PCSX2RsChd) -> u32 {
    chd.as_ref().map_or(0, |c| c.0.unit_bytes())
}

/// Image size in bytes. From the CD track metadata when present, otherwise
/// from the header (see `pcsx2rs_chd_toc_valid`).
///
/// # Safety
/// `chd` must be a valid handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_chd_total_bytes(chd: *const PCSX2RsChd) -> u64 {
    chd.as_ref().map_or(0, |c| c.0.total_bytes())
}

/// Whether the size came from CD track metadata.
///
/// # Safety
/// `chd` must be a valid handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_chd_toc_valid(chd: *const PCSX2RsChd) -> bool {
    chd.as_ref().is_some_and(|c| c.0.toc_valid())
}

/// Number of parent CHDs that were opened.
///
/// # Safety
/// `chd` must be a valid handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_chd_parent_count(chd: *const PCSX2RsChd) -> u32 {
    chd.as_ref().map_or(0, |c| c.0.parent_count() as u32)
}

/// Combined size of the file and its parents (what precaching needs).
///
/// # Safety
/// `chd` must be a valid handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_chd_file_size(chd: *const PCSX2RsChd) -> u64 {
    chd.as_ref().map_or(0, |c| c.0.file_size())
}

/// Decompresses hunk `hunk` into `dst` (at least hunk_bytes long). Returns
/// hunk_bytes, or -1 with a message in `err`.
///
/// # Safety
/// `chd` must be a valid handle, `dst` valid for `dst_len` bytes, `err` null
/// or valid for `err_len` bytes. Not thread-safe per handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_chd_read_hunk(
    chd: *mut PCSX2RsChd,
    hunk: u32,
    dst: *mut c_void,
    dst_len: usize,
    err: *mut c_char,
    err_len: usize,
) -> i32 {
    let Some(c) = chd.as_mut() else { return -1 };
    if dst.is_null() {
        write_c_string(err, err_len, "No destination buffer.");
        return -1;
    }
    let dst = std::slice::from_raw_parts_mut(dst.cast::<u8>(), dst_len);
    match c.0.read_hunk(hunk, dst) {
        Ok(n) => i32::try_from(n).unwrap_or(-1),
        Err(e) => {
            write_c_string(err, err_len, &e.to_string());
            -1
        }
    }
}

/// Loads the file and its parents into memory.
///
/// # Safety
/// `chd` must be a valid handle; `err` null or valid for `err_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_chd_precache(
    chd: *mut PCSX2RsChd,
    progress: Option<ProgressCallback>,
    userdata: *mut c_void,
    err: *mut c_char,
    err_len: usize,
) -> bool {
    let Some(c) = chd.as_mut() else { return false };
    let result =
        c.0.precache(|done, total| progress.is_none_or(|cb| cb(userdata, done, total)));
    match result {
        Ok(()) => true,
        Err(e) => {
            write_c_string(err, err_len, &e.to_string());
            false
        }
    }
}

/// Opaque handle for uncompressed images.
pub struct PCSX2RsFlat(FlatReader);

/// Opens an uncompressed image. Returns null with a message in `err` on failure.
///
/// # Safety
/// `path` must be a NUL-terminated string; `err` null or valid for `err_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_flat_open(
    path: *const c_char,
    err: *mut c_char,
    err_len: usize,
) -> *mut PCSX2RsFlat {
    if path.is_null() {
        write_c_string(err, err_len, "No path given.");
        return std::ptr::null_mut();
    }
    let path = Path::new(OsStr::from_bytes(CStr::from_ptr(path).to_bytes()));
    match FlatReader::open(path) {
        Ok(r) => Box::into_raw(Box::new(PCSX2RsFlat(r))),
        Err(e) => {
            write_c_string(err, err_len, &e.to_string());
            std::ptr::null_mut()
        }
    }
}

/// # Safety
/// `flat` must be null or a handle from `pcsx2rs_flat_open`, not used afterwards.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_flat_close(flat: *mut PCSX2RsFlat) {
    if !flat.is_null() {
        drop(Box::from_raw(flat));
    }
}

/// File size in bytes.
///
/// # Safety
/// `flat` must be a valid handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_flat_size(flat: *const PCSX2RsFlat) -> u64 {
    flat.as_ref().map_or(0, |f| f.0.size())
}

/// Reads chunk `chunk` (PCSX2RS_FLAT_CHUNK_SIZE bytes, the last one shorter)
/// into `dst`. Returns its length, or -1 with a message in `err`.
///
/// # Safety
/// `flat` must be a valid handle, `dst` valid for `dst_len` bytes, `err` null
/// or valid for `err_len` bytes. Not thread-safe per handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_flat_read_chunk(
    flat: *const PCSX2RsFlat,
    chunk: u64,
    dst: *mut c_void,
    dst_len: usize,
    err: *mut c_char,
    err_len: usize,
) -> i32 {
    let Some(f) = flat.as_ref() else { return -1 };
    if dst.is_null() {
        write_c_string(err, err_len, "No destination buffer.");
        return -1;
    }
    let dst = std::slice::from_raw_parts_mut(dst.cast::<u8>(), dst_len);
    match f.0.read_chunk(chunk, dst) {
        Ok(n) => n as i32,
        Err(e) => {
            write_c_string(err, err_len, &e.to_string());
            -1
        }
    }
}

/// Loads the whole file into memory.
///
/// # Safety
/// `flat` must be a valid handle; `err` null or valid for `err_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_flat_precache(
    flat: *mut PCSX2RsFlat,
    progress: Option<ProgressCallback>,
    userdata: *mut c_void,
    err: *mut c_char,
    err_len: usize,
) -> bool {
    let Some(f) = flat.as_mut() else { return false };
    let result =
        f.0.precache(|done, total| progress.is_none_or(|cb| cb(userdata, done, total)));
    match result {
        Ok(()) => true,
        Err(e) => {
            write_c_string(err, err_len, &e.to_string());
            false
        }
    }
}

/// Opaque handle for gzip images.
pub struct PCSX2RsGz(GzReader);

/// `*source` after `pcsx2rs_gz_open`.
pub const GZ_INDEX_LOADED: i32 = 0;
pub const GZ_INDEX_BUILT: i32 = 1;
pub const GZ_INDEX_BUILT_NOT_SAVED: i32 = 2;

/// Opens a gzip image. Loads the access index from `index_path` when it is
/// valid and not older than the image; otherwise builds it (inflating the
/// whole file, reported through `progress`) and saves it there. `index_path`
/// may be null to never touch the disk. Returns null with a message in `err`
/// on failure.
///
/// # Safety
/// `path` and `index_path` (if not null) must be NUL-terminated strings,
/// `source` null or valid, `err` null or valid for `err_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_gz_open(
    path: *const c_char,
    index_path: *const c_char,
    progress: Option<ProgressCallback>,
    userdata: *mut c_void,
    source: *mut i32,
    err: *mut c_char,
    err_len: usize,
) -> *mut PCSX2RsGz {
    if path.is_null() {
        write_c_string(err, err_len, "No path given.");
        return std::ptr::null_mut();
    }
    let path = Path::new(OsStr::from_bytes(CStr::from_ptr(path).to_bytes()));
    let index_path = (!index_path.is_null())
        .then(|| Path::new(OsStr::from_bytes(CStr::from_ptr(index_path).to_bytes())));
    let result = GzReader::open(path, index_path, |done, total| {
        progress.is_none_or(|cb| cb(userdata, done, total))
    });
    match result {
        Ok((r, src)) => {
            if let Some(s) = source.as_mut() {
                *s = match src {
                    IndexSource::Loaded => GZ_INDEX_LOADED,
                    IndexSource::Built => GZ_INDEX_BUILT,
                    IndexSource::BuiltNotSaved => GZ_INDEX_BUILT_NOT_SAVED,
                };
            }
            Box::into_raw(Box::new(PCSX2RsGz(r)))
        }
        Err(e) => {
            write_c_string(err, err_len, &e.to_string());
            std::ptr::null_mut()
        }
    }
}

/// # Safety
/// `gz` must be null or a handle from `pcsx2rs_gz_open`, not used afterwards.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_gz_close(gz: *mut PCSX2RsGz) {
    if !gz.is_null() {
        drop(Box::from_raw(gz));
    }
}

/// Uncompressed size in bytes.
///
/// # Safety
/// `gz` must be a valid handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_gz_size(gz: *const PCSX2RsGz) -> u64 {
    gz.as_ref().map_or(0, |g| g.0.uncompressed_size())
}

/// Distance between access points; a good read size.
///
/// # Safety
/// `gz` must be a valid handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_gz_span(gz: *const PCSX2RsGz) -> u32 {
    gz.as_ref().map_or(0, |g| g.0.span())
}

/// Reads up to `len` bytes at `offset`. Returns the number read (short only
/// at the end of the data), or -1 with a message in `err`.
///
/// # Safety
/// `gz` must be a valid handle, `dst` valid for `len` bytes (len <= INT32_MAX),
/// `err` null or valid for `err_len` bytes. Not thread-safe per handle.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_gz_read(
    gz: *mut PCSX2RsGz,
    offset: u64,
    dst: *mut c_void,
    len: usize,
    err: *mut c_char,
    err_len: usize,
) -> i32 {
    let Some(g) = gz.as_mut() else { return -1 };
    if dst.is_null() || len > i32::MAX as usize {
        write_c_string(err, err_len, "Bad destination buffer.");
        return -1;
    }
    let dst = std::slice::from_raw_parts_mut(dst.cast::<u8>(), len);
    match g.0.read(offset, dst) {
        Ok(n) => n as i32,
        Err(e) => {
            write_c_string(err, err_len, &e.to_string());
            -1
        }
    }
}

#[cfg(test)]
mod tests {
    use super::cso::writer::{build, Choice};
    use super::cso::Format;
    use super::*;
    use std::ffi::CString;

    #[test]
    fn flat_chunk_size_matches_header() {
        let h = include_str!("../../include/pcsx2_rs.h");
        assert!(h.contains(&format!(
            "#define PCSX2RS_FLAT_CHUNK_SIZE {}u",
            flat::CHUNK_SIZE
        )));
    }

    #[test]
    fn gz_constants_match_header() {
        let h = include_str!("../../include/pcsx2_rs.h");
        for (name, v) in [
            ("LOADED", GZ_INDEX_LOADED),
            ("BUILT", GZ_INDEX_BUILT),
            ("BUILT_NOT_SAVED", GZ_INDEX_BUILT_NOT_SAVED),
        ] {
            assert!(
                h.contains(&format!("#define PCSX2RS_GZ_INDEX_{name} {v}\n")),
                "{name}"
            );
        }
    }

    #[test]
    fn ffi_roundtrip() {
        let data: Vec<u8> = (0..2048 * 5 + 7).map(|i| (i % 251) as u8).collect();
        let img = build(Format::CsoV2, &data, 2048, 1, Choice::Auto);
        let path = std::env::temp_dir().join(format!("pcsx2rs-ffi-{}.cso", std::process::id()));
        std::fs::write(&path, img).unwrap();
        let cpath = CString::new(path.as_os_str().as_bytes()).unwrap();

        unsafe {
            let mut err = [0 as c_char; 128];
            let h = pcsx2rs_cso_open(cpath.as_ptr(), err.as_mut_ptr(), err.len());
            assert!(!h.is_null());
            assert_eq!(pcsx2rs_cso_frame_size(h), 2048);
            assert_eq!(pcsx2rs_cso_total_bytes(h), data.len() as u64);

            extern "C" fn cb(ud: *mut c_void, _: u64, _: u64) -> bool {
                unsafe { *ud.cast::<u32>() += 1 };
                true
            }
            let mut calls = 0u32;
            assert!(pcsx2rs_cso_precache(
                h,
                Some(cb),
                (&raw mut calls).cast(),
                err.as_mut_ptr(),
                err.len()
            ));
            assert!(calls > 0);

            let mut out = Vec::new();
            let mut buf = vec![0u8; 2048];
            for f in 0..6 {
                let n = pcsx2rs_cso_read_frame(
                    h,
                    f,
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                    err.as_mut_ptr(),
                    err.len(),
                );
                assert!(n > 0);
                out.extend_from_slice(&buf[..n as usize]);
            }
            out.truncate(data.len());
            assert_eq!(out, data);
            assert_eq!(
                pcsx2rs_cso_read_frame(
                    h,
                    6,
                    buf.as_mut_ptr().cast(),
                    buf.len(),
                    err.as_mut_ptr(),
                    err.len()
                ),
                -1
            );
            assert!(CStr::from_ptr(err.as_ptr())
                .to_str()
                .unwrap()
                .contains("out of range"));
            pcsx2rs_cso_close(h);

            let missing = CString::new("/nonexistent/x.cso").unwrap();
            assert!(pcsx2rs_cso_open(missing.as_ptr(), err.as_mut_ptr(), err.len()).is_null());
            assert!(pcsx2rs_cso_open(std::ptr::null(), std::ptr::null_mut(), 0).is_null());
            pcsx2rs_cso_close(std::ptr::null_mut());
        }
        std::fs::remove_file(path).unwrap();
    }
}
