// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Native PipeWire playback backend.
//!
//! Design:
//! - Each stream owns a `pw_thread_loop`. Every PipeWire object is created,
//!   modified and destroyed while holding that loop's lock, from the thread
//!   that calls into the C API (the PCSX2 core thread).
//! - The `process` callback runs on PipeWire's realtime data thread
//!   (`RT_PROCESS`) and only calls the C++ read callback, which reads the
//!   lock-free ring buffer in `AudioStream`. It never allocates.
//! - Samples are interleaved `f32` (F32LE on Linux targets), channel order
//!   given by [`crate::audio::layout`].
//!
//! Needs proper testing on real hardware with surround sinks.

use std::cell::Cell;
use std::ffi::{c_char, c_void};
use std::rc::Rc;
use std::time::Duration;

use pipewire as pw;
use pw::spa;
use pw::spa::pod::Pod;

use crate::audio::layout::{frames_for_ms, layout_for_channels, Position};
use crate::ffi_util::{opt_str, write_c_string};

/// Callback that fills `num_frames` interleaved frames into `buffer`.
/// Called on PipeWire's realtime thread; must be lock-free and must not block.
pub type ReadCallback =
    unsafe extern "C" fn(userdata: *mut c_void, buffer: *mut f32, num_frames: u32);

/// Callback receiving one output device: stable `name` (node.name) and a human readable `description`.
pub type DeviceCallback =
    unsafe extern "C" fn(userdata: *mut c_void, name: *const c_char, description: *const c_char);

/// Parameters for [`pcsx2rs_pw_stream_create`]. Must match `PCSX2RsPwStreamParams` in `pcsx2_rs.h`.
#[repr(C)]
pub struct StreamParams {
    pub sample_rate: u32,
    pub channels: u32,
    /// Requested PipeWire quantum, in milliseconds.
    pub latency_ms: u32,
    /// `node.name` of the target sink, or null/empty for the default sink.
    pub target_device: *const c_char,
    pub read_callback: Option<ReadCallback>,
    pub userdata: *mut c_void,
}

/// Largest stride we may have to fill: 8 channels of f32.
const MAX_CHANNELS: usize = 8;
/// Scratch size for unaligned buffers (frames). PipeWire buffers are normally aligned, so this is a fallback.
const SCRATCH_FRAMES: usize = 8192;

/// Guards against a stuck daemon during the initial connection and device enumeration.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);

struct ProcessState {
    callback: ReadCallback,
    userdata: *mut c_void,
    stride: usize,
    channels: usize,
    scratch: Box<[f32]>,
}

impl ProcessState {
    fn fill(&mut self, stream: &pw::stream::Stream) {
        let Some(mut buffer) = stream.dequeue_buffer() else {
            return;
        };
        let requested = buffer.requested();
        let datas = buffer.datas_mut();
        let Some(data) = datas.first_mut() else {
            return;
        };

        let stride = self.stride;
        let mut frames = 0usize;
        if let Some(slice) = data.data() {
            frames = slice.len() / stride;
            if requested > 0 {
                frames = frames.min(requested as usize);
            }

            let bytes = &mut slice[..frames * stride];
            // SAFETY: f32 has no invalid bit patterns; we only reinterpret when aligned.
            let (head, body, _) = unsafe { bytes.align_to_mut::<f32>() };
            if head.is_empty() {
                // SAFETY: body holds exactly frames * channels f32 values.
                unsafe { (self.callback)(self.userdata, body.as_mut_ptr(), frames as u32) };
            } else {
                frames = frames.min(self.scratch.len() / self.channels);
                let samples = frames * self.channels;
                // SAFETY: scratch is large enough for `frames` frames.
                unsafe { (self.callback)(self.userdata, self.scratch.as_mut_ptr(), frames as u32) };
                for (dst, src) in bytes
                    .as_chunks_mut::<4>()
                    .0
                    .iter_mut()
                    .zip(&self.scratch[..samples])
                {
                    *dst = src.to_ne_bytes();
                }
            }
        }

        let chunk = data.chunk_mut();
        *chunk.offset_mut() = 0;
        *chunk.stride_mut() = stride as i32;
        *chunk.size_mut() = (frames * stride) as u32;
        // `buffer` is queued back to PipeWire on drop.
    }
}

