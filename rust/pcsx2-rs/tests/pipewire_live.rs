// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Live tests against a running PipeWire daemon, through the C interface.
//!
//! Skipped unless `PCSX2RS_PW_LIVE_TEST=1`. A headless daemon is enough:
//!
//! ```sh
//! pipewire & wireplumber &
//! pw-cli create-node adapter '{ factory.name=support.null-audio-sink node.name=pcsx2-test-sink
//!     media.class=Audio/Sink object.linger=true audio.position=[FL FR] }'
//! PCSX2RS_PW_LIVE_TEST=1 cargo test --test pipewire_live -- --test-threads=1
//! ```

#![cfg(all(target_os = "linux", feature = "pipewire"))]

use std::ffi::{c_char, c_void, CStr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use pcsx2_rs::audio::pipewire::*;

fn live() -> bool {
    std::env::var("PCSX2RS_PW_LIVE_TEST").is_ok_and(|v| v == "1")
}

struct Counter {
    frames: AtomicU64,
    calls: AtomicU64,
    channels: u32,
}

unsafe extern "C" fn read_cb(userdata: *mut c_void, buffer: *mut f32, num_frames: u32) {
    let c = &*(userdata as *const Counter);
    let samples = std::slice::from_raw_parts_mut(buffer, (num_frames * c.channels) as usize);
    samples.fill(0.0);
    c.frames.fetch_add(u64::from(num_frames), Ordering::Relaxed);
    c.calls.fetch_add(1, Ordering::Relaxed);
}

unsafe extern "C" fn device_cb(userdata: *mut c_void, name: *const c_char, desc: *const c_char) {
    let out = &mut *(userdata as *mut Vec<(String, String)>);
    out.push((
        CStr::from_ptr(name).to_string_lossy().into_owned(),
        CStr::from_ptr(desc).to_string_lossy().into_owned(),
    ));
}

fn create(counter: &Counter, sample_rate: u32, target: Option<&CStr>) -> *mut PipeWireStream {
    let params = StreamParams {
        sample_rate,
        channels: counter.channels,
        latency_ms: 20,
        target_device: target.map_or(std::ptr::null(), CStr::as_ptr),
        read_callback: Some(read_cb),
        userdata: counter as *const Counter as *mut c_void,
    };
    let mut err = [0 as c_char; 256];
    let s = unsafe { pcsx2rs_pw_stream_create(&params, err.as_mut_ptr(), err.len()) };
    assert!(
        !s.is_null(),
        "create failed: {}",
        unsafe { CStr::from_ptr(err.as_ptr()) }.to_string_lossy()
    );
    s
}

#[test]
fn enumerates_sinks() {
    if !live() {
        return;
    }
    assert!(pcsx2rs_pw_is_available());
    let mut devices: Vec<(String, String)> = Vec::new();
    let mut err = [0 as c_char; 256];
    let ok = unsafe {
        pcsx2rs_pw_enumerate_devices(
            Some(device_cb),
            &mut devices as *mut _ as *mut c_void,
            err.as_mut_ptr(),
            err.len(),
        )
    };
    assert!(ok);
    eprintln!("sinks: {devices:?}");
    assert!(!devices.is_empty(), "expected at least one Audio/Sink");
}

#[test]
fn stream_pulls_audio_pauses_and_resumes() {
    if !live() {
        return;
    }
    let counter = Counter {
        frames: AtomicU64::new(0),
        calls: AtomicU64::new(0),
        channels: 2,
    };
    let s = create(&counter, 48000, None);

    std::thread::sleep(Duration::from_millis(1000));
    let after_play = counter.frames.load(Ordering::Relaxed);
    eprintln!(
        "played {after_play} frames in {} callbacks",
        counter.calls.load(Ordering::Relaxed)
    );
    // ~48000 expected; allow generous slack for startup and scheduling.
    assert!(after_play > 24_000, "too few frames: {after_play}");

    assert!(unsafe { pcsx2rs_pw_stream_set_paused(s, true) });
    std::thread::sleep(Duration::from_millis(200)); // let in-flight cycles finish
    let paused_at = counter.frames.load(Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(500));
    let paused_end = counter.frames.load(Ordering::Relaxed);
    assert_eq!(paused_at, paused_end, "callback ran while paused");

    assert!(unsafe { pcsx2rs_pw_stream_set_paused(s, false) });
    std::thread::sleep(Duration::from_millis(500));
    assert!(
        counter.frames.load(Ordering::Relaxed) > paused_end,
        "did not resume"
    );

    unsafe { pcsx2rs_pw_stream_destroy(s) };
    let at_destroy = counter.frames.load(Ordering::Relaxed);
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(
        at_destroy,
        counter.frames.load(Ordering::Relaxed),
        "callback after destroy"
    );
}

#[test]
fn surround_layouts_and_explicit_target() {
    if !live() {
        return;
    }
    let target = std::env::var("PCSX2RS_PW_TEST_SINK").unwrap_or_else(|_| "pcsx2-test-sink".into());
    let target = std::ffi::CString::new(target).unwrap();
    for channels in [3u32, 4, 5, 6, 8] {
        let counter = Counter {
            frames: AtomicU64::new(0),
            calls: AtomicU64::new(0),
            channels,
        };
        let s = create(&counter, 44100, Some(&target));
        std::thread::sleep(Duration::from_millis(400));
        let frames = counter.frames.load(Ordering::Relaxed);
        unsafe { pcsx2rs_pw_stream_destroy(s) };
        assert!(frames > 0, "{channels}ch stream produced no callbacks");
    }
}

#[test]
fn repeated_create_destroy_is_stable() {
    if !live() {
        return;
    }
    for _ in 0..20 {
        let counter = Counter {
            frames: AtomicU64::new(0),
            calls: AtomicU64::new(0),
            channels: 2,
        };
        let s = create(&counter, 48000, None);
        std::thread::sleep(Duration::from_millis(30));
        unsafe { pcsx2rs_pw_stream_destroy(s) };
    }
}
