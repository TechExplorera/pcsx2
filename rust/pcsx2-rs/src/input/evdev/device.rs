// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! One opened evdev node: capability queries, event decoding and force feedback.

use std::ffi::c_void;
use std::io;
use std::mem::size_of;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::path::{Path, PathBuf};

use super::caps::*;
use super::codes::*;

/// An event for PCSX2, already mapped to binding indices.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Connected {
        slot: u32,
    },
    Disconnected {
        slot: u32,
    },
    Button {
        slot: u32,
        index: u32,
        pressed: bool,
    },
    Axis {
        slot: u32,
        index: u32,
        value: f32,
    },
}

// --- ioctl encoding (asm-generic, used by x86, arm, riscv) ---
const IOC_WRITE: u32 = 1;
const IOC_READ: u32 = 2;
const fn ioc(dir: u32, nr: u32, size: usize) -> u32 {
    (dir << 30) | ((size as u32) << 16) | ((b'E' as u32) << 8) | nr
}
const fn eviocgname(len: usize) -> u32 {
    ioc(IOC_READ, 0x06, len)
}
const fn eviocgprop(len: usize) -> u32 {
    ioc(IOC_READ, 0x09, len)
}
const fn eviocgkey(len: usize) -> u32 {
    ioc(IOC_READ, 0x18, len)
}
const fn eviocgbit(ev: u16, len: usize) -> u32 {
    ioc(IOC_READ, 0x20 + ev as u32, len)
}
const fn eviocgabs(abs: u16) -> u32 {
    ioc(
        IOC_READ,
        0x40 + abs as u32,
        size_of::<libc::input_absinfo>(),
    )
}
const EVIOCGID: u32 = ioc(IOC_READ, 0x02, size_of::<libc::input_id>());
const EVIOCSFF: u32 = ioc(IOC_WRITE, 0x80, size_of::<libc::ff_effect>());
const EVIOCRMFF: u32 = ioc(IOC_WRITE, 0x81, size_of::<libc::c_int>());

/// # Safety
/// `arg` must be valid for whatever `req` reads or writes.
unsafe fn ioctl(fd: RawFd, req: u32, arg: *mut c_void) -> io::Result<libc::c_int> {
    let r = libc::ioctl(fd, req as _, arg);
    if r < 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(r)
    }
}

fn read_bitmap(fd: RawFd, req: u32, len: usize) -> io::Result<Vec<u8>> {
    let mut buf = vec![0u8; len];
    // SAFETY: buf has `len` bytes, matching the size encoded in `req`.
    unsafe { ioctl(fd, req, buf.as_mut_ptr().cast())? };
    Ok(buf)
}

fn read_abs(fd: RawFd, code: u16) -> io::Result<AbsInfo> {
    // SAFETY: input_absinfo is plain data; size matches the request.
    let mut info: libc::input_absinfo = unsafe { std::mem::zeroed() };
    unsafe {
        ioctl(
            fd,
            eviocgabs(code),
            (&mut info as *mut libc::input_absinfo).cast(),
        )?
    };
    Ok(AbsInfo {
        value: info.value,
        minimum: info.minimum,
        maximum: info.maximum,
    })
}

/// Queries everything we need from the kernel.
pub fn query_capabilities(fd: RawFd) -> io::Result<Capabilities> {
    let mut name = [0u8; 256];
    // SAFETY: buffer size matches the request.
    unsafe { ioctl(fd, eviocgname(name.len() - 1), name.as_mut_ptr().cast())? };
    let name_len = name.iter().position(|&b| b == 0).unwrap_or(name.len());
    let name = String::from_utf8_lossy(&name[..name_len]).trim().to_owned();

    // SAFETY: input_id is plain data.
    let mut id: libc::input_id = unsafe { std::mem::zeroed() };
    unsafe { ioctl(fd, EVIOCGID, (&mut id as *mut libc::input_id).cast())? };

    let ev_bits = read_bitmap(fd, eviocgbit(0, bitmap_len(EV_MAX)), bitmap_len(EV_MAX))?;

    let mut keys = Vec::new();
    if test_bit(&ev_bits, EV_KEY) {
        let bm = read_bitmap(
            fd,
            eviocgbit(EV_KEY, bitmap_len(KEY_MAX)),
            bitmap_len(KEY_MAX),
        )?;
        keys = (0..=KEY_MAX).filter(|&c| test_bit(&bm, c)).collect();
    }

    let mut abs = Vec::new();
    if test_bit(&ev_bits, EV_ABS) {
        let bm = read_bitmap(
            fd,
            eviocgbit(EV_ABS, bitmap_len(ABS_MAX)),
            bitmap_len(ABS_MAX),
        )?;
        for code in (0..=ABS_MAX).filter(|&c| test_bit(&bm, c)) {
            abs.push((code, read_abs(fd, code)?));
        }
    }

    let ff_rumble = test_bit(&ev_bits, EV_FF)
        && read_bitmap(fd, eviocgbit(EV_FF, bitmap_len(FF_MAX)), bitmap_len(FF_MAX))
            .is_ok_and(|bm| test_bit(&bm, FF_RUMBLE));

    let accelerometer = read_bitmap(
        fd,
        eviocgprop(bitmap_len(INPUT_PROP_MAX)),
        bitmap_len(INPUT_PROP_MAX),
    )
    .is_ok_and(|bm| test_bit(&bm, INPUT_PROP_ACCELEROMETER));

    Ok(Capabilities {
        name,
        vendor: id.vendor,
        product: id.product,
        keys,
        abs,
        ff_rumble,
        accelerometer,
    })
}

