// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

// PipeWire output backend. The PipeWire side lives in Rust (rust/pcsx2-rs/src/audio/pipewire.rs);
// this file only adapts it to AudioStream. Linux only, needs proper testing with surround sinks.

#include "Host/AudioStream.h"

#include "common/Error.h"

#ifdef PCSX2_RUST_PIPEWIRE

#include "common/Assertions.h"
#include "common/Console.h"

#include "Host.h"

#include "pcsx2_rs.h"

#include <array>

namespace
{
	class PipeWireAudioStream final : public AudioStream
	{
	public:
		PipeWireAudioStream(u32 sample_rate, const AudioStreamParameters& parameters);
		~PipeWireAudioStream() override;

		void SetPaused(bool paused) override;

		bool Open(const char* device_name, bool stretch_enabled, Error* error);

	private:
		static void ReadCallback(void* userdata, float* buffer, uint32_t num_frames);

		PCSX2RsPwStream* m_stream = nullptr;
	};
} // namespace

PipeWireAudioStream::PipeWireAudioStream(u32 sample_rate, const AudioStreamParameters& parameters)
	: AudioStream(sample_rate, parameters)
{
}

PipeWireAudioStream::~PipeWireAudioStream()
{
	// Joins the PipeWire thread, so ReadCallback can no longer run once this returns.
	pcsx2rs_pw_stream_destroy(m_stream);
	m_stream = nullptr;
}

bool PipeWireAudioStream::Open(const char* device_name, bool stretch_enabled, Error* error)
{
	pxAssert(!m_stream);

	if (pcsx2rs_abi_version() != PCSX2RS_ABI_VERSION)
	{
		Error::SetStringFmt(error, "pcsx2-rs ABI mismatch (library {}, header {}).", pcsx2rs_abi_version(),
			PCSX2RS_ABI_VERSION);
		return false;
	}

	// Same channel orders as the SDL backend; rust/pcsx2-rs/src/audio/layout.rs maps them to speaker positions.
	static constexpr const std::array<SampleReader, static_cast<size_t>(AudioExpansionMode::Count)> sample_readers = {{
		// Disabled
		&StereoSampleReaderImpl,
		// StereoLFE
		&SampleReaderImpl<AudioExpansionMode::StereoLFE, READ_CHANNEL_FRONT_LEFT, READ_CHANNEL_FRONT_RIGHT,
			READ_CHANNEL_LFE>,
		// Quadraphonic
		&SampleReaderImpl<AudioExpansionMode::Quadraphonic, READ_CHANNEL_FRONT_LEFT, READ_CHANNEL_FRONT_RIGHT,
			READ_CHANNEL_REAR_LEFT, READ_CHANNEL_REAR_RIGHT>,
		// QuadraphonicLFE
		&SampleReaderImpl<AudioExpansionMode::QuadraphonicLFE, READ_CHANNEL_FRONT_LEFT, READ_CHANNEL_FRONT_RIGHT,
			READ_CHANNEL_LFE, READ_CHANNEL_REAR_LEFT, READ_CHANNEL_REAR_RIGHT>,
		// Surround51
		&SampleReaderImpl<AudioExpansionMode::Surround51, READ_CHANNEL_FRONT_LEFT, READ_CHANNEL_FRONT_RIGHT,
			READ_CHANNEL_FRONT_CENTER, READ_CHANNEL_LFE, READ_CHANNEL_REAR_LEFT, READ_CHANNEL_REAR_RIGHT>,
		// Surround71
		&SampleReaderImpl<AudioExpansionMode::Surround71, READ_CHANNEL_FRONT_LEFT, READ_CHANNEL_FRONT_RIGHT,
			READ_CHANNEL_FRONT_CENTER, READ_CHANNEL_LFE, READ_CHANNEL_SIDE_LEFT, READ_CHANNEL_SIDE_RIGHT,
			READ_CHANNEL_REAR_LEFT, READ_CHANNEL_REAR_RIGHT>,
	}};

	// The ring buffer must exist before PipeWire starts pulling from it.
	BaseInitialize(sample_readers[static_cast<size_t>(m_parameters.expansion_mode)], stretch_enabled);

	// 0 ms asks for the graph's minimum quantum.
	const u32 latency_ms = m_parameters.minimal_output_latency ? 0u : m_parameters.output_latency_ms;

	PCSX2RsPwStreamParams params = {};
	params.sample_rate = m_sample_rate;
	params.channels = m_output_channels;
	params.latency_ms = latency_ms;
	params.target_device = device_name;
	params.read_callback = &PipeWireAudioStream::ReadCallback;
	params.userdata = this;

	std::array<char, 512> error_buf = {};
	m_stream = pcsx2rs_pw_stream_create(&params, error_buf.data(), error_buf.size());
	if (!m_stream)
	{
		Error::SetStringFmt(error, "Failed to create PipeWire stream: {}", error_buf.data());
		return false;
	}

	DEV_LOG("PipeWire stream: {} Hz, {} channels, {} ms latency, device '{}'", m_sample_rate, m_output_channels,
		latency_ms, (device_name && *device_name) ? device_name : "default");
	return true;
}

void PipeWireAudioStream::SetPaused(bool paused)
{
	if (m_paused == paused)
		return;

	if (!pcsx2rs_pw_stream_set_paused(m_stream, paused))
		ERROR_LOG("Failed to {} PipeWire stream.", paused ? "pause" : "resume");

	m_paused = paused;
}

void PipeWireAudioStream::ReadCallback(void* userdata, float* buffer, uint32_t num_frames)
{
	static_cast<PipeWireAudioStream*>(userdata)->ReadFrames(buffer, num_frames);
}

std::unique_ptr<AudioStream> AudioStream::CreatePipeWireAudioStream(u32 sample_rate,
	const AudioStreamParameters& parameters, const char* device_name, bool stretch_enabled, Error* error)
{
	std::unique_ptr<PipeWireAudioStream> stream = std::make_unique<PipeWireAudioStream>(sample_rate, parameters);
	if (!stream->Open(device_name, stretch_enabled, error))
		stream.reset();

	return stream;
}

std::vector<AudioStream::DeviceInfo> AudioStream::GetPipeWireOutputDevices()
{
	std::vector<DeviceInfo> ret;
	ret.emplace_back(std::string(), TRANSLATE_STR("AudioStream", "Default"), 0);

	std::array<char, 512> error_buf = {};
	const bool ok = pcsx2rs_pw_enumerate_devices(
		[](void* userdata, const char* name, const char* description) {
			static_cast<std::vector<DeviceInfo>*>(userdata)->emplace_back(name, description, 0);
		},
		&ret, error_buf.data(), error_buf.size());
	if (!ok)
		ERROR_LOG("Failed to enumerate PipeWire devices: {}", error_buf.data());

	return ret;
}

#else // PCSX2_RUST_PIPEWIRE

std::unique_ptr<AudioStream> AudioStream::CreatePipeWireAudioStream(u32 sample_rate,
	const AudioStreamParameters& parameters, const char* device_name, bool stretch_enabled, Error* error)
{
	Error::SetStringView(error, "This build of PCSX2 does not include the PipeWire backend (Linux with USE_RUST=ON only).");
	return {};
}

std::vector<AudioStream::DeviceInfo> AudioStream::GetPipeWireOutputDevices()
{
	return {};
}

#endif // PCSX2_RUST_PIPEWIRE
