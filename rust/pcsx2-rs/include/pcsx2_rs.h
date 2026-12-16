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

#define PCSX2RS_ABI_VERSION 1u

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

#ifdef __cplusplus
}
#endif
