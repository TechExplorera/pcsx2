// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Rust components for PCSX2 (Linux only).
//!
//! This crate is linked statically into the PCSX2 core library. Every symbol
//! exported to C++ is prefixed with `pcsx2rs_` and declared in
//! `include/pcsx2_rs.h`. Keep both in sync.

pub mod audio;
#[cfg(target_os = "linux")]
pub mod disc;
pub mod ffi_util;
pub mod input;
pub mod perf;

/// ABI version of the C interface. Bump whenever `pcsx2_rs.h` changes incompatibly.
pub const ABI_VERSION: u32 = 5;

/// Returns the ABI version, so the C++ side can verify it links against a matching crate.
#[no_mangle]
pub extern "C" fn pcsx2rs_abi_version() -> u32 {
    ABI_VERSION
}
