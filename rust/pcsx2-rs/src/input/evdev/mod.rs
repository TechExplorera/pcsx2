// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Native Linux evdev controller source with hotplug and rumble.
//!
//! - [`caps`]: capabilities -> binding layout (pure).
//! - [`binding`]: binding strings and generic mapping (pure).
//! - [`device`]: one /dev/input/eventN node.
//! - [`manager`]: slots, scanning, inotify hotplug.
//!
//! The C interface below is what `pcsx2/Input/EvdevInputSource.cpp` uses.
//! Events are collected first and delivered afterwards, so the C++ callback may
//! call back into this module (e.g. to set rumble) without aliasing.

pub mod binding;
pub mod caps;
pub mod codes;
pub mod device;
pub mod manager;

use std::ffi::{c_char, c_void};
use std::path::Path;

use binding::{
    format_binding, generic_mapping, parse_binding, parse_device, Binding, Modifier, Motor,
};
use device::Event;
use manager::Manager;

use crate::ffi_util::{opt_str, write_c_string};

/// Must match `PCSX2RsEvdevEvent` in pcsx2_rs.h.
#[repr(C)]
pub struct FfiEvent {
    /// 0 = connected, 1 = disconnected, 2 = button, 3 = axis
    pub kind: u32,
    pub slot: u32,
    pub index: u32,
    pub value: f32,
}

pub type EventCallback = unsafe extern "C" fn(userdata: *mut c_void, event: *const FfiEvent);
pub type MappingCallback =
    unsafe extern "C" fn(userdata: *mut c_void, generic: u8, binding: *const c_char);

/// Must match `PCSX2RsEvdevDeviceInfo` in pcsx2_rs.h.
#[repr(C)]
pub struct FfiDeviceInfo {
    pub name: [c_char; 128],
    /// `InputLayout` value (0 = unknown).
    pub layout: u8,
    pub rumble: bool,
    pub num_buttons: u32,
    pub num_axes: u32,
    pub num_hats: u32,
}

/// Must match `PCSX2RsEvdevBinding` in pcsx2_rs.h.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct FfiBinding {
    pub slot: u32,
    /// 0 = button (hats included), 1 = axis, 2 = motor
    pub kind: u32,
    /// Button/axis index, or 0 = large motor / 1 = small motor.
    pub index: u32,
    /// `InputModifier` value.
    pub modifier: u8,
    pub invert: bool,
}

impl FfiBinding {
    fn from_binding(slot: u32, b: Binding) -> Self {
        match b {
            Binding::Button(index) => Self {
                slot,
                kind: 0,
                index,
                ..Default::default()
            },
            Binding::Axis {
                index,
                modifier,
                invert,
            } => Self {
                slot,
                kind: 1,
                index,
                modifier: modifier as u8,
                invert,
            },
            Binding::Motor(m) => Self {
                slot,
                kind: 2,
                index: m as u32,
                ..Default::default()
            },
        }
    }

    fn to_binding(self) -> Option<Binding> {
        Some(match self.kind {
            0 => Binding::Button(self.index),
            1 => Binding::Axis {
                index: self.index,
                modifier: match self.modifier {
                    0 => Modifier::None,
                    1 => Modifier::Negate,
                    2 => Modifier::FullAxis,
                    _ => return None,
                },
                invert: self.invert,
            },
            2 => Binding::Motor(match self.index {
                0 => Motor::Large,
                1 => Motor::Small,
                _ => return None,
            }),
            _ => return None,
        })
    }
}

fn deliver(events: Vec<Event>, cb: Option<EventCallback>, userdata: *mut c_void) {
    let Some(cb) = cb else { return };
    for e in events {
        let ev = match e {
            Event::Connected { slot } => FfiEvent {
                kind: 0,
                slot,
                index: 0,
                value: 0.0,
            },
            Event::Disconnected { slot } => FfiEvent {
                kind: 1,
                slot,
                index: 0,
                value: 0.0,
            },
            Event::Button {
                slot,
                index,
                pressed,
            } => FfiEvent {
                kind: 2,
                slot,
                index,
                value: if pressed { 1.0 } else { 0.0 },
            },
            Event::Axis { slot, index, value } => FfiEvent {
                kind: 3,
                slot,
                index,
                value,
            },
        };
        // SAFETY: the caller guarantees cb/userdata are valid.
        unsafe { cb(userdata, &ev) };
    }
}

