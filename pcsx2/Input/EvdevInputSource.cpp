// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

// Linux evdev controller source. Devices, hotplug, event decoding, binding strings and rumble are
// implemented in Rust (rust/pcsx2-rs/src/input/evdev); this file maps them onto InputManager.
// Needs proper testing with a wide range of controllers and drivers.

#include "Input/EvdevInputSource.h"

#include "common/Console.h"

#include "fmt/format.h"

#ifdef PCSX2_RUST_EVDEV

#include "pcsx2_rs.h"

#include <array>

static_assert(static_cast<u8>(InputModifier::None) == 0 && static_cast<u8>(InputModifier::Negate) == 1 &&
				  static_cast<u8>(InputModifier::FullAxis) == 2,
	"InputModifier values are shared with rust/pcsx2-rs/src/input/evdev/binding.rs");
static_assert(static_cast<u8>(GenericInputBinding::DPadUp) == 1 && static_cast<u8>(GenericInputBinding::Cross) == 17 &&
				  static_cast<u8>(GenericInputBinding::LargeMotor) == 27 && static_cast<u8>(GenericInputBinding::Count) == 28,
	"GenericInputBinding values are shared with rust/pcsx2-rs/src/input/evdev/binding.rs");
static_assert(static_cast<u8>(InputLayout::Xbox) == 1 && static_cast<u8>(InputLayout::Playstation) == 2 &&
				  static_cast<u8>(InputLayout::Nintendo) == 3 && static_cast<u8>(InputLayout::Generic) == 4,
	"InputLayout values are shared with rust/pcsx2-rs/src/input/evdev/caps.rs");

static std::string GetDeviceIdentifier(u32 slot)
{
	return fmt::format("Evdev-{}", slot);
}

EvdevInputSource::EvdevInputSource() = default;

EvdevInputSource::~EvdevInputSource()
{
	pcsx2rs_evdev_destroy(m_context);
}

bool EvdevInputSource::Initialize(SettingsInterface& si, std::unique_lock<std::mutex>& settings_lock)
{
	if (m_context)
		return true;

	if (pcsx2rs_abi_version() != PCSX2RS_ABI_VERSION)
	{
		Console.Error("(EvdevInputSource) pcsx2-rs ABI mismatch (library %u, header %u).", pcsx2rs_abi_version(),
			PCSX2RS_ABI_VERSION);
		return false;
	}

	m_context = pcsx2rs_evdev_create(nullptr, nullptr, nullptr);
	if (!m_context)
		return false;

	// Announce controllers that were already plugged in, now that their info can be queried.
	for (const u32 slot : GetSlots())
		HandleEvent({.kind = PCSX2RS_EVDEV_EVENT_CONNECTED, .slot = slot, .index = 0, .value = 0.0f});

	return true;
}

void EvdevInputSource::UpdateSettings(SettingsInterface& si, std::unique_lock<std::mutex>& settings_lock)
{
}

bool EvdevInputSource::ReloadDevices()
{
	if (!m_context)
		return false;

	// Detect removals first, then open anything new.
	pcsx2rs_evdev_poll(m_context, &EvdevInputSource::EventCallback, this);
	return pcsx2rs_evdev_rescan(m_context, &EvdevInputSource::EventCallback, this);
}

void EvdevInputSource::Shutdown()
{
	if (!m_context)
		return;

	for (const u32 slot : GetSlots())
	{
		InputManager::OnInputDeviceDisconnected(
			{{.source_type = InputSourceType::Evdev, .source_index = slot}}, GetDeviceIdentifier(slot));
	}

	pcsx2rs_evdev_destroy(m_context);
	m_context = nullptr;
	m_motors.clear();
}

bool EvdevInputSource::IsInitialized()
{
	return (m_context != nullptr);
}

void EvdevInputSource::PollEvents()
{
	if (m_context)
		pcsx2rs_evdev_poll(m_context, &EvdevInputSource::EventCallback, this);
}

void EvdevInputSource::EventCallback(void* userdata, const PCSX2RsEvdevEvent* event)
{
	static_cast<EvdevInputSource*>(userdata)->HandleEvent(*event);
}

