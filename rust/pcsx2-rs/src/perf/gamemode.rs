// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Feral GameMode client.
//!
//! GameMode (gamemoded) applies system tweaks while a game runs: the
//! `performance` CPU governor, process niceness and I/O priority, optional GPU
//! performance levels, and a screensaver inhibit. Clients talk to it through
//! `libgamemode.so.0`, which is loaded at run time here so that PCSX2 neither
//! links against it nor requires it.
//!
//! A request is a D-Bus round trip that can block for as long as the bus
//! timeout. Requests therefore go to a worker thread. The emulator only posts
//! the wanted state, and a burst of pause/resume requests collapses into the
//! last one.

use std::ffi::{c_char, c_int, c_void, CStr};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::JoinHandle;

/// Something that can enter and leave game mode.
pub trait Backend: Send {
    fn start(&mut self) -> Result<(), String>;
    fn end(&mut self) -> Result<(), String>;
}

/// What the worker reports after it acts on a request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Report {
    Activated,
    Deactivated,
    /// A request failed. `activating` tells which direction.
    Failed {
        activating: bool,
        message: String,
    },
}

#[derive(Default)]
struct State {
    wanted: Option<bool>,
    shutdown: bool,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

/// Owns the worker thread. Dropping it leaves game mode if it was entered.
pub struct Client {
    shared: Shared,
    thread: Option<JoinHandle<()>>,
}

impl Client {
    pub fn spawn(
        backend: Box<dyn Backend>,
        report: Box<dyn Fn(Report) + Send>,
    ) -> std::io::Result<Self> {
        let shared: Shared = Arc::default();
        let worker_shared = Arc::clone(&shared);
        let thread = std::thread::Builder::new()
            .name("GameMode".into())
            .spawn(move || worker(backend, report, worker_shared))?;
        Ok(Self {
            shared,
            thread: Some(thread),
        })
    }

    /// Asks for game mode to be entered (`true`) or left (`false`). Returns
    /// immediately; the result arrives through the report callback.
    pub fn request(&self, active: bool) {
        let (lock, cvar) = &*self.shared;
        lock.lock().unwrap_or_else(|e| e.into_inner()).wanted = Some(active);
        cvar.notify_one();
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        {
            let (lock, cvar) = &*self.shared;
            lock.lock().unwrap_or_else(|e| e.into_inner()).shutdown = true;
            cvar.notify_one();
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn worker(mut backend: Box<dyn Backend>, report: Box<dyn Fn(Report) + Send>, shared: Shared) {
    let (lock, cvar) = &*shared;
    let mut active = false;
    loop {
        let (wanted, shutdown) = {
            let mut state = lock.lock().unwrap_or_else(|e| e.into_inner());
            while state.wanted.is_none() && !state.shutdown {
                state = cvar.wait(state).unwrap_or_else(|e| e.into_inner());
            }
            (state.wanted.take(), state.shutdown)
        };

        // On shutdown, always leave game mode, whatever was asked last.
        let target = if shutdown { Some(false) } else { wanted };
        if let Some(target) = target.filter(|&t| t != active) {
            let result = if target {
                backend.start()
            } else {
                backend.end()
            };
            match result {
                Ok(()) => {
                    active = target;
                    report(if target {
                        Report::Activated
                    } else {
                        Report::Deactivated
                    });
                }
                Err(message) => report(Report::Failed {
                    activating: target,
                    message,
                }),
            }
        }

        if shutdown {
            return;
        }
    }
}

/// libgamemode aborts the process if it cannot reach the session bus, so
/// never call it in that case. See `dbus_addr`.
fn check_bus() -> Result<(), String> {
    if super::dbus_addr::session_bus_reachable() {
        Ok(())
    } else {
        Err("D-Bus session bus is not reachable".into())
    }
}

type RequestFn = unsafe extern "C" fn() -> c_int;
type ErrorStringFn = unsafe extern "C" fn() -> *const c_char;

/// `libgamemode.so.0`, loaded with dlopen.
pub struct LibGameMode {
    handle: *mut c_void,
    request_start: RequestFn,
    request_end: RequestFn,
    query_status: RequestFn,
    error_string: ErrorStringFn,
}

// SAFETY: the library handle and function pointers are process-global and
// libgamemode's request functions may be called from any thread.
unsafe impl Send for LibGameMode {}

fn dl_error() -> String {
    // SAFETY: dlerror returns null or a NUL-terminated string valid until the next dl* call.
    unsafe {
        let err = libc::dlerror();
        if err.is_null() {
            "unknown dlopen error".into()
        } else {
            CStr::from_ptr(err).to_string_lossy().into_owned()
        }
    }
}

impl LibGameMode {
    /// Loads the client library. Fails if GameMode is not installed.
    pub fn load() -> Result<Self, String> {
        let mut handle = std::ptr::null_mut();
        for name in [c"libgamemode.so.0", c"libgamemode.so"] {
            // SAFETY: name is a valid C string.
            handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_NOW) };
            if !handle.is_null() {
                break;
            }
        }
        if handle.is_null() {
            return Err(dl_error());
        }

        let sym = |name: &CStr| -> Result<*mut c_void, String> {
            // SAFETY: handle came from a successful dlopen above.
            let ptr = unsafe { libc::dlsym(handle, name.as_ptr()) };
            if ptr.is_null() {
                Err(format!("{}: {}", name.to_string_lossy(), dl_error()))
            } else {
                Ok(ptr)
            }
        };
        let resolved = (|| {
            Ok::<_, String>((
                sym(c"real_gamemode_request_start")?,
                sym(c"real_gamemode_request_end")?,
                sym(c"real_gamemode_query_status")?,
                sym(c"real_gamemode_error_string")?,
            ))
        })();
        match resolved {
            // SAFETY: these symbols have these signatures in gamemode_client.h.
            Ok((start, end, status, error)) => unsafe {
                Ok(Self {
                    handle,
                    request_start: std::mem::transmute::<*mut c_void, RequestFn>(start),
                    request_end: std::mem::transmute::<*mut c_void, RequestFn>(end),
                    query_status: std::mem::transmute::<*mut c_void, RequestFn>(status),
                    error_string: std::mem::transmute::<*mut c_void, ErrorStringFn>(error),
                })
            },
            Err(e) => {
                // SAFETY: handle is valid and not used afterwards.
                unsafe { libc::dlclose(handle) };
                Err(e)
            }
        }
    }

    fn last_error(&self) -> String {
        // SAFETY: returns a pointer to a static buffer inside libgamemode.
        let msg = unsafe { (self.error_string)() };
        if msg.is_null() {
            return "unknown GameMode error".into();
        }
        // SAFETY: non-null result is a NUL-terminated string.
        let msg = unsafe { CStr::from_ptr(msg) }.to_string_lossy();
        if msg.is_empty() {
            "unknown GameMode error".into()
        } else {
            msg.into_owned()
        }
    }

    fn call(&self, f: RequestFn) -> Result<(), String> {
        check_bus()?;
        // SAFETY: f is one of the resolved libgamemode functions.
        if unsafe { f() } < 0 {
            Err(self.last_error())
        } else {
            Ok(())
        }
    }

    /// 0: inactive, 1: active for other clients, 2: active and this process is registered.
    pub fn query_status(&self) -> Result<i32, String> {
        check_bus()?;
        // SAFETY: resolved libgamemode function.
        let status = unsafe { (self.query_status)() };
        if status < 0 {
            Err(self.last_error())
        } else {
            Ok(status)
        }
    }
}

impl Backend for LibGameMode {
    fn start(&mut self) -> Result<(), String> {
        self.call(self.request_start)
    }

