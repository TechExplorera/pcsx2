// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

// C interface of the pcsx2-rs crate (rust/pcsx2-rs). Keep in sync with the Rust sources.
#pragma once

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#ifdef __cplusplus
extern "C" {
#endif

#define PCSX2RS_ABI_VERSION 7u

uint32_t pcsx2rs_abi_version(void);

// ---- PipeWire audio output (rust/pcsx2-rs/src/audio/pipewire.rs) ----

typedef struct PCSX2RsPwStream PCSX2RsPwStream;

// Fills num_frames interleaved float frames. Runs on PipeWire's realtime thread.
typedef void (*PCSX2RsPwReadCallback)(void* userdata, float* buffer, uint32_t num_frames);
typedef void (*PCSX2RsPwDeviceCallback)(void* userdata, const char* name, const char* description);

typedef struct PCSX2RsPwStreamParams
{
	uint32_t sample_rate;
	uint32_t channels; // 2, 3, 4, 5, 6 or 8; WAVE channel order (see audio/layout.rs)
	uint32_t latency_ms;
	const char* target_device; // node.name, NULL or "" for the default sink
	PCSX2RsPwReadCallback read_callback;
	void* userdata;
} PCSX2RsPwStreamParams;

PCSX2RsPwStream* pcsx2rs_pw_stream_create(const PCSX2RsPwStreamParams* params, char* error_buf, size_t error_len);
bool pcsx2rs_pw_stream_set_paused(PCSX2RsPwStream* stream, bool paused);
void pcsx2rs_pw_stream_destroy(PCSX2RsPwStream* stream);

bool pcsx2rs_pw_enumerate_devices(PCSX2RsPwDeviceCallback callback, void* userdata, char* error_buf, size_t error_len);
bool pcsx2rs_pw_is_available(void);

// ---- evdev controllers (rust/pcsx2-rs/src/input/evdev) ----

typedef struct PCSX2RsEvdev PCSX2RsEvdev;

enum
{
	PCSX2RS_EVDEV_EVENT_CONNECTED = 0,
	PCSX2RS_EVDEV_EVENT_DISCONNECTED = 1,
	PCSX2RS_EVDEV_EVENT_BUTTON = 2, // value 0 or 1; hats are buttons at 128 + hat * 4 + dir (Up, Down, Left, Right)
	PCSX2RS_EVDEV_EVENT_AXIS = 3, // value -1..1 (sticks) or 0..1 (analog triggers)
};

enum
{
	PCSX2RS_EVDEV_BINDING_BUTTON = 0,
	PCSX2RS_EVDEV_BINDING_AXIS = 1,
	PCSX2RS_EVDEV_BINDING_MOTOR = 2, // index 0 = large, 1 = small
};

typedef struct PCSX2RsEvdevEvent
{
	uint32_t kind;
	uint32_t slot;
	uint32_t index;
	float value;
} PCSX2RsEvdevEvent;

typedef struct PCSX2RsEvdevDeviceInfo
{
	char name[128];
	uint8_t layout; // InputLayout value
	bool rumble;
	uint32_t num_buttons;
	uint32_t num_axes;
	uint32_t num_hats;
} PCSX2RsEvdevDeviceInfo;

typedef struct PCSX2RsEvdevBinding
{
	uint32_t slot;
	uint32_t kind;
	uint32_t index;
	uint8_t modifier; // InputModifier value
	bool invert;
} PCSX2RsEvdevBinding;

typedef void (*PCSX2RsEvdevEventCallback)(void* userdata, const PCSX2RsEvdevEvent* event);
// generic is a GenericInputBinding value; binding is a full string such as "Evdev-0/Button3".
typedef void (*PCSX2RsEvdevMappingCallback)(void* userdata, uint8_t generic, const char* binding);

// dir: NULL for /dev/input. Events are delivered synchronously; callbacks may call back into this API.
PCSX2RsEvdev* pcsx2rs_evdev_create(const char* dir, PCSX2RsEvdevEventCallback callback, void* userdata);
void pcsx2rs_evdev_destroy(PCSX2RsEvdev* evdev);
void pcsx2rs_evdev_poll(PCSX2RsEvdev* evdev, PCSX2RsEvdevEventCallback callback, void* userdata);
bool pcsx2rs_evdev_rescan(PCSX2RsEvdev* evdev, PCSX2RsEvdevEventCallback callback, void* userdata);
uint32_t pcsx2rs_evdev_slots(const PCSX2RsEvdev* evdev, uint32_t* out, uint32_t max);
bool pcsx2rs_evdev_device_info(const PCSX2RsEvdev* evdev, uint32_t slot, PCSX2RsEvdevDeviceInfo* info);
bool pcsx2rs_evdev_generic_mapping(const PCSX2RsEvdev* evdev, uint32_t slot, PCSX2RsEvdevMappingCallback callback, void* userdata);
bool pcsx2rs_evdev_set_rumble(PCSX2RsEvdev* evdev, uint32_t slot, float large, float small);
bool pcsx2rs_evdev_parse_binding(const char* device, size_t device_len, const char* binding, size_t binding_len,
	PCSX2RsEvdevBinding* out);
bool pcsx2rs_evdev_format_binding(const PCSX2RsEvdevBinding* binding, bool display, bool keep_invert, char* buf, size_t len);

// ---------------------------------------------------------------------------
// Host performance (PCSX2_RUST_PERF)
// ---------------------------------------------------------------------------

enum
{
	PCSX2RS_GAMEMODE_ACTIVATED = 0,
	PCSX2RS_GAMEMODE_DEACTIVATED = 1,
	PCSX2RS_GAMEMODE_ACTIVATE_FAILED = 2,
	PCSX2RS_GAMEMODE_DEACTIVATE_FAILED = 3,
};

// Called on the GameMode worker thread; message is empty except for failures.
typedef void (*PCSX2RsGameModeCallback)(int event, const char* message);

// Asks Feral GameMode to be entered or left. Returns immediately; the D-Bus call runs on a worker
// thread and its result goes to callback (kept from the first successful call). Returns false, with
// a message in err, only when libgamemode is not installed.
bool pcsx2rs_gamemode_request(bool active, PCSX2RsGameModeCallback callback, char* err, size_t err_len);
// Leaves game mode if needed and unloads libgamemode.
void pcsx2rs_gamemode_shutdown(void);

// Sets the calling thread's timer slack (0 = default). New threads it creates inherit the value.
bool pcsx2rs_set_thread_timer_slack(uint64_t ns);

// ---------------------------------------------------------------------------
// Disc images (PCSX2_RUST_DISC)
// ---------------------------------------------------------------------------

// CSO v1/v2 and ZSO reader. A handle is not thread-safe; serialize calls on it.
typedef struct PCSX2RsCso PCSX2RsCso;

// Returns NULL with a message in err on failure.
PCSX2RsCso* pcsx2rs_cso_open(const char* path, char* err, size_t err_len);
void pcsx2rs_cso_close(PCSX2RsCso* cso);
uint32_t pcsx2rs_cso_frame_size(const PCSX2RsCso* cso);
// Uncompressed image size.
uint64_t pcsx2rs_cso_total_bytes(const PCSX2RsCso* cso);
// Compressed file size (memory needed to precache).
uint64_t pcsx2rs_cso_file_size(const PCSX2RsCso* cso);
// Reads one frame into dst (at least frame_size bytes). Returns the number of valid bytes, or -1.
int32_t pcsx2rs_cso_read_frame(PCSX2RsCso* cso, uint32_t frame, void* dst, size_t dst_len, char* err, size_t err_len);
// Return false to cancel.
typedef bool (*PCSX2RsProgressCallback)(void* userdata, uint64_t done, uint64_t total);
// Loads the whole compressed file into memory; afterwards reads never touch the disk.
bool pcsx2rs_cso_precache(PCSX2RsCso* cso, PCSX2RsProgressCallback progress, void* userdata, char* err, size_t err_len);

// CHD reader (parents are looked up in the same directory). A handle is not thread-safe.
typedef struct PCSX2RsChd PCSX2RsChd;

// Returns NULL with a message in err on failure.
PCSX2RsChd* pcsx2rs_chd_open(const char* path, char* err, size_t err_len);
void pcsx2rs_chd_close(PCSX2RsChd* chd);
// Bytes per hunk, the unit pcsx2rs_chd_read_hunk reads.
uint32_t pcsx2rs_chd_hunk_bytes(const PCSX2RsChd* chd);
// Bytes per sector as stored: 2448 for CD images, 2048 for DVD images.
uint32_t pcsx2rs_chd_unit_bytes(const PCSX2RsChd* chd);
// Image size: track 1 frames from the CD metadata, else the header's unit count.
uint64_t pcsx2rs_chd_total_bytes(const PCSX2RsChd* chd);
// Whether pcsx2rs_chd_total_bytes came from CD track metadata.
bool pcsx2rs_chd_toc_valid(const PCSX2RsChd* chd);
uint32_t pcsx2rs_chd_parent_count(const PCSX2RsChd* chd);
// Size of the file plus its parents (memory needed to precache).
uint64_t pcsx2rs_chd_file_size(const PCSX2RsChd* chd);
// Decompresses one hunk into dst (at least hunk_bytes). Returns hunk_bytes, or -1.
int32_t pcsx2rs_chd_read_hunk(PCSX2RsChd* chd, uint32_t hunk, void* dst, size_t dst_len, char* err, size_t err_len);
// Loads the file and its parents into memory.
bool pcsx2rs_chd_precache(PCSX2RsChd* chd, PCSX2RsProgressCallback progress, void* userdata, char* err, size_t err_len);

// Uncompressed images (ISO/BIN/IMG). Reads use pread(2). A handle is not thread-safe.
typedef struct PCSX2RsFlat PCSX2RsFlat;
#define PCSX2RS_FLAT_CHUNK_SIZE 131072u

// Returns NULL with a message in err on failure (including an empty file).
PCSX2RsFlat* pcsx2rs_flat_open(const char* path, char* err, size_t err_len);
void pcsx2rs_flat_close(PCSX2RsFlat* flat);
uint64_t pcsx2rs_flat_size(const PCSX2RsFlat* flat);
// Reads one chunk (PCSX2RS_FLAT_CHUNK_SIZE bytes, the last one shorter). Returns its length, or -1.
int32_t pcsx2rs_flat_read_chunk(const PCSX2RsFlat* flat, uint64_t chunk, void* dst, size_t dst_len, char* err, size_t err_len);
// Loads the whole file into memory.
bool pcsx2rs_flat_precache(PCSX2RsFlat* flat, PCSX2RsProgressCallback progress, void* userdata, char* err, size_t err_len);

// Gzip images with an access index (same .pindex file format as GzippedFileReader). Not thread-safe.
typedef struct PCSX2RsGz PCSX2RsGz;
#define PCSX2RS_GZ_INDEX_LOADED 0
#define PCSX2RS_GZ_INDEX_BUILT 1
#define PCSX2RS_GZ_INDEX_BUILT_NOT_SAVED 2

// Loads the index from index_path (may be NULL) or builds it, reporting compressed bytes
// through progress (return false to cancel) and saving it. *source tells which happened.
PCSX2RsGz* pcsx2rs_gz_open(const char* path, const char* index_path, PCSX2RsProgressCallback progress,
	void* userdata, int32_t* source, char* err, size_t err_len);
void pcsx2rs_gz_close(PCSX2RsGz* gz);
uint64_t pcsx2rs_gz_size(const PCSX2RsGz* gz);
// Distance between access points; reads of this size at multiples of it are cheapest.
uint32_t pcsx2rs_gz_span(const PCSX2RsGz* gz);
// Reads up to len bytes at offset. Returns the number read (short only at the end), or -1.
int32_t pcsx2rs_gz_read(PCSX2RsGz* gz, uint64_t offset, void* dst, size_t len, char* err, size_t err_len);

#ifdef __cplusplus
}
#endif