void EvdevInputSource::HandleEvent(const PCSX2RsEvdevEvent& event)
{
	switch (event.kind)
	{
		case PCSX2RS_EVDEV_EVENT_CONNECTED:
		{
			PCSX2RsEvdevDeviceInfo info = {};
			const char* name = "Controller";
			if (pcsx2rs_evdev_device_info(m_context, event.slot, &info))
				name = info.name;
			if (event.slot >= m_motors.size())
				m_motors.resize(event.slot + 1);
			m_motors[event.slot] = {};
			InputManager::OnInputDeviceConnected(GetDeviceIdentifier(event.slot), name);
			break;
		}

		case PCSX2RS_EVDEV_EVENT_DISCONNECTED:
			InputManager::OnInputDeviceDisconnected(
				{{.source_type = InputSourceType::Evdev, .source_index = event.slot}}, GetDeviceIdentifier(event.slot));
			break;

		case PCSX2RS_EVDEV_EVENT_BUTTON:
			InputManager::InvokeEvents(
				MakeGenericControllerButtonKey(InputSourceType::Evdev, event.slot, static_cast<s32>(event.index)), event.value);
			break;

		case PCSX2RS_EVDEV_EVENT_AXIS:
			InputManager::InvokeEvents(
				MakeGenericControllerAxisKey(InputSourceType::Evdev, event.slot, static_cast<s32>(event.index)), event.value);
			break;

		default:
			break;
	}
}

std::vector<u32> EvdevInputSource::GetSlots() const
{
	std::vector<u32> slots(pcsx2rs_evdev_slots(m_context, nullptr, 0));
	slots.resize(pcsx2rs_evdev_slots(m_context, slots.data(), static_cast<u32>(slots.size())));
	return slots;
}

std::optional<InputBindingKey> EvdevInputSource::ParseKeyString(const std::string_view device, const std::string_view binding)
{
	PCSX2RsEvdevBinding b = {};
	if (!pcsx2rs_evdev_parse_binding(device.data(), device.size(), binding.data(), binding.size(), &b))
		return std::nullopt;

	InputBindingKey key = {};
	key.source_type = InputSourceType::Evdev;
	key.source_index = b.slot;
	key.data = b.index;
	switch (b.kind)
	{
		case PCSX2RS_EVDEV_BINDING_BUTTON:
			key.source_subtype = InputSubclass::ControllerButton;
			break;
		case PCSX2RS_EVDEV_BINDING_AXIS:
			key.source_subtype = InputSubclass::ControllerAxis;
			key.modifier = static_cast<InputModifier>(b.modifier);
			key.invert = b.invert;
			break;
		case PCSX2RS_EVDEV_BINDING_MOTOR:
			key.source_subtype = InputSubclass::ControllerMotor;
			break;
		default:
			return std::nullopt;
	}
	return key;
}

TinyString EvdevInputSource::ConvertKeyToString(InputBindingKey key, bool display, bool migration)
{
	TinyString ret;
	if (key.source_type != InputSourceType::Evdev)
		return ret;

	PCSX2RsEvdevBinding b = {};
	b.slot = key.source_index;
	b.index = key.data;
	switch (key.source_subtype)
	{
		case InputSubclass::ControllerButton:
			b.kind = PCSX2RS_EVDEV_BINDING_BUTTON;
			break;
		case InputSubclass::ControllerAxis:
			b.kind = PCSX2RS_EVDEV_BINDING_AXIS;
			b.modifier = static_cast<u8>(key.modifier);
			b.invert = key.invert;
			break;
		case InputSubclass::ControllerMotor:
			b.kind = PCSX2RS_EVDEV_BINDING_MOTOR;
			break;
		default:
			return ret;
	}

	std::array<char, 64> buf = {};
	if (pcsx2rs_evdev_format_binding(&b, display, migration || !ShouldIgnoreInversion(), buf.data(), buf.size()))
		ret.assign(buf.data());
	return ret;
}

TinyString EvdevInputSource::ConvertKeyToIcon(InputBindingKey key)
{
	return {};
}

std::vector<std::pair<std::string, std::string>> EvdevInputSource::EnumerateDevices()
{
	std::vector<std::pair<std::string, std::string>> ret;
	for (const u32 slot : GetSlots())
	{
		PCSX2RsEvdevDeviceInfo info = {};
		if (pcsx2rs_evdev_device_info(m_context, slot, &info))
			ret.emplace_back(GetDeviceIdentifier(slot), info.name);
	}
	return ret;
}

std::vector<InputBindingKey> EvdevInputSource::EnumerateMotors()
{
	std::vector<InputBindingKey> ret;
	for (const u32 slot : GetSlots())
	{
		PCSX2RsEvdevDeviceInfo info = {};
		if (pcsx2rs_evdev_device_info(m_context, slot, &info) && info.rumble)
		{
			ret.push_back(MakeGenericControllerMotorKey(InputSourceType::Evdev, slot, 0));
			ret.push_back(MakeGenericControllerMotorKey(InputSourceType::Evdev, slot, 1));
		}
	}
	return ret;
}

