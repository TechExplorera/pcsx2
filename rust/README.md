# PCSX2 Rust components (Linux only)

This directory holds the Rust part of PCSX2's incremental migration to Rust.
The emulator stays a C++ program. Rust modules are built as one static library
(`pcsx2-rs`) and called through a small C interface. Modules are ported one at a
time, and the emulator must build and run after each step.

Change log, failures found along the way and their fixes (in Spanish):
[CHANGELOG.md](CHANGELOG.md).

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
    │   ├── disc/
    │   │   ├── chd.rs      CHD reader (chd crate), parent lookup, TOC sizing
    │   │   ├── flat.rs     uncompressed images (ISO/BIN/IMG) with pread
    │   │   ├── gz.rs       gzip images: zran access-point index (PCSX2 index file format)
    │   │   ├── cso.rs      CSO v1/v2 and ZSO reader (index validation, bounded reads)
    │   │   ├── lz4.rs      LZ4 block decoder with partial-decode semantics
    │   │   └── mod.rs      C interface
    │   ├── audio/
    │   │   ├── layout.rs   channel order for each AudioExpansionMode
    │   │   └── pipewire.rs native PipeWire playback backend
    │   ├── input/evdev/
    │   │   ├── caps.rs     capabilities -> buttons/axes/hats layout (pure)
    │   │   ├── binding.rs  binding strings and automatic gamepad mapping (pure)
    │   │   ├── device.rs   one /dev/input/eventN node: ioctls, events, rumble
    │   │   ├── manager.rs  slots, scanning, inotify hotplug
    │   │   └── mod.rs      C interface
    │   └── perf/
    │       ├── gamemode.rs Feral GameMode client (dlopen, worker thread)
    │       ├── dbus_addr.rs session bus reachability check
    │       └── timer.rs    thread timer slack
    ├── tests/data/chd/     small CHD fixtures made by chdman from synthetic data (make.sh)
    ├── tests/pipewire_live.rs  tests against a running PipeWire daemon
    └── tests/gamemode_live.rs  tests against a running gamemoded
```

The C++ adapters are `pcsx2/Host/PipeWireAudioStream.cpp` (an `AudioStream`),
`pcsx2/Input/EvdevInputSource.cpp` (an `InputSource`) and
`pcsx2/CDVD/RustFlatFileReader.cpp`, `pcsx2/CDVD/RustCsoFileReader.cpp`,
`pcsx2/CDVD/RustChdFileReader.cpp` and `pcsx2/CDVD/RustGzFileReader.cpp`
(`ThreadedFileReader`s).

## Building

Requirements: Rust 1.89 or newer (cargo) and `libpipewire-0.3-dev` 0.3.49 or newer.
On Debian/Ubuntu the bindings also need `libclang-dev`.

CMake builds the crate on its own. On Linux, `USE_RUST` defaults to `ON`:

```sh
cmake -B build -G Ninja ...          # add -DUSE_RUST=OFF to build without Rust
ninja -C build
```

`cmake/Pcsx2Rust.cmake` runs `cargo build --locked` into `build/rust-target/`.
It uses the release profile, or the debug profile for `CMAKE_BUILD_TYPE=Debug`.
It then links `libpcsx2_rs.a` into the `PCSX2` core library and defines
`PCSX2_RUST`, `PCSX2_RUST_PIPEWIRE`, `PCSX2_RUST_EVDEV`, `PCSX2_RUST_PERF` and
`PCSX2_RUST_DISC`. The Flatpak builds with `USE_RUST=OFF`,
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

GameMode (needs the `gamemode` package):

```sh
dbus-run-session -- sh -c 'gamemoded & sleep 1; PCSX2RS_GAMEMODE_LIVE_TEST=1 cargo test --test gamemode_live'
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

## Evdev controller source

To use it, enable **Settings → Controllers → Evdev Source** and disable the
SDL source, otherwise every controller is detected twice. It is off by default.

- **Devices:** reads `/dev/input/event*` directly. Only joysticks and gamepads
  are opened: devices with joystick/gamepad buttons, excluding touchpads and
  motion sensors. Each device takes the lowest free slot (`Evdev-0`,
  `Evdev-1`, ...).
- **Hotplug:** inotify on `/dev/input`. `IN_ATTRIB` is watched as well,
  because udev grants access only after it creates the node.
- **Bindings:** `ButtonN`, `+AxisN` / `-AxisN` / `FullAxisN` with an optional
  `~` (invert), `HatN{Up,Down,Left,Right}` (button index 128 + hat * 4 + dir,
  as in the DInput source), `LargeMotor` / `SmallMotor`.
- **Axes:** sticks are normalized to -1..1. On kernel gamepads (`BTN_SOUTH`),
  `ABS_Z`/`ABS_RZ`/`ABS_GAS`/`ABS_BRAKE` with a minimum of 0 are treated as
  triggers and normalized to 0..1. Deadzones are left to the pad settings.
- **Automatic mapping:** for devices that follow the kernel gamepad API
  (`Documentation/input/gamepad.rst`). Some drivers, e.g. `xpad`, swap
  `BTN_NORTH`/`BTN_WEST`; needs proper testing per driver.
