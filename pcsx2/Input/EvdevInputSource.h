// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

#pragma once

#include "Input/InputSource.h"

#include <string>
#include <vector>

struct PCSX2RsEvdev;
struct PCSX2RsEvdevEvent;

/// Linux evdev controller source. Device handling lives in Rust (rust/pcsx2-rs/src/input/evdev);
/// this class adapts it to InputManager. Without USE_RUST it never initializes.
class EvdevInputSource final : public InputSource
{
public:
	EvdevInputSource();
	~EvdevInputSource() override;

	bool Initialize(SettingsInterface& si, std::unique_lock<std::mutex>& settings_lock) override;
	void UpdateSettings(SettingsInterface& si, std::unique_lock<std::mutex>& settings_lock) override;
	bool ReloadDevices() override;
	void Shutdown() override;
	bool IsInitialized() override;

	void PollEvents() override;

	std::optional<InputBindingKey> ParseKeyString(const std::string_view device, const std::string_view binding) override;
	TinyString ConvertKeyToString(InputBindingKey key, bool display = false, bool migration = false) override;
	TinyString ConvertKeyToIcon(InputBindingKey key) override;

	std::vector<std::pair<std::string, std::string>> EnumerateDevices() override;
	std::vector<InputBindingKey> EnumerateMotors() override;
	bool GetGenericBindingMapping(const std::string_view device, InputManager::GenericInputBindingMapping* mapping) override;
	InputLayout GetControllerLayout(u32 index) override;

	void UpdateMotorState(InputBindingKey key, float intensity) override;
	void UpdateMotorState(InputBindingKey large_key, InputBindingKey small_key, float large_intensity, float small_intensity) override;

private:
	struct MotorState
	{
		float large = 0.0f;
		float small = 0.0f;
	};

	static void EventCallback(void* userdata, const PCSX2RsEvdevEvent* event);
	void HandleEvent(const PCSX2RsEvdevEvent& event);
	std::vector<u32> GetSlots() const;

	PCSX2RsEvdev* m_context = nullptr;
	std::vector<MotorState> m_motors; // indexed by slot
};