/// Opaque handle handed to C++.
///
/// Field order matters: Rust drops fields top to bottom, and we additionally
/// tear everything down explicitly in [`Drop`] under the loop lock.
pub struct PipeWireStream {
    listener: Option<pw::stream::StreamListener<ProcessState>>,
    stream: Option<pw::stream::StreamRc>,
    core: Option<pw::core::CoreRc>,
    context: Option<pw::context::ContextRc>,
    thread_loop: pw::thread_loop::ThreadLoopRc,
}

// SAFETY: the Rc handles inside are only cloned/dropped by the thread owning
// the handle (create/set_paused/destroy are called by the same C++ object, and
// always under the thread loop lock); PipeWire callbacks never touch them.
unsafe impl Send for PipeWireStream {}

fn spa_position(p: Position) -> u32 {
    use spa::sys::*;
    match p {
        Position::FrontLeft => SPA_AUDIO_CHANNEL_FL,
        Position::FrontRight => SPA_AUDIO_CHANNEL_FR,
        Position::FrontCenter => SPA_AUDIO_CHANNEL_FC,
        Position::Lfe => SPA_AUDIO_CHANNEL_LFE,
        Position::SideLeft => SPA_AUDIO_CHANNEL_SL,
        Position::SideRight => SPA_AUDIO_CHANNEL_SR,
        Position::RearLeft => SPA_AUDIO_CHANNEL_RL,
        Position::RearRight => SPA_AUDIO_CHANNEL_RR,
    }
}

fn build_format_pod(sample_rate: u32, layout: &[Position]) -> Result<Vec<u8>, String> {
    let mut info = spa::param::audio::AudioInfoRaw::new();
    info.set_format(spa::param::audio::AudioFormat::F32LE);
    info.set_rate(sample_rate);
    info.set_channels(layout.len() as u32);
    let mut position = [0u32; spa::param::audio::MAX_CHANNELS];
    for (dst, &p) in position.iter_mut().zip(layout) {
        *dst = spa_position(p);
    }
    info.set_position(position);

    let obj = pw::spa::pod::Value::Object(pw::spa::pod::Object {
        type_: spa::sys::SPA_TYPE_OBJECT_Format,
        id: spa::sys::SPA_PARAM_EnumFormat,
        properties: info.into(),
    });
    pw::spa::pod::serialize::PodSerializer::serialize(std::io::Cursor::new(Vec::new()), &obj)
        .map(|(cursor, _)| cursor.into_inner())
        .map_err(|e| format!("failed to serialize audio format: {e:?}"))
}

impl PipeWireStream {
    /// # Safety
    /// `params.target_device` must be null or a valid C string; `params.userdata`
    /// must stay valid until the stream is destroyed.
    unsafe fn new(params: &StreamParams) -> Result<Self, String> {
        let callback = params.read_callback.ok_or("read callback is null")?;
        if params.sample_rate == 0 {
            return Err("sample rate is zero".into());
        }
        let layout = layout_for_channels(params.channels)
            .ok_or_else(|| format!("unsupported channel count {}", params.channels))?;
        let channels = layout.len();
        debug_assert!(channels <= MAX_CHANNELS);
        let stride = channels * std::mem::size_of::<f32>();
        let latency_frames = frames_for_ms(params.sample_rate, params.latency_ms);

        pw::init();

        let thread_loop = pw::thread_loop::ThreadLoopRc::new(Some("pcsx2-pipewire"), None)
            .map_err(|e| format!("pw_thread_loop_new failed: {e}"))?;

        let mut this = Self {
            listener: None,
            stream: None,
            core: None,
            context: None,
            thread_loop,
        };

        // Everything below runs with the loop locked; the loop thread is only started at the end.
        let lock = this.thread_loop.lock();

        let context = pw::context::ContextRc::new(&this.thread_loop, None)
            .map_err(|e| format!("pw_context_new failed: {e}"))?;
        let core = context
            .connect_rc(None)
            .map_err(|e| format!("cannot connect to the PipeWire daemon: {e}"))?;

        let mut props = pw::properties::PropertiesBox::new();
        props.insert(*pw::keys::MEDIA_TYPE, "Audio");
        props.insert(*pw::keys::MEDIA_CATEGORY, "Playback");
        props.insert(*pw::keys::MEDIA_ROLE, "Game");
        props.insert(*pw::keys::APP_NAME, "PCSX2");
        props.insert(*pw::keys::APP_ICON_NAME, "PCSX2");
        props.insert(*pw::keys::NODE_NAME, "PCSX2");
        props.insert(*pw::keys::NODE_DESCRIPTION, "PCSX2");
        props.insert(
            *pw::keys::NODE_LATENCY,
            format!("{latency_frames}/{}", params.sample_rate),
        );
        if let Some(target) = opt_str(params.target_device) {
            props.insert(*pw::keys::TARGET_OBJECT, target);
        }

        let stream = pw::stream::StreamRc::new(core.clone(), "PCSX2 Audio", props)
            .map_err(|e| format!("pw_stream_new failed: {e}"))?;

        let state = ProcessState {
            callback,
            userdata: params.userdata,
            stride,
            channels,
            scratch: vec![0.0f32; SCRATCH_FRAMES * channels].into_boxed_slice(),
        };

        let listener = stream
            .add_local_listener_with_user_data(state)
            .process(|stream, state| state.fill(stream))
            .state_changed(|_, _, old, new| {
                if let pw::stream::StreamState::Error(msg) = &new {
                    eprintln!("[PipeWire] stream error ({old:?} -> error): {msg}");
                }
            })
            .register()
            .map_err(|e| format!("failed to register stream listener: {e}"))?;

        let pod_bytes = build_format_pod(params.sample_rate, layout)?;
        let pod = Pod::from_bytes(&pod_bytes).ok_or("invalid format pod")?;
        let mut pod_params = [pod];

        stream
            .connect(
                spa::utils::Direction::Output,
                None,
                pw::stream::StreamFlags::AUTOCONNECT
                    | pw::stream::StreamFlags::MAP_BUFFERS
                    | pw::stream::StreamFlags::RT_PROCESS,
                &mut pod_params,
            )
            .map_err(|e| format!("pw_stream_connect failed: {e}"))?;

        this.context = Some(context);
        this.core = Some(core);
        this.stream = Some(stream);
        this.listener = Some(listener);

        this.thread_loop.start();
        drop(lock);
        Ok(this)
    }