- **Rumble:** a single `FF_RUMBLE` effect, updated in place. It needs write
  access to the node; read-only devices report no motors.
- **Robustness:** `SYN_DROPPED` triggers a full state resync. An unplug
  (`ENODEV`) is reported in the same poll.

Tests cover the pure layers and event decoding through pipes (the kernel
delivers `input_event` records the same way). This environment has no
`/dev/input` or uinput, so the source is not yet verified with real
controllers.

## ISO and other uncompressed images

Every extension without a dedicated reader (`.iso`, `.bin`, `.img`, ...) opens
with `RustFlatFileReader`. It reads the same 128 KiB chunks as
`FlatFileReader`, but with `pread(2)` instead of `fseek()` + `fread()`: no
stdio buffer in between and no shared file position. Precaching loads the
file into memory as before. Set `PCSX2_RUST_ISO=0` to go back to
`FlatFileReader`.

Verified: unit tests (whole and short last chunks, empty file, cancel, a file
that shrinks while open) and the real `ThreadedFileReader` read loop over
both readers under ASan/UBSan, identical to the source bytes. Speed is the
same as the C++ reader within noise (1 GiB from the page cache, sequential
plus 20000 random sector reads: 680-770 MB/s for both); cold reads from a
real disk were not measured. The user has run their `.iso` games with it.

## gzip disc images

`.gz` files open with `RustGzFileReader`. Like `GzippedFileReader`, it scans
the whole image once to build an index of access points every 4 MiB (Mark
Adler's zran method), saves it next to the image (setting
`EmuCore/GzipIsoIndexTemplate`, default `$(f).pindex.tmp`) and then seeks
from the nearest point. Set `PCSX2_RUST_GZ=0` to go back to
`GzippedFileReader`.

- **Same index files.** The file format is PCSX2's (`PCSX2.index.gzip.v1|`,
  packed little-endian `Access` and `Point` records), so an index written by
  either reader loads in the other one.
- **Index checks.** Header, exact length, increasing offsets, offsets inside
  the image and bit counts 0-7 are checked before use. An index that fails a
  check, or is older than the image, is rebuilt.
- **Index writes** go to a temporary file renamed into place, so a crash never
  leaves a half-written index.
- **Sequential reads** continue the open inflate stream instead of seeking
  back to an access point.
- **Dependencies:** pure Rust. zlib comes from `libz-rs-sys` (zlib-rs), linked
  without exporting C symbols, so it does not clash with PCSX2's zlib.

Verified: unit tests against the system `gzip` (random and sequential reads,
index round trip, rejected indexes, errors) and the real `ThreadedFileReader`
over both readers under ASan/UBSan on 4 generated images (48 MiB at -1 and -6,
an odd size, 5000 bytes), with 2048 and 2352-byte sectors. The data is
identical, each reader loads the other's index without rebuilding it, and the
index files are identical except for the window of the first access point,
which is never used and which `GzippedFileReader` fills from uninitialized
memory. Speed on the 48 MiB image (`-O2`): random single-sector reads 1.8x
the C++ reader, sequential reads 1.5x. Not yet tried with real game dumps.

## CHD disc images

`.chd` files open with `RustChdFileReader`, on top of the pure-Rust
[`chd`](https://crates.io/crates/chd) crate (BSD-3-Clause; zlib, LZMA,
Huffman, FLAC, zstd and the CD codecs; same `WANT_RAW_DATA_SECTOR` and
`WANT_SUBCODE` behaviour as PCSX2's libchdr build). Set `PCSX2_RUST_CHD=0` in
the environment to go back to the libchdr reader (`ChdFileReader`).

Same behaviour as `ChdFileReader`:
- parent CHDs are searched in the same directory (`*.chd`, any case, up to 32
  levels) and matched by MD5/SHA-1 as `IsHeaderParentCHD()` does;
- the image size comes from the CD track metadata (`CHT2`, else `CHTR`),
  track 1 only, because the header size is padded per track; DVD images have
  no track metadata and use the header size;
- precaching loads the file and all its parents into memory.

Differences:
- a parent whose hunk size differs from the child's is skipped (both
  libraries index parent hunks with the child's hunk size, so such a parent
  would read wrong data); a candidate that fails to open no longer ends the
  search;
- the parent search reads the directory every time instead of keeping
  libchdr's header cache;
- a panic in the decoders on a corrupt image (the `chd` crate panics on some
  bad CD hunks) becomes a read error instead of a crash. This is why the
  library is built with `panic = "unwind"`; `extern "C"` functions still abort
  rather than unwind into C++.

Verified:
- unit tests over chdman 0.264 fixtures: DVD (lzma/zlib/huff/flac, zlib,
  zstd, uncompressed, 8 KiB hunks), a child CHD with its parent, CD
  (cdlz/cdzl/cdfl, cdzs) with one and two tracks, precache and cancel, and
  byte flips and truncations of the fixtures (no panic escapes);