pub enum ReadOutcome {
    Ok,
    Disconnected,
}

pub struct Device {
    fd: OwnedFd,
    pub path: PathBuf,
    pub rdev: u64,
    pub caps: Capabilities,
    pub layout: Layout,
    writable: bool,
    buttons: Vec<bool>,
    axes: Vec<i32>,
    hats: Vec<(i32, i32)>,
    dropped: bool,
    ff_id: i16,
    rumble: (u16, u16),
}

impl Device {
    /// Opens `path` non-blocking. Returns `Ok(None)` for nodes that are not controllers.
    pub fn open(path: &Path) -> io::Result<Option<Self>> {
        use std::os::unix::ffi::OsStrExt;
        let cpath = std::ffi::CString::new(path.as_os_str().as_bytes())
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        let flags = libc::O_NONBLOCK | libc::O_CLOEXEC;
        // Read-write is needed for rumble; fall back to read-only.
        let (raw, writable) = {
            // SAFETY: cpath is a valid C string.
            let fd = unsafe { libc::open(cpath.as_ptr(), libc::O_RDWR | flags) };
            if fd >= 0 {
                (fd, true)
            } else {
                // SAFETY: as above.
                let fd = unsafe { libc::open(cpath.as_ptr(), libc::O_RDONLY | flags) };
                if fd < 0 {
                    return Err(io::Error::last_os_error());
                }
                (fd, false)
            }
        };
        // SAFETY: raw is a freshly opened descriptor we own.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };

        // SAFETY: zeroed stat is a valid out-parameter.
        let mut st: libc::stat = unsafe { std::mem::zeroed() };
        let rdev = if unsafe { libc::fstat(raw, &mut st) } == 0 {
            st.st_rdev
        } else {
            0
        };

        let caps = query_capabilities(raw)?;
        if !caps.is_controller() {
            return Ok(None);
        }
        let mut dev = Self::from_parts(fd, path.to_owned(), rdev, caps, writable);
        dev.load_initial_keys();
        Ok(Some(dev))
    }

    /// Builds a device from an already-open descriptor and known capabilities (also used by tests).
    pub fn from_parts(
        fd: OwnedFd,
        path: PathBuf,
        rdev: u64,
        caps: Capabilities,
        writable: bool,
    ) -> Self {
        let layout = Layout::from_caps(&caps);
        let axes = layout
            .axes
            .iter()
            .map(|a| {
                caps.abs
                    .iter()
                    .find(|(c, _)| *c == a.code)
                    .map_or(0, |(_, i)| i.value)
            })
            .collect();
        let hats = vec![(0, 0); layout.hats.len()];
        Self {
            buttons: vec![false; layout.buttons.len()],
            axes,
            hats,
            layout,
            caps,
            fd,
            path,
            rdev,
            writable,
            dropped: false,
            ff_id: -1,
            rumble: (0, 0),
        }
    }

    pub fn name(&self) -> &str {
        if self.caps.name.is_empty() {
            "Unknown Controller"
        } else {
            &self.caps.name
        }
    }

    pub fn can_rumble(&self) -> bool {
        self.layout.rumble && self.writable
    }

    fn load_initial_keys(&mut self) {
        if let Ok(bm) = read_bitmap(
            self.fd.as_raw_fd(),
            eviocgkey(bitmap_len(KEY_MAX)),
            bitmap_len(KEY_MAX),
        ) {
            for (i, &code) in self.layout.buttons.iter().enumerate() {
                self.buttons[i] = test_bit(&bm, code);
            }
        }
    }

