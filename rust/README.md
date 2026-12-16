# PCSX2 Rust components (Linux only)

This directory holds the Rust part of PCSX2's incremental migration to Rust.
The emulator stays a C++ program. Rust modules are built as one static library
(`pcsx2-rs`) and called through a small C interface. Modules are ported one at a
time, and the emulator must build and run after each step.

## Layout

```text
rust/
├── Cargo.toml              workspace and build profiles
├── Cargo.lock              pinned dependency versions (builds use --locked)
└── pcsx2-rs/
    ├── include/pcsx2_rs.h  C interface used by the C++ code; keep it in sync with the Rust sources
    ├── src/
    │   ├── lib.rs          ABI version
    │   ├── ffi_util.rs     helpers for C strings and error buffers
    │   └── audio/
    │       ├── layout.rs   channel order for each AudioExpansionMode
    │       └── pipewire.rs native PipeWire playback backend
    └── tests/pipewire_live.rs  tests against a running PipeWire daemon
```

The C++ side lives in `pcsx2/Host/PipeWireAudioStream.cpp`. It adapts the Rust
stream to the existing `AudioStream` class.

## Building

Requirements: Rust stable (cargo) and `libpipewire-0.3-dev` 0.3.49 or newer.
On Debian/Ubuntu the bindings also need `libclang-dev`.

CMake builds the crate on its own. On Linux, `USE_RUST` defaults to `ON`:

```sh
cmake -B build -G Ninja ...          # add -DUSE_RUST=OFF to build without Rust
ninja -C build
```

`cmake/Pcsx2Rust.cmake` runs `cargo build --locked` into `build/rust-target/`.
It uses the release profile, or the debug profile for `CMAKE_BUILD_TYPE=Debug`.
It then links `libpcsx2_rs.a` into the `PCSX2` core library and defines
`PCSX2_RUST` and `PCSX2_RUST_PIPEWIRE`. The Flatpak builds with `USE_RUST=OFF`,
because the Flatpak sandbox has no cargo or network access.

## Testing

```sh
cd rust
cargo test                    # unit tests (no daemon needed)
cargo clippy --all-targets -- -D warnings
```

Live tests against a real daemon (a headless one is enough):

```sh
pipewire & wireplumber &
pw-cli create-node adapter '{ factory.name=support.null-audio-sink node.name=pcsx2-test-sink
    media.class=Audio/Sink object.linger=true audio.position=[FL FR] }'
PCSX2RS_PW_LIVE_TEST=1 cargo test --test pipewire_live -- --test-threads=1
```

## PipeWire backend

To use it, select **Settings → Audio → Backend → PipeWire (Linux)**. The output
device list shows the PipeWire sinks (`node.name`). Choose *Default* to follow
the session manager's default sink.

- **Threads:** each stream owns a `pw_thread_loop`, and all PipeWire objects are
  created and destroyed while holding its lock. The `process` callback runs on
  PipeWire's realtime thread (`RT_PROCESS`) and only calls
  `AudioStream::ReadFrames`, which reads a lock-free ring buffer.
- **Format:** interleaved F32LE. The channel count and speaker positions follow
  the expansion mode: 2.0, 2.1, 4.0, 4.1, 5.1 or 7.1.
- **Latency:** `node.latency` = output latency in frames / sample rate. With
  *Minimal Output Latency*, PipeWire uses the graph's minimum quantum. Each
  cycle fills only `pw_buffer.requested` frames.
- **Pause:** `pw_stream_set_active(false)`.
- **Teardown:** destroying the stream joins the PipeWire thread, so the C++
  callback never runs after `~PipeWireAudioStream`.

Not yet verified on real hardware with surround sinks; this needs proper testing.

## Migration roadmap

Port low-risk, well-isolated modules first. Leave the dynamic recompilers and
the GS renderer for last (or keep them in C++).

| Step | Module | Status |
| ---- | ------ | ------ |
| 1 | Build infrastructure (CMake + cargo, CI step) | done |
| 2 | PipeWire audio output | done (tested against a headless daemon) |
| 3 | evdev/udev input source (hotplug, rumble) | planned |
| 4 | Disc image readers (ISO/CSO/ZSO/CHD) | planned |
| 5 | `common/` utilities (hashing, compression, file system) | planned |
| 6 | SPU2 core, peripherals | planned |
| – | EE/IOP/VU recompilers, GS | evaluate later |

Rules for every step:

- Keep the C++ implementation until the Rust one is verified. Add a backend or
  feature flag rather than replacing code in place.
- Every exported symbol starts with `pcsx2rs_`, is declared in `pcsx2_rs.h`,
  and does not unwind across the FFI boundary (`panic = "abort"`).
- Bump `ABI_VERSION` and `PCSX2RS_ABI_VERSION` together on incompatible changes.
