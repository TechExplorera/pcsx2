// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Host performance helpers: Feral GameMode requests and thread timer slack.

#[cfg(target_os = "linux")]
pub mod dbus_addr;
#[cfg(target_os = "linux")]
pub mod gamemode;
#[cfg(target_os = "linux")]
pub mod timer;