    /// Drains all pending events. Returns `Disconnected` when the device is gone.
    pub fn read_events(&mut self, slot: u32, out: &mut Vec<Event>) -> ReadOutcome {
        const BATCH: usize = 64;
        let ev_size = size_of::<libc::input_event>();
        // SAFETY: input_event is plain data.
        let mut buf: [libc::input_event; BATCH] = unsafe { std::mem::zeroed() };
        loop {
            // SAFETY: buf is valid for BATCH * ev_size bytes.
            let n = unsafe {
                libc::read(
                    self.fd.as_raw_fd(),
                    buf.as_mut_ptr().cast(),
                    BATCH * ev_size,
                )
            };
            if n < 0 {
                let err = io::Error::last_os_error();
                return match err.raw_os_error() {
                    Some(libc::EAGAIN) => ReadOutcome::Ok,
                    Some(libc::EINTR) => continue,
                    _ => ReadOutcome::Disconnected, // ENODEV after unplug, or any other fatal error
                };
            }
            if n == 0 {
                return ReadOutcome::Disconnected; // EOF (e.g. a closed pipe in tests)
            }
            let count = n as usize / ev_size;
            for ev in &buf[..count] {
                self.process(ev.type_, ev.code, ev.value, slot, out);
            }
            // Keep reading until EAGAIN so an unplug (ENODEV) is noticed in the same poll.
        }
    }

    /// Applies one raw event. Public for tests.
    pub fn process(&mut self, ty: u16, code: u16, value: i32, slot: u32, out: &mut Vec<Event>) {
        if self.dropped {
            // After SYN_DROPPED, ignore everything up to the next SYN_REPORT, then resync.
            if ty == EV_SYN && code == SYN_REPORT {
                self.dropped = false;
                self.resync(slot, out);
            }
            return;
        }
        match ty {
            EV_SYN if code == SYN_DROPPED => self.dropped = true,
            EV_KEY if value != 2 => {
                if let Some(i) = self.layout.button_index(code) {
                    self.set_button(i, value != 0, slot, out);
                }
            }
            EV_ABS => self.set_abs(code, value, slot, out),
            _ => {}
        }
    }

    fn set_button(&mut self, i: u32, pressed: bool, slot: u32, out: &mut Vec<Event>) {
        let state = &mut self.buttons[i as usize];
        if *state != pressed {
            *state = pressed;
            out.push(Event::Button {
                slot,
                index: i,
                pressed,
            });
        }
    }

    fn set_abs(&mut self, code: u16, value: i32, slot: u32, out: &mut Vec<Event>) {
        if let Some(i) = self.layout.axis_index(code) {
            if self.axes[i as usize] != value {
                self.axes[i as usize] = value;
                let v = self.layout.axes[i as usize].normalize(value);
                out.push(Event::Axis {
                    slot,
                    index: i,
                    value: v,
                });
            }
        } else if let Some((hat, is_y)) = self.layout.hat_for_code(code) {
            let (x, y) = self.hats[hat as usize];
            let (nx, ny) = if is_y {
                (x, value.signum())
            } else {
                (value.signum(), y)
            };
            let old = hat_directions(x, y);
            let new = hat_directions(nx, ny);
            self.hats[hat as usize] = (nx, ny);
            for dir in 0..4u32 {
                if old[dir as usize] != new[dir as usize] {
                    out.push(Event::Button {
                        slot,
                        index: hat_button_index(hat, dir),
                        pressed: new[dir as usize],
                    });
                }
            }
        }
    }

    /// Re-reads the full state from the kernel and emits the differences.
    fn resync(&mut self, slot: u32, out: &mut Vec<Event>) {
        let fd = self.fd.as_raw_fd();
        if let Ok(bm) = read_bitmap(fd, eviocgkey(bitmap_len(KEY_MAX)), bitmap_len(KEY_MAX)) {
            for i in 0..self.layout.buttons.len() {
                let pressed = test_bit(&bm, self.layout.buttons[i]);
                self.set_button(i as u32, pressed, slot, out);
            }
        }
        let codes: Vec<u16> = self
            .layout
            .axes
            .iter()
            .map(|a| a.code)
            .chain(self.layout.hats.iter().flat_map(|&(x, y)| [x, y]))
            .collect();
        for code in codes {
            if let Ok(info) = read_abs(fd, code) {
                self.set_abs(code, info.value, slot, out);
            }
        }
    }

