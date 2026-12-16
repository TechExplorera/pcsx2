// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Audio output backends.

pub mod layout;

#[cfg(all(target_os = "linux", feature = "pipewire"))]
pub mod pipewire;