    fn set_paused(&self, paused: bool) -> Result<(), String> {
        let _lock = self.thread_loop.lock();
        match &self.stream {
            Some(s) => s
                .set_active(!paused)
                .map_err(|e| format!("pw_stream_set_active failed: {e}")),
            None => Ok(()),
        }
    }
}

impl Drop for PipeWireStream {
    fn drop(&mut self) {
        {
            let _lock = self.thread_loop.lock();
            if let Some(s) = &self.stream {
                let _ = s.disconnect();
            }
            // Listener first: its callbacks reference the stream.
            self.listener.take();
            self.stream.take();
        }
        // Stopping joins the loop thread; must not hold the lock here.
        self.thread_loop.stop();
        self.core.take();
        self.context.take();
    }
}

/// Lists PipeWire audio sinks (`media.class == Audio/Sink`), calling `cb` for each.
fn enumerate_sinks(mut cb: impl FnMut(&str, &str)) -> Result<(), String> {
    pw::init();
    let mainloop = pw::main_loop::MainLoopRc::new(None)
        .map_err(|e| format!("pw_main_loop_new failed: {e}"))?;
    let context = pw::context::ContextRc::new(&mainloop, None)
        .map_err(|e| format!("pw_context_new failed: {e}"))?;
    let core = context
        .connect_rc(None)
        .map_err(|e| format!("cannot connect to the PipeWire daemon: {e}"))?;
    let registry = core
        .get_registry()
        .map_err(|e| format!("pw_core_get_registry failed: {e}"))?;

    let found: Rc<std::cell::RefCell<Vec<(String, String)>>> = Rc::default();
    let done = Rc::new(Cell::new(false));
    let timed_out = Rc::new(Cell::new(false));

    let pending = core
        .sync(0)
        .map_err(|e| format!("pw_core_sync failed: {e}"))?;

    let _core_listener = core
        .add_listener_local()
        .done({
            let done = done.clone();
            let ml = mainloop.clone();
            move |id, seq| {
                if id == pw::core::PW_ID_CORE && seq == pending {
                    done.set(true);
                    ml.quit();
                }
            }
        })
        .register();

    let _reg_listener = registry
        .add_listener_local()
        .global({
            let found = found.clone();
            move |global| {
                if global.type_ != pw::types::ObjectType::Node {
                    return;
                }
                let Some(props) = global.props else { return };
                if props.get(*pw::keys::MEDIA_CLASS) != Some("Audio/Sink") {
                    return;
                }
                let Some(name) = props.get(*pw::keys::NODE_NAME) else {
                    return;
                };
                let desc = props
                    .get(*pw::keys::NODE_DESCRIPTION)
                    .or_else(|| props.get(*pw::keys::NODE_NICK))
                    .unwrap_or(name);
                found.borrow_mut().push((name.to_owned(), desc.to_owned()));
            }
        })
        .register();

    let timer = mainloop.loop_().add_timer({
        let timed_out = timed_out.clone();
        let ml = mainloop.clone();
        move |_| {
            timed_out.set(true);
            ml.quit();
        }
    });
    timer.update_timer(Some(CONNECT_TIMEOUT), None);

    while !done.get() && !timed_out.get() {
        mainloop.run();
    }
    if !done.get() {
        return Err("timed out waiting for the PipeWire registry".into());
    }

    for (name, desc) in found.borrow().iter() {
        cb(name, desc);
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// C interface
// ---------------------------------------------------------------------------

/// Creates and starts a playback stream. Returns null on failure and writes
/// the reason into `error_buf`.
///
/// # Safety
/// `params` must be valid; `error_buf` must be null or valid for `error_len` bytes.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_pw_stream_create(
    params: *const StreamParams,
    error_buf: *mut c_char,
    error_len: usize,
) -> *mut PipeWireStream {
    let Some(params) = params.as_ref() else {
        write_c_string(error_buf, error_len, "params is null");
        return std::ptr::null_mut();
    };
    match PipeWireStream::new(params) {
        Ok(s) => Box::into_raw(Box::new(s)),
        Err(e) => {
            write_c_string(error_buf, error_len, &e);
            std::ptr::null_mut()
        }
    }
}

/// Pauses (deactivates) or resumes the stream. Returns false on error.
///
/// # Safety
/// `stream` must be null or a pointer returned by [`pcsx2rs_pw_stream_create`].
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_pw_stream_set_paused(
    stream: *mut PipeWireStream,
    paused: bool,
) -> bool {
    match stream.as_ref() {
        Some(s) => s
            .set_paused(paused)
            .map_err(|e| eprintln!("[PipeWire] {e}"))
            .is_ok(),
        None => false,
    }
}

/// Stops and frees the stream. After this returns, the read callback is never called again.
///
/// # Safety
/// `stream` must be null or a pointer returned by [`pcsx2rs_pw_stream_create`], not yet destroyed.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_pw_stream_destroy(stream: *mut PipeWireStream) {
    if !stream.is_null() {
        drop(Box::from_raw(stream));
    }
}

