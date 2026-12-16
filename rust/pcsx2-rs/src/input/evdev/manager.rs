// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Device set: scanning, hotplug (inotify on /dev/input), slots and polling.

use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::path::{Path, PathBuf};

use super::device::{Device, Event, ReadOutcome};

/// `InputBindingKey::source_index` is 8 bits wide, so slots are limited.
pub const MAX_SLOTS: usize = 32;

pub struct Manager {
    dir: PathBuf,
    slots: Vec<Option<Device>>,
    inotify: Option<OwnedFd>,
}

fn event_number(path: &Path) -> Option<u32> {
    path.file_name()?
        .to_str()?
        .strip_prefix("event")?
        .parse()
        .ok()
}

impl Manager {
    /// Opens all controllers in `dir` (normally /dev/input) and watches it for hotplug.
    /// Connected events for the initial devices are appended to `out`.
    pub fn new(dir: &Path, out: &mut Vec<Event>) -> Self {
        let inotify = Self::watch(dir)
            .map_err(|e| eprintln!("[Evdev] hotplug disabled: {e}"))
            .ok();
        let mut m = Self {
            dir: dir.to_owned(),
            slots: Vec::new(),
            inotify,
        };
        m.scan(out);
        m
    }

    fn watch(dir: &Path) -> io::Result<OwnedFd> {
        use std::os::unix::ffi::OsStrExt;
        // SAFETY: plain syscall.
        let fd = unsafe { libc::inotify_init1(libc::IN_NONBLOCK | libc::IN_CLOEXEC) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: fd was just created.
        let fd = unsafe { OwnedFd::from_raw_fd(fd) };
        let cdir = std::ffi::CString::new(dir.as_os_str().as_bytes())
            .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
        // IN_ATTRIB: udev applies permissions/ACLs after creating the node.
        let mask = libc::IN_CREATE | libc::IN_ATTRIB | libc::IN_DELETE;
        // SAFETY: valid fd and C string.
        if unsafe { libc::inotify_add_watch(fd.as_raw_fd(), cdir.as_ptr(), mask) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(fd)
    }

    /// Opens controllers not open yet. Returns true if any device was added.
    pub fn scan(&mut self, out: &mut Vec<Event>) -> bool {
        let Ok(entries) = std::fs::read_dir(&self.dir) else {
            return false;
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| event_number(p).is_some())
            .collect();
        paths.sort_by_key(|p| event_number(p));

        let mut added = false;
        for path in paths {
            if self.devices().any(|(_, d)| d.path == path) {
                continue;
            }
            match Device::open(&path) {
                Ok(Some(dev)) => {
                    if self
                        .devices()
                        .any(|(_, d)| d.rdev != 0 && d.rdev == dev.rdev)
                    {
                        continue;
                    }
                    if let Some(slot) = self.insert(dev) {
                        out.push(Event::Connected { slot });
                        added = true;
                    }
                }
                Ok(None) => {}
                // EACCES is expected for devices the user may not read; skip quietly.
                Err(e) if e.raw_os_error() == Some(libc::EACCES) => {}
                Err(_) => {}
            }
        }
        added
    }

    /// Places a device in the lowest free slot.
    pub fn insert(&mut self, dev: Device) -> Option<u32> {
        let slot = match self.slots.iter().position(Option::is_none) {
            Some(s) => s,
            None if self.slots.len() < MAX_SLOTS => {
                self.slots.push(None);
                self.slots.len() - 1
            }
            None => return None,
        };
        self.slots[slot] = Some(dev);
        Some(slot as u32)
    }

    pub fn devices(&self) -> impl Iterator<Item = (u32, &Device)> {
        self.slots
            .iter()
            .enumerate()
            .filter_map(|(i, d)| d.as_ref().map(|d| (i as u32, d)))
    }

    pub fn device(&self, slot: u32) -> Option<&Device> {
        self.slots.get(slot as usize)?.as_ref()
    }

    pub fn device_mut(&mut self, slot: u32) -> Option<&mut Device> {
        self.slots.get_mut(slot as usize)?.as_mut()
    }

    /// Returns true if the watched directory changed since the last call.
    fn drain_inotify(&mut self) -> bool {
        let Some(fd) = &self.inotify else {
            return false;
        };
        let mut buf = [0u8; 4096];
        let mut changed = false;
        loop {
            // SAFETY: buf is valid for its length.
            let n = unsafe { libc::read(fd.as_raw_fd(), buf.as_mut_ptr().cast(), buf.len()) };
            if n <= 0 {
                return changed;
            }
            changed = true;
        }
    }

    /// Handles hotplug and reads all devices.
    pub fn poll(&mut self, out: &mut Vec<Event>) {
        if self.drain_inotify() {
            self.scan(out);
        }
        for slot in 0..self.slots.len() {
            let Some(dev) = self.slots[slot].as_mut() else {
                continue;
            };
            if let ReadOutcome::Disconnected = dev.read_events(slot as u32, out) {
                self.slots[slot] = None;
                out.push(Event::Disconnected { slot: slot as u32 });
            }
        }
    }

    /// Closes everything, reporting disconnects.
    pub fn close_all(&mut self, out: &mut Vec<Event>) {
        for (slot, dev) in self.slots.iter_mut().enumerate() {
            if dev.take().is_some() {
                out.push(Event::Disconnected { slot: slot as u32 });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::caps::test_devices::*;
    use super::super::codes::*;
    use super::super::device::test_util::*;
    use super::*;

    fn empty_manager() -> (Manager, tempdir::Dir) {
        let dir = tempdir::Dir::new();
        let mut out = Vec::new();
        let m = Manager::new(dir.path(), &mut out);
        assert!(out.is_empty());
        (m, dir)
    }

    #[test]
    fn slots_fill_lowest_free_and_report_disconnect() {
        let (mut m, _dir) = empty_manager();
        let (a, wa) = pipe_device(xbox());
        let (b, _wb) = pipe_device(generic_usb());
        assert_eq!(m.insert(a), Some(0));
        assert_eq!(m.insert(b), Some(1));

        write_events(&wa, &[(EV_KEY, BTN_SOUTH, 1)]);
        drop(wa); // unplug device 0 after its last event
        let mut out = Vec::new();
        m.poll(&mut out);
        assert_eq!(
            out,
            vec![
                Event::Button {
                    slot: 0,
                    index: 0,
                    pressed: true
                },
                Event::Disconnected { slot: 0 }
            ]
        );
        assert!(m.device(0).is_none() && m.device(1).is_some());

        let (c, _wc) = pipe_device(xbox());
        assert_eq!(m.insert(c), Some(0), "freed slot is reused");
    }

    #[test]
    fn slot_limit() {
        let (mut m, _dir) = empty_manager();
        let mut keep = Vec::new();
        for i in 0..MAX_SLOTS {
            let (d, w) = pipe_device(xbox());
            keep.push(w);
            assert_eq!(m.insert(d), Some(i as u32));
        }
        let (d, _w) = pipe_device(xbox());
        assert_eq!(m.insert(d), None);
    }

    #[test]
    fn hotplug_rescans_on_directory_change() {
        let (mut m, dir) = empty_manager();
        // Not an evdev node: opened, queried, rejected. Must not crash or add a device.
        std::fs::write(dir.path().join("event7"), b"").unwrap();
        std::fs::write(dir.path().join("mouse0"), b"").unwrap();
        let mut out = Vec::new();
        assert!(m.drain_inotify(), "inotify saw the new nodes");
        m.poll(&mut out);
        assert!(out.is_empty());
        assert_eq!(m.devices().count(), 0);
    }

    #[test]
    fn close_all_reports_each_device() {
        let (mut m, _dir) = empty_manager();
        let (a, _wa) = pipe_device(xbox());
        let (b, _wb) = pipe_device(xbox());
        m.insert(a);
        m.insert(b);
        let mut out = Vec::new();
        m.close_all(&mut out);
        assert_eq!(
            out,
            vec![
                Event::Disconnected { slot: 0 },
                Event::Disconnected { slot: 1 }
            ]
        );
    }

    #[test]
    fn missing_directory_is_tolerated() {
        let mut out = Vec::new();
        let mut m = Manager::new(Path::new("/nonexistent/input"), &mut out);
        m.poll(&mut out);
        assert!(out.is_empty());
    }

    /// Minimal temporary directory helper (no extra crates).
    mod tempdir {
        use std::path::{Path, PathBuf};
        use std::sync::atomic::{AtomicU32, Ordering};

        pub struct Dir(PathBuf);
        impl Dir {
            pub fn new() -> Self {
                static N: AtomicU32 = AtomicU32::new(0);
                let p = std::env::temp_dir().join(format!(
                    "pcsx2rs-evdev-{}-{}",
                    std::process::id(),
                    N.fetch_add(1, Ordering::Relaxed)
                ));
                std::fs::create_dir_all(&p).unwrap();
                Self(p)
            }
            pub fn path(&self) -> &Path {
                &self.0
            }
        }
        impl Drop for Dir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
    }
}
