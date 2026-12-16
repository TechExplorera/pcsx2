// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Session bus reachability check.
//!
//! libgamemode 1.8.1 aborts the whole process (libdbus assertion on
//! `dbus_connection_unref(NULL)`) when it cannot connect to the session bus,
//! e.g. when `DBUS_SESSION_BUS_ADDRESS` is unset or stale. Before every call
//! into it we therefore check that the bus is reachable, using the same
//! address lookup as libdbus:
//!
//! 1. `DBUS_SESSION_BUS_ADDRESS`, a `;`-separated list of addresses, the
//!    first one that connects wins;
//! 2. otherwise `$XDG_RUNTIME_DIR/bus`.
//!
//! Only `unix:` addresses can be checked. Other transports (tcp, autolaunch,
//! ...) are assumed reachable, which matches what we did before the check.

use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};

/// Decodes D-Bus address value escaping (`%XX`). Returns None on bad escapes.
fn unescape(value: &str) -> Option<Vec<u8>> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = value.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    Some(out)
}

fn connect_path(path: &Path) -> bool {
    UnixStream::connect(path).is_ok()
}

fn connect_abstract(name: &[u8]) -> bool {
    use std::os::linux::net::SocketAddrExt;
    std::os::unix::net::SocketAddr::from_abstract_name(name)
        .and_then(|addr| UnixStream::connect_addr(&addr))
        .is_ok()
}

#[derive(Debug, PartialEq, Eq)]
enum Probe {
    Reachable,
    Unreachable,
    /// Transport we cannot check without speaking it.
    Unknown,
}

fn probe_address(address: &str, runtime_dir: Option<&Path>) -> Probe {
    let Some((transport, params)) = address.split_once(':') else {
        return Probe::Unreachable;
    };
    if transport != "unix" {
        return Probe::Unknown;
    }
    for kv in params.split(',') {
        let Some((key, value)) = kv.split_once('=') else {
            continue;
        };
        let Some(value) = unescape(value) else {
            return Probe::Unreachable;
        };
        let ok = match key {
            "path" => {
                use std::os::unix::ffi::OsStrExt;
                connect_path(Path::new(std::ffi::OsStr::from_bytes(&value)))
            }
            "abstract" => connect_abstract(&value),
            "runtime" if value == b"yes" => {
                runtime_dir.is_some_and(|d| connect_path(&d.join("bus")))
            }
            _ => continue,
        };
        return if ok {
            Probe::Reachable
        } else {
            Probe::Unreachable
        };
    }
    Probe::Unreachable
}

/// Whether a session bus connection can be made, given the value of
/// `DBUS_SESSION_BUS_ADDRESS` and `XDG_RUNTIME_DIR`.
pub fn session_bus_reachable_with(env_address: Option<&str>, runtime_dir: Option<&Path>) -> bool {
    match env_address.filter(|a| !a.is_empty()) {
        Some(list) => list
            .split(';')
            .filter(|a| !a.is_empty())
            .any(|a| probe_address(a, runtime_dir) != Probe::Unreachable),
        None => runtime_dir.is_some_and(|d| connect_path(&d.join("bus"))),
    }
}

/// Checks the current process environment.
pub fn session_bus_reachable() -> bool {
    let address = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok();
    let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
    session_bus_reachable_with(address.as_deref(), runtime_dir.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::net::UnixListener;

    struct TempDir(PathBuf);
    impl TempDir {
        fn new(tag: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("pcsx2rs-dbus-{tag}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }
    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn unescape_handles_percent_codes() {
        assert_eq!(unescape("/tmp/a%20b").unwrap(), b"/tmp/a b");
        assert_eq!(unescape("plain").unwrap(), b"plain");
        assert!(unescape("bad%2").is_none());
        assert!(unescape("bad%zz").is_none());
    }

    #[test]
    fn path_addresses() {
        let dir = TempDir::new("path");
        let sock = dir.0.join("my bus");
        let _listener = UnixListener::bind(&sock).unwrap();
        let escaped = format!("unix:path={}", sock.display()).replace(' ', "%20");

        assert!(session_bus_reachable_with(Some(&escaped), None));
        assert!(!session_bus_reachable_with(
            Some("unix:path=/nonexistent/bus"),
            None
        ));
        // First entry dead, second alive.
        let list = format!("unix:path=/nonexistent/bus;{escaped}");
        assert!(session_bus_reachable_with(Some(&list), None));
        // Extra keys like guid are ignored.
        let with_guid = format!("{escaped},guid=0123456789abcdef");
        assert!(session_bus_reachable_with(Some(&with_guid), None));
    }

    #[test]
    fn abstract_addresses() {
        use std::os::linux::net::SocketAddrExt;
        let name = format!("pcsx2rs-test-{}", std::process::id());
        let addr = std::os::unix::net::SocketAddr::from_abstract_name(name.as_bytes()).unwrap();
        let _listener = UnixListener::bind_addr(&addr).unwrap();
        assert!(session_bus_reachable_with(
            Some(&format!("unix:abstract={name}")),
            None
        ));
        assert!(!session_bus_reachable_with(
            Some("unix:abstract=pcsx2rs-nobody-listens"),
            None
        ));
    }

    #[test]
    fn runtime_dir_fallback() {
        let dir = TempDir::new("runtime");
        assert!(!session_bus_reachable_with(None, Some(&dir.0)));
        assert!(!session_bus_reachable_with(Some(""), Some(&dir.0)));
        let _listener = UnixListener::bind(dir.0.join("bus")).unwrap();
        assert!(session_bus_reachable_with(None, Some(&dir.0)));
        assert!(session_bus_reachable_with(
            Some("unix:runtime=yes"),
            Some(&dir.0)
        ));
        assert!(!session_bus_reachable_with(None, None));
    }

    #[test]
    fn other_transports_and_garbage() {
        assert!(session_bus_reachable_with(
            Some("tcp:host=localhost,port=1"),
            None
        ));
        assert!(!session_bus_reachable_with(Some("garbage"), None));
        assert!(!session_bus_reachable_with(Some("unix:tmpdir=/tmp"), None));
    }
}