/// Enumerates audio sinks. Returns false (and fills `error_buf`) if the daemon is unreachable.
///
/// # Safety
/// `callback` must be safe to call with `userdata`; `error_buf` as above.
#[no_mangle]
pub unsafe extern "C" fn pcsx2rs_pw_enumerate_devices(
    callback: Option<DeviceCallback>,
    userdata: *mut c_void,
    error_buf: *mut c_char,
    error_len: usize,
) -> bool {
    let Some(callback) = callback else {
        write_c_string(error_buf, error_len, "callback is null");
        return false;
    };
    let result = enumerate_sinks(|name, desc| {
        // Names come from C strings in PipeWire, so they never contain NUL.
        let (Ok(n), Ok(d)) = (std::ffi::CString::new(name), std::ffi::CString::new(desc)) else {
            return;
        };
        callback(userdata, n.as_ptr(), d.as_ptr());
    });
    match result {
        Ok(()) => true,
        Err(e) => {
            write_c_string(error_buf, error_len, &e);
            false
        }
    }
}

/// Returns true if a PipeWire daemon is reachable.
#[no_mangle]
pub extern "C" fn pcsx2rs_pw_is_available() -> bool {
    enumerate_sinks(|_, _| {}).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::CStr;

    #[test]
    fn format_pod_builds_for_all_layouts() {
        for ch in [2u32, 3, 4, 5, 6, 8] {
            let layout = layout_for_channels(ch).unwrap();
            let bytes = build_format_pod(48000, layout).unwrap();
            assert!(Pod::from_bytes(&bytes).is_some(), "{ch}ch pod invalid");
        }
    }

    #[test]
    fn create_rejects_bad_params() {
        let mut err = [0 as c_char; 128];
        let params = StreamParams {
            sample_rate: 48000,
            channels: 7,
            latency_ms: 20,
            target_device: std::ptr::null(),
            read_callback: None,
            userdata: std::ptr::null_mut(),
        };
        let s = unsafe { pcsx2rs_pw_stream_create(&params, err.as_mut_ptr(), err.len()) };
        assert!(s.is_null());
        let msg = unsafe { CStr::from_ptr(err.as_ptr()) }.to_str().unwrap();
        assert!(msg.contains("callback"), "{msg}");
    }
}