/// # Safety
/// `ptr` must be valid for `len` bytes (or null with len 0).
unsafe fn str_from(ptr: *const c_char, len: usize) -> Option<&'static str> {
    if ptr.is_null() {
        return (len == 0).then_some("");
    }
    std::str::from_utf8(std::slice::from_raw_parts(ptr.cast::<u8>(), len)).ok()
}

/// Opens all controllers. `dir` may be null for /dev/input. Connected events go to `cb`.
///
/// # Safety
/// `dir` must be null or a valid C string; `cb`/`userdata` valid for the call.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_evdev_create(
    dir: *const c_char,
    cb: Option<EventCallback>,
    userdata: *mut c_void,
) -> *mut Manager {
    let dir = opt_str(dir).unwrap_or("/dev/input");
    let mut events = Vec::new();
    let m = Box::into_raw(Box::new(Manager::new(Path::new(dir), &mut events)));
    deliver(events, cb, userdata);
    m
}

/// Closes all devices without reporting events.
///
/// # Safety
/// `m` must be null or from [`pcsx2rs_evdev_create`].
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_evdev_destroy(m: *mut Manager) {
    if !m.is_null() {
        drop(Box::from_raw(m));
    }
}

/// Reads hotplug and input events and delivers them to `cb`.
///
/// # Safety
/// As [`pcsx2rs_evdev_create`].
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_evdev_poll(
    m: *mut Manager,
    cb: Option<EventCallback>,
    userdata: *mut c_void,
) {
    let Some(m) = m.as_mut() else { return };
    let mut events = Vec::new();
    m.poll(&mut events);
    deliver(events, cb, userdata);
}

/// Opens newly available controllers. Returns true if any was added.
///
/// # Safety
/// As [`pcsx2rs_evdev_create`].
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_evdev_rescan(
    m: *mut Manager,
    cb: Option<EventCallback>,
    userdata: *mut c_void,
) -> bool {
    let Some(m) = m.as_mut() else { return false };
    let mut events = Vec::new();
    let added = m.scan(&mut events);
    deliver(events, cb, userdata);
    added
}

/// Writes up to `max` occupied slots into `out`; returns the total number of devices.
///
/// # Safety
/// `out` must be valid for `max` elements.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_evdev_slots(m: *const Manager, out: *mut u32, max: u32) -> u32 {
    let Some(m) = m.as_ref() else { return 0 };
    let mut n = 0u32;
    for (slot, _) in m.devices() {
        if n < max && !out.is_null() {
            *out.add(n as usize) = slot;
        }
        n += 1;
    }
    n
}

/// # Safety
/// `info` must be valid for writes.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_evdev_device_info(
    m: *const Manager,
    slot: u32,
    info: *mut FfiDeviceInfo,
) -> bool {
    let (Some(m), Some(info)) = (m.as_ref(), info.as_mut()) else {
        return false;
    };
    let Some(d) = m.device(slot) else {
        return false;
    };
    write_c_string(info.name.as_mut_ptr(), info.name.len(), d.name());
    info.layout = d.layout.family.map_or(0, |f| f as u8);
    info.rumble = d.can_rumble();
    info.num_buttons = d.layout.buttons.len() as u32;
    info.num_axes = d.layout.axes.len() as u32;
    info.num_hats = d.layout.hats.len() as u32;
    true
}

/// Calls `cb` with each (GenericInputBinding, full binding string) for gamepads.
///
/// # Safety
/// `cb`/`userdata` valid for the call.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_evdev_generic_mapping(
    m: *const Manager,
    slot: u32,
    cb: Option<MappingCallback>,
    userdata: *mut c_void,
) -> bool {
    let (Some(m), Some(cb)) = (m.as_ref(), cb) else {
        return false;
    };
    let Some(d) = m.device(slot) else {
        return false;
    };
    let mapping = generic_mapping(&d.layout);
    for (g, b) in &mapping {
        let s = std::ffi::CString::new(format_binding(slot, *b, false, true))
            .expect("no NUL in bindings");
        cb(userdata, *g as u8, s.as_ptr());
    }
    !mapping.is_empty()
}

/// Sets rumble for a slot (0..1). Returns false if the device is gone or the kernel rejected it.
///
/// # Safety
/// `m` must be null or from [`pcsx2rs_evdev_create`].
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_evdev_set_rumble(
    m: *mut Manager,
    slot: u32,
    large: f32,
    small: f32,
) -> bool {
    let Some(d) = m.as_mut().and_then(|m| m.device_mut(slot)) else {
        return false;
    };
    d.set_rumble(large, small)
        .map_err(|e| eprintln!("[Evdev] rumble failed on slot {slot}: {e}"))
        .is_ok()
}