- the real `ThreadedFileReader` read loop (sync, async, seeks, precache) over
  both `RustChdFileReader` and libchdr's `ChdFileReader` under ASan/UBSan, on
  the fixtures and on larger generated images: identical to the source
  ISO/BIN data, same block counts.

Speed on generated data (hunk decode, this container, libchdr built `-O2`):
1.9x libchdr for LZMA DVD and CD images, 3x for zlib, 5-9x for zstd. Not yet
tried with real game dumps.

## CSO/ZSO disc images

`.cso` and `.zso` files open with `RustCsoFileReader`. The C++
`ThreadedFileReader` still provides the read thread, readahead and
precaching. Compared with the C++ `CsoFileReader` it replaces:

- **Safety:** the whole index is validated on open (monotonic, fits in the
  file, data after the index), and every frame read is bounded by the frame
  size. Under AddressSanitizer, the C++ reader overflows its 256 KiB read
  buffer on a crafted file (`CsoFileReader.cpp:276`, 264192-byte write);
  the Rust reader rejects that file on open.
- **CSO v2** (maxcso `--format=cso2`, mixed deflate/LZ4 frames) is supported;
  C++ refused anything newer than v1.
- **Dependencies:** pure Rust. Deflate comes from `miniz_oxide`; LZ4 from the
  in-tree decoder, which keeps `LZ4_decompress_safe_partial` semantics so
  alignment padding after a block is ignored.

Verified:
- round trips of CSO v1/v2 and ZSO across frame sizes, index shifts and
  short final frames;
- byte-identical output to the C++ reader (system zlib/liblz4) on generated
  v1 and ZSO images;
- the real `ThreadedFileReader` read loop (sync, async, seeks, precache) over
  both readers under ASan/UBSan.

Speed: on generated data, deflate is 0.66x the C++ speed with 2 KiB frames
and 1.23x with 16 KiB frames. LZ4 is faster than liblz4 on this very
repetitive data, so that figure says little about real images. Even the
slowest case (~870 MB/s) is far above what emulation reads (a PS2 DVD drive
delivers about 5 MB/s). Not yet tried with real game dumps.

Regenerate the cross-check images:

```sh
PCSX2RS_CSO_DUMP_DIR=/some/dir cargo test dump_images -- --ignored
```

## Runtime performance (Linux)

- **Feral GameMode:** when `gamemode` is installed, PCSX2 asks it to enter
  game mode while emulation is running and to leave it on pause or shutdown.
  gamemoded then applies its tweaks: `performance` CPU governor, niceness,
  I/O priority, optional GPU settings. Option: *Settings → Interface → Enable
  Feral GameMode* (`EmuCore/EnableGameMode`, on by default). libgamemode is
  loaded with dlopen, so it is not a build or runtime dependency. Requests run
  on a worker thread, because each one is a blocking D-Bus call; a
  pause/resume burst collapses into the last state.
- **Crash guard:** libgamemode 1.8.1 aborts the process (libdbus assertion)
  when the session bus is missing or its address is stale. Every call is
  therefore preceded by a connect check that follows libdbus's address lookup
  (`DBUS_SESSION_BUS_ADDRESS`, then `$XDG_RUNTIME_DIR/bus`).
- **GS thread timer slack:** set to 1 ns. The frame limiter sleeps on that
  thread until each present, and the default 50 µs slack lets those wakeups
  run late. Threads the GS thread creates (software renderer workers) inherit
  the value.

Verified:
- registration with a real gamemoded: status 2 while active, 0 after leaving;
- no crash when the bus is missing or stale;
- `prctl` round trip.

Not measured in games. The governor tweaks also need polkit, which this
environment does not have.

## Migration roadmap

Port low-risk, well-isolated modules first. Leave the dynamic recompilers and
the GS renderer for last (or keep them in C++).

| Step | Module | Status |
| ---- | ------ | ------ |
| 1 | Build infrastructure (CMake + cargo, CI step) | done |
| 2 | PipeWire audio output | done (tested against a headless daemon) |
| 3 | evdev input source (hotplug, rumble) | done (not yet tried on real controllers) |
| 3b | Runtime performance: GameMode, timer slack | done (not measured in games) |
| 4 | Disc image readers: CSO/ZSO | done (not yet tried with real dumps) |
| 4b | Disc image readers: CHD | done (not yet tried with real dumps) |
| 4c | Disc image readers: ISO/BIN (uncompressed) | done (verified by the user with a game) |
| 4d | Disc image readers: gzip | done (not yet tried with real dumps) |
| 5 | `common/` utilities (hashing, compression, file system) | planned |
| 6 | SPU2 core, peripherals | planned |
| – | EE/IOP/VU recompilers, GS | evaluate later |

Rules for every step:

- Keep the C++ implementation until the Rust one is verified. Add a backend or
  feature flag rather than replacing code in place.
- Every exported symbol starts with `pcsx2rs_`, is declared in `pcsx2_rs.h`,
  and does not unwind across the FFI boundary (`extern "C"` aborts on unwind;
  catch panics inside where a module must survive bad input).
- Bump `ABI_VERSION` and `PCSX2RS_ABI_VERSION` together on incompatible changes.
