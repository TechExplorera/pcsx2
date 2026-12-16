// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Small helpers shared by the FFI entry points.

use std::ffi::{c_char, CStr};

/// Copies `msg` into a caller-provided C buffer, truncating on a UTF-8 boundary
/// and always NUL-terminating. Does nothing if `buf` is null or `len` is 0.
///
/// # Safety
/// `buf` must be null or valid for writes of `len` bytes.
pub unsafe fn write_c_string(buf: *mut c_char, len: usize, msg: &str) {
    if buf.is_null() || len == 0 {
        return;
    }
    let mut n = msg.len().min(len - 1);
    while n > 0 && !msg.is_char_boundary(n) {
        n -= 1;
    }
    std::ptr::copy_nonoverlapping(msg.as_ptr(), buf.cast::<u8>(), n);
    *buf.add(n) = 0;
}

/// Converts a nullable C string into an optional `&str`; empty and non-UTF-8
/// strings map to `None`.
///
/// # Safety
/// `ptr` must be null or point to a NUL-terminated string that outlives `'a`.
pub unsafe fn opt_str<'a>(ptr: *const c_char) -> Option<&'a str> {
    if ptr.is_null() {
        return None;
    }
    CStr::from_ptr(ptr).to_str().ok().filter(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_truncates_and_terminates() {
        let mut buf = [0x7f as c_char; 6];
        unsafe { write_c_string(buf.as_mut_ptr(), buf.len(), "hello world") };
        let s = unsafe { CStr::from_ptr(buf.as_ptr()) };
        assert_eq!(s.to_str().unwrap(), "hello");
    }

    #[test]
    fn write_respects_utf8_boundary() {
        // "ñ" is two bytes; a 3-byte buffer only fits "a" + NUL without splitting it.
        let mut buf = [0 as c_char; 3];
        unsafe { write_c_string(buf.as_mut_ptr(), buf.len(), "añ") };
        let s = unsafe { CStr::from_ptr(buf.as_ptr()) };
        assert_eq!(s.to_str().unwrap(), "a");
    }

    #[test]
    fn write_null_is_noop() {
        unsafe { write_c_string(std::ptr::null_mut(), 10, "x") };
    }

    #[test]
    fn opt_str_handles_null_and_empty() {
        assert_eq!(unsafe { opt_str(std::ptr::null()) }, None);
        assert_eq!(unsafe { opt_str(c"".as_ptr()) }, None);
        assert_eq!(unsafe { opt_str(c"dev".as_ptr()) }, Some("dev"));
    }
}