bool EvdevInputSource::GetGenericBindingMapping(const std::string_view device, InputManager::GenericInputBindingMapping* mapping)
{
	PCSX2RsEvdevBinding b = {};
	// Any valid binding works to extract the slot from "Evdev-N".
	static constexpr std::string_view probe = "Button0";
	if (!m_context || !pcsx2rs_evdev_parse_binding(device.data(), device.size(), probe.data(), probe.size(), &b))
		return false;

	return pcsx2rs_evdev_generic_mapping(
		m_context, b.slot,
		[](void* userdata, uint8_t generic, const char* binding) {
			static_cast<InputManager::GenericInputBindingMapping*>(userdata)->emplace_back(
				static_cast<GenericInputBinding>(generic), binding);
		},
		mapping);
}

InputLayout EvdevInputSource::GetControllerLayout(u32 index)
{
	PCSX2RsEvdevDeviceInfo info = {};
	if (m_context && pcsx2rs_evdev_device_info(m_context, index, &info))
		return static_cast<InputLayout>(info.layout);
	return InputLayout::Unknown;
}

void EvdevInputSource::UpdateMotorState(InputBindingKey key, float intensity)
{
	if (!m_context || key.source_subtype != InputSubclass::ControllerMotor || key.source_index >= m_motors.size())
		return;

	MotorState& ms = m_motors[key.source_index];
	(key.data == 0 ? ms.large : ms.small) = intensity;
	pcsx2rs_evdev_set_rumble(m_context, key.source_index, ms.large, ms.small);
}

void EvdevInputSource::UpdateMotorState(InputBindingKey large_key, InputBindingKey small_key, float large_intensity, float small_intensity)
{
	if (!m_context || large_key.source_index != small_key.source_index ||
		large_key.source_subtype != InputSubclass::ControllerMotor || small_key.source_subtype != InputSubclass::ControllerMotor ||
		large_key.source_index >= m_motors.size())
	{
		UpdateMotorState(large_key, large_intensity);
		UpdateMotorState(small_key, small_intensity);
		return;
	}

	MotorState& ms = m_motors[large_key.source_index];
	ms.large = large_intensity;
	ms.small = small_intensity;
	pcsx2rs_evdev_set_rumble(m_context, large_key.source_index, ms.large, ms.small);
}

#else // PCSX2_RUST_EVDEV

EvdevInputSource::EvdevInputSource() = default;
EvdevInputSource::~EvdevInputSource() = default;

bool EvdevInputSource::Initialize(SettingsInterface& si, std::unique_lock<std::mutex>& settings_lock)
{
	Console.Error("(EvdevInputSource) This build does not include the evdev source (Linux with USE_RUST=ON only).");
	return false;
}

void EvdevInputSource::UpdateSettings(SettingsInterface& si, std::unique_lock<std::mutex>& settings_lock) {}
bool EvdevInputSource::ReloadDevices() { return false; }
void EvdevInputSource::Shutdown() {}
bool EvdevInputSource::IsInitialized() { return false; }
void EvdevInputSource::PollEvents() {}
std::optional<InputBindingKey> EvdevInputSource::ParseKeyString(const std::string_view, const std::string_view) { return std::nullopt; }
TinyString EvdevInputSource::ConvertKeyToString(InputBindingKey, bool, bool) { return {}; }
TinyString EvdevInputSource::ConvertKeyToIcon(InputBindingKey) { return {}; }
std::vector<std::pair<std::string, std::string>> EvdevInputSource::EnumerateDevices() { return {}; }
std::vector<InputBindingKey> EvdevInputSource::EnumerateMotors() { return {}; }
bool EvdevInputSource::GetGenericBindingMapping(const std::string_view, InputManager::GenericInputBindingMapping*) { return false; }
InputLayout EvdevInputSource::GetControllerLayout(u32) { return InputLayout::Unknown; }
void EvdevInputSource::UpdateMotorState(InputBindingKey, float) {}
void EvdevInputSource::UpdateMotorState(InputBindingKey, InputBindingKey, float, float) {}
void EvdevInputSource::EventCallback(void*, const PCSX2RsEvdevEvent*) {}
void EvdevInputSource::HandleEvent(const PCSX2RsEvdevEvent&) {}
std::vector<u32> EvdevInputSource::GetSlots() const { return {}; }

#endif // PCSX2_RUST_EVDEV