    /// Sets rumble strength (0..1 each). Uploads/updates one FF_RUMBLE effect and plays it.
    pub fn set_rumble(&mut self, large: f32, small: f32) -> io::Result<()> {
        if !self.can_rumble() {
            return Ok(());
        }
        let to_u16 = |v: f32| (v.clamp(0.0, 1.0) * 65535.0).round() as u16;
        let strong = to_u16(large);
        let weak = to_u16(small);
        if (strong, weak) == self.rumble {
            return Ok(());
        }

        let fd = self.fd.as_raw_fd();
        if strong == 0 && weak == 0 {
            self.rumble = (0, 0);
            return self.write_ff(0);
        }

        // SAFETY: ff_effect is plain data; we fill the rumble member of its union.
        let mut effect: libc::ff_effect = unsafe { std::mem::zeroed() };
        effect.type_ = FF_RUMBLE;
        effect.id = self.ff_id;
        effect.replay.length = 0; // infinite until stopped or updated
        let rumble = libc::ff_rumble_effect {
            strong_magnitude: strong,
            weak_magnitude: weak,
        };
        // SAFETY: the union is at least as large as ff_rumble_effect and suitably aligned.
        unsafe {
            std::ptr::write(
                std::ptr::addr_of_mut!(effect.u).cast::<libc::ff_rumble_effect>(),
                rumble,
            )
        };

        // SAFETY: effect is a valid ff_effect; the kernel writes back the assigned id.
        unsafe { ioctl(fd, EVIOCSFF, (&mut effect as *mut libc::ff_effect).cast())? };
        let first_upload = self.ff_id < 0;
        self.ff_id = effect.id;
        if first_upload || self.rumble == (0, 0) {
            self.write_ff(1)?;
        }
        self.rumble = (strong, weak);
        Ok(())
    }

    fn write_ff(&self, value: i32) -> io::Result<()> {
        if self.ff_id < 0 {
            return Ok(());
        }
        // SAFETY: input_event is plain data.
        let mut ev: libc::input_event = unsafe { std::mem::zeroed() };
        ev.type_ = EV_FF;
        ev.code = self.ff_id as u16;
        ev.value = value;
        let size = size_of::<libc::input_event>();
        // SAFETY: ev is valid for `size` bytes.
        let n = unsafe {
            libc::write(
                self.fd.as_raw_fd(),
                (&ev as *const libc::input_event).cast(),
                size,
            )
        };
        if n as usize == size {
            Ok(())
        } else {
            Err(io::Error::last_os_error())
        }
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        if self.ff_id >= 0 {
            let _ = self.write_ff(0);
            // EVIOCRMFF takes the id by value.
            // SAFETY: the request does not dereference its argument.
            unsafe {
                let _ = ioctl(
                    self.fd.as_raw_fd(),
                    EVIOCRMFF,
                    self.ff_id as isize as *mut c_void,
                );
            }
        }
    }
}

#[cfg(test)]
pub(crate) mod test_util {
    use super::*;

    /// A pipe stands in for /dev/input/eventN: the kernel delivers input_event structs the same way.
    pub(crate) fn pipe_device(caps: Capabilities) -> (Device, OwnedFd) {
        let mut fds = [0; 2];
        // SAFETY: fds is a valid out array.
        assert_eq!(
            unsafe { libc::pipe2(fds.as_mut_ptr(), libc::O_NONBLOCK | libc::O_CLOEXEC) },
            0
        );
        // SAFETY: both descriptors were just created.
        let (r, w) = unsafe { (OwnedFd::from_raw_fd(fds[0]), OwnedFd::from_raw_fd(fds[1])) };
        (
            Device::from_parts(r, "/dev/input/event-test".into(), 0, caps, false),
            w,
        )
    }

