// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Tests against a running gamemoded. Skipped unless PCSX2RS_GAMEMODE_LIVE_TEST=1.
//!
//!   dbus-run-session -- sh -c 'gamemoded & sleep 1; PCSX2RS_GAMEMODE_LIVE_TEST=1 cargo test --test gamemode_live'

#![cfg(target_os = "linux")]

use pcsx2_rs::perf::gamemode::{Backend, Client, LibGameMode, Report};
use std::sync::{mpsc, Mutex};
use std::time::Duration;

fn enabled() -> bool {
    std::env::var_os("PCSX2RS_GAMEMODE_LIVE_TEST").is_some_and(|v| v == "1")
}

#[test]
fn registers_with_daemon_through_worker() {
    if !enabled() {
        eprintln!("skipped: set PCSX2RS_GAMEMODE_LIVE_TEST=1");
        return;
    }

    let probe = LibGameMode::load().expect("libgamemode");
    assert_eq!(probe.query_status().unwrap(), 0, "daemon should start idle");

    let (tx, rx) = mpsc::channel();
    let tx = Mutex::new(tx);
    let client = Client::spawn(
        Box::new(LibGameMode::load().unwrap()),
        Box::new(move |r| tx.lock().unwrap().send(r).unwrap()),
    )
    .unwrap();

    client.request(true);
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)).unwrap(),
        Report::Activated
    );
    // 2 = active and this process is registered.
    assert_eq!(probe.query_status().unwrap(), 2);

    client.request(false);
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)).unwrap(),
        Report::Deactivated
    );
    assert_eq!(probe.query_status().unwrap(), 0);

    // Dropping while active must unregister.
    client.request(true);
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(10)).unwrap(),
        Report::Activated
    );
    drop(client);
    assert_eq!(probe.query_status().unwrap(), 0);

    // Direct backend use also works.
    let mut direct = LibGameMode::load().unwrap();
    direct.start().unwrap();
    assert_eq!(probe.query_status().unwrap(), 2);
    direct.end().unwrap();
}