/// Parses `device` ("Evdev-N") and `binding` ("Button3", "-Axis1~", "Hat0Up", "LargeMotor").
///
/// # Safety
/// Pointers valid for their lengths; `out` valid for writes.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_evdev_parse_binding(
    device: *const c_char,
    device_len: usize,
    binding: *const c_char,
    binding_len: usize,
    out: *mut FfiBinding,
) -> bool {
    let (Some(device), Some(binding), Some(out)) = (
        str_from(device, device_len),
        str_from(binding, binding_len),
        out.as_mut(),
    ) else {
        return false;
    };
    let (Some(slot), Some(b)) = (parse_device(device), parse_binding(binding)) else {
        return false;
    };
    *out = FfiBinding::from_binding(slot, b);
    true
}

/// Formats a binding into `buf`. Returns false for an invalid binding.
///
/// # Safety
/// `binding` valid; `buf` valid for `len` bytes.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_evdev_format_binding(
    binding: *const FfiBinding,
    display: bool,
    keep_invert: bool,
    buf: *mut c_char,
    len: usize,
) -> bool {
    let Some(b) = binding.as_ref() else {
        return false;
    };
    let Some(parsed) = b.to_binding() else {
        return false;
    };
    write_c_string(
        buf,
        len,
        &format_binding(b.slot, parsed, display, keep_invert),
    );
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    #[test]
    fn ffi_binding_roundtrip() {
        for s in [
            "Button7",
            "+Axis2",
            "-Axis0~",
            "FullAxis3",
            "Hat0Left",
            "SmallMotor",
        ] {
            let dev = "Evdev-4";
            let mut b = FfiBinding::default();
            assert!(unsafe {
                pcsx2rs_evdev_parse_binding(
                    dev.as_ptr().cast(),
                    dev.len(),
                    s.as_ptr().cast(),
                    s.len(),
                    &mut b,
                )
            });
            assert_eq!(b.slot, 4);
            let mut buf = [0 as c_char; 64];
            assert!(unsafe {
                pcsx2rs_evdev_format_binding(&b, false, true, buf.as_mut_ptr(), buf.len())
            });
            assert_eq!(
                unsafe { CStr::from_ptr(buf.as_ptr()) }.to_str().unwrap(),
                format!("{dev}/{s}")
            );
        }
    }

    #[test]
    fn ffi_rejects_invalid() {
        let mut b = FfiBinding::default();
        let (d, s) = ("SDL-0", "Button1");
        assert!(!unsafe {
            pcsx2rs_evdev_parse_binding(
                d.as_ptr().cast(),
                d.len(),
                s.as_ptr().cast(),
                s.len(),
                &mut b,
            )
        });
        let bad = FfiBinding {
            kind: 9,
            ..Default::default()
        };
        let mut buf = [0 as c_char; 8];
        assert!(!unsafe {
            pcsx2rs_evdev_format_binding(&bad, false, false, buf.as_mut_ptr(), buf.len())
        });
        // non-UTF-8 input
        let raw = [0xffu8, 0xfe];
        assert!(!unsafe {
            pcsx2rs_evdev_parse_binding(raw.as_ptr().cast(), 2, s.as_ptr().cast(), s.len(), &mut b)
        });
    }

    #[test]
    fn ffi_null_safety() {
        unsafe {
            pcsx2rs_evdev_poll(std::ptr::null_mut(), None, std::ptr::null_mut());
            pcsx2rs_evdev_destroy(std::ptr::null_mut());
            assert!(!pcsx2rs_evdev_set_rumble(std::ptr::null_mut(), 0, 1.0, 1.0));
            assert_eq!(
                pcsx2rs_evdev_slots(std::ptr::null(), std::ptr::null_mut(), 0),
                0
            );
        }
    }

    #[test]
    fn create_on_empty_dir_and_poll() {
        let dir = std::env::temp_dir().join(format!("pcsx2rs-ffi-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let c = std::ffi::CString::new(dir.to_str().unwrap()).unwrap();
        unsafe {
            let m = pcsx2rs_evdev_create(c.as_ptr(), None, std::ptr::null_mut());
            assert!(!m.is_null());
            pcsx2rs_evdev_poll(m, None, std::ptr::null_mut());
            assert_eq!(pcsx2rs_evdev_slots(m, std::ptr::null_mut(), 0), 0);
            pcsx2rs_evdev_destroy(m);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