    pub(crate) fn write_events(w: &OwnedFd, evs: &[(u16, u16, i32)]) {
        for &(ty, code, value) in evs {
            // SAFETY: input_event is plain data.
            let mut ev: libc::input_event = unsafe { std::mem::zeroed() };
            ev.type_ = ty;
            ev.code = code;
            ev.value = value;
            let size = size_of::<libc::input_event>();
            // SAFETY: ev is valid for `size` bytes.
            let n = unsafe {
                libc::write(
                    w.as_raw_fd(),
                    (&ev as *const libc::input_event).cast(),
                    size,
                )
            };
            assert_eq!(n as usize, size);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::caps::test_devices::*;
    use super::test_util::*;
    use super::*;

    #[test]
    fn ioctl_numbers_match_kernel_headers() {
        // Values from linux/input.h on x86_64.
        assert_eq!(EVIOCGID, 0x8008_4502);
        assert_eq!(eviocgname(255), 0x80ff_4506);
        assert_eq!(eviocgbit(EV_KEY, 96), 0x8060_4521);
        assert_eq!(eviocgabs(ABS_X), 0x8018_4540);
        assert_eq!(eviocgkey(96), 0x8060_4518);
        assert_eq!(EVIOCSFF, 0x4030_4580);
        assert_eq!(EVIOCRMFF, 0x4004_4581);
    }

    #[test]
    fn decodes_buttons_axes_and_hats_from_fd() {
        let (mut dev, w) = pipe_device(xbox());
        write_events(
            &w,
            &[
                (EV_KEY, BTN_SOUTH, 1),
                (EV_KEY, BTN_SOUTH, 2), // autorepeat, ignored
                (EV_ABS, ABS_X, 32767),
                (EV_ABS, ABS_RZ, 255),
                (EV_ABS, ABS_HAT0X, -1),
                (EV_ABS, ABS_HAT0Y, 1),
                (EV_SYN, SYN_REPORT, 0),
                (EV_KEY, BTN_SOUTH, 0),
                (EV_ABS, ABS_HAT0X, 0),
                (EV_ABS, ABS_X, 32767), // unchanged, no event
                (EV_KEY, 0x2ff, 1),     // unsupported code, ignored
            ],
        );
        let mut out = Vec::new();
        assert!(matches!(dev.read_events(3, &mut out), ReadOutcome::Ok));
        let rz = dev.layout.axis_index(ABS_RZ).unwrap();
        assert_eq!(
            out,
            vec![
                Event::Button {
                    slot: 3,
                    index: 0,
                    pressed: true
                },
                Event::Axis {
                    slot: 3,
                    index: 0,
                    value: 1.0
                },
                Event::Axis {
                    slot: 3,
                    index: rz,
                    value: 1.0
                },
                Event::Button {
                    slot: 3,
                    index: hat_button_index(0, HAT_LEFT),
                    pressed: true
                },
                Event::Button {
                    slot: 3,
                    index: hat_button_index(0, HAT_DOWN),
                    pressed: true
                },
                Event::Button {
                    slot: 3,
                    index: 0,
                    pressed: false
                },
                Event::Button {
                    slot: 3,
                    index: hat_button_index(0, HAT_LEFT),
                    pressed: false
                },
            ]
        );
    }

    #[test]
    fn large_batches_are_fully_drained() {
        let (mut dev, w) = pipe_device(xbox());
        let evs: Vec<_> = (0..300).map(|i| (EV_ABS, ABS_X, i)).collect();
        write_events(&w, &evs);
        let mut out = Vec::new();
        assert!(matches!(dev.read_events(0, &mut out), ReadOutcome::Ok));
        assert_eq!(out.len(), 299, "value 0 equals the initial state");
    }

    #[test]
    fn syn_dropped_discards_until_report() {
        let (mut dev, w) = pipe_device(xbox());
        write_events(
            &w,
            &[
                (EV_SYN, SYN_DROPPED, 0),
                (EV_KEY, BTN_EAST, 1),
                (EV_SYN, SYN_REPORT, 0),
                (EV_KEY, BTN_NORTH, 1),
            ],
        );
        let mut out = Vec::new();
        dev.read_events(0, &mut out);
        // resync ioctls fail on a pipe, so only the post-report event remains.
        assert_eq!(
            out,
            vec![Event::Button {
                slot: 0,
                index: dev.layout.button_index(BTN_NORTH).unwrap(),
                pressed: true
            }]
        );
    }

    #[test]
    fn closed_fd_reports_disconnect() {
        let (mut dev, w) = pipe_device(xbox());
        drop(w);
        let mut out = Vec::new();
        assert!(matches!(
            dev.read_events(0, &mut out),
            ReadOutcome::Disconnected
        ));
    }

    #[test]
    fn rumble_is_noop_without_write_access() {
        let (mut dev, _w) = pipe_device(xbox());
        assert!(!dev.can_rumble());
        assert!(dev.set_rumble(1.0, 0.5).is_ok());
    }

    #[test]
    fn query_fails_cleanly_on_non_evdev_fd() {
        let (dev, _w) = pipe_device(xbox());
        assert!(query_capabilities(dev.fd.as_raw_fd()).is_err());
    }
}