    fn end(&mut self) -> Result<(), String> {
        self.call(self.request_end)
    }
}

impl Drop for LibGameMode {
    fn drop(&mut self) {
        // SAFETY: handle came from dlopen; no function pointer is used after this.
        unsafe { libc::dlclose(self.handle) };
    }
}

// ---------------------------------------------------------------------------
// C interface
// ---------------------------------------------------------------------------

pub const EVENT_ACTIVATED: c_int = 0;
pub const EVENT_DEACTIVATED: c_int = 1;
pub const EVENT_ACTIVATE_FAILED: c_int = 2;
pub const EVENT_DEACTIVATE_FAILED: c_int = 3;

/// Called on the GameMode worker thread. `message` is empty except for failures.
pub type ReportCallback = extern "C" fn(event: c_int, message: *const c_char);

static CLIENT: Mutex<Option<Client>> = Mutex::new(None);

fn c_report(cb: Option<ReportCallback>) -> Box<dyn Fn(Report) + Send> {
    Box::new(move |report| {
        let Some(cb) = cb else { return };
        let (event, message) = match report {
            Report::Activated => (EVENT_ACTIVATED, String::new()),
            Report::Deactivated => (EVENT_DEACTIVATED, String::new()),
            Report::Failed {
                activating,
                message,
            } => (
                if activating {
                    EVENT_ACTIVATE_FAILED
                } else {
                    EVENT_DEACTIVATE_FAILED
                },
                message,
            ),
        };
        let message = std::ffi::CString::new(message.replace('\0', " ")).unwrap_or_default();
        cb(event, message.as_ptr());
    })
}

/// Requests game mode on or off. The first request to turn it on loads
/// libgamemode and starts the worker; `cb` is kept from that call. Returns
/// false, with a message in `err`, only when libgamemode cannot be loaded.
///
/// # Safety
/// `err` must be null or valid for writes of `err_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_gamemode_request(
    active: bool,
    cb: Option<ReportCallback>,
    err: *mut c_char,
    err_len: usize,
) -> bool {
    let mut client = CLIENT.lock().unwrap_or_else(|e| e.into_inner());
    if client.is_none() {
        if !active {
            return true;
        }
        let spawned = LibGameMode::load()
            .and_then(|lib| Client::spawn(Box::new(lib), c_report(cb)).map_err(|e| e.to_string()));
        match spawned {
            Ok(c) => *client = Some(c),
            Err(e) => {
                crate::ffi_util::write_c_string(err, err_len, &e);
                return false;
            }
        }
    }
    if let Some(c) = client.as_ref() {
        c.request(active);
    }
    true
}

/// Leaves game mode if needed, waits for the worker and unloads libgamemode.
#[no_mangle]
pub extern "C" fn pcsx2rs_gamemode_shutdown() {
    let client = CLIENT.lock().unwrap_or_else(|e| e.into_inner()).take();
    drop(client);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::Duration;

    #[derive(Clone, Default)]
    struct Fake {
        calls: Arc<Mutex<Vec<&'static str>>>,
        fail_start: bool,
        /// Blocks start() until a message arrives, to simulate a slow bus.
        gate: Option<Arc<Mutex<mpsc::Receiver<()>>>>,
    }

    impl Backend for Fake {
        fn start(&mut self) -> Result<(), String> {
            if let Some(gate) = &self.gate {
                gate.lock().unwrap().recv().unwrap();
            }
            self.calls.lock().unwrap().push("start");
            if self.fail_start {
                Err("daemon not running".into())
            } else {
                Ok(())
            }
        }
        fn end(&mut self) -> Result<(), String> {
            self.calls.lock().unwrap().push("end");
            Ok(())
        }
    }

    fn spawn(fake: Fake) -> (Client, mpsc::Receiver<Report>) {
        let (tx, rx) = mpsc::channel();
        let tx = Mutex::new(tx);
        let client = Client::spawn(
            Box::new(fake),
            Box::new(move |r| tx.lock().unwrap().send(r).unwrap()),
        )
        .unwrap();
        (client, rx)
    }

    const WAIT: Duration = Duration::from_secs(5);

    #[test]
    fn start_end_and_duplicates() {
        let fake = Fake::default();
        let calls = Arc::clone(&fake.calls);
        let (client, rx) = spawn(fake);

        client.request(true);
        assert_eq!(rx.recv_timeout(WAIT).unwrap(), Report::Activated);
        client.request(true); // already active: no call
        client.request(false);
        assert_eq!(rx.recv_timeout(WAIT).unwrap(), Report::Deactivated);
        client.request(false); // already inactive: no call
        drop(client);

        assert_eq!(*calls.lock().unwrap(), ["start", "end"]);
        assert!(rx.try_recv().is_err());
    }

    #[test]
    fn drop_leaves_game_mode() {
        let fake = Fake::default();
        let calls = Arc::clone(&fake.calls);
        let (client, rx) = spawn(fake);
        client.request(true);
        assert_eq!(rx.recv_timeout(WAIT).unwrap(), Report::Activated);
        drop(client);
        assert_eq!(rx.recv_timeout(WAIT).unwrap(), Report::Deactivated);
        assert_eq!(*calls.lock().unwrap(), ["start", "end"]);
    }

    #[test]
    fn failure_is_reported_and_retried() {
        let fake = Fake {
            fail_start: true,
            ..Default::default()
        };
        let calls = Arc::clone(&fake.calls);
        let (client, rx) = spawn(fake);
        client.request(true);
        assert_eq!(
            rx.recv_timeout(WAIT).unwrap(),
            Report::Failed {
                activating: true,
                message: "daemon not running".into()
            }
        );
        // Still inactive, so the next request tries again.
        client.request(true);
        assert!(matches!(
            rx.recv_timeout(WAIT).unwrap(),
            Report::Failed { .. }
        ));
        // Never entered, so shutting down makes no end() call.
        drop(client);
        assert_eq!(*calls.lock().unwrap(), ["start", "start"]);
    }

    #[test]
    fn requests_during_a_slow_call_collapse() {
        let (gate_tx, gate_rx) = mpsc::channel();
        let fake = Fake {
            gate: Some(Arc::new(Mutex::new(gate_rx))),
            ..Default::default()
        };
        let calls = Arc::clone(&fake.calls);
        let (client, rx) = spawn(fake);

        client.request(true); // worker blocks inside start()
        std::thread::sleep(Duration::from_millis(50));
        // A burst while blocked: only the last one (true) counts.
        client.request(false);
        client.request(true);
        client.request(false);
        client.request(true);
        gate_tx.send(()).unwrap();
        assert_eq!(rx.recv_timeout(WAIT).unwrap(), Report::Activated);

        drop(client);
        assert_eq!(rx.recv_timeout(WAIT).unwrap(), Report::Deactivated);
        assert_eq!(*calls.lock().unwrap(), ["start", "end"]);
    }

    #[test]
    fn ffi_turning_off_without_client_is_a_no_op() {
        // SAFETY: null error buffer is allowed.
        assert!(unsafe { pcsx2rs_gamemode_request(false, None, std::ptr::null_mut(), 0) });
        assert!(CLIENT.lock().unwrap().is_none());
    }
}
