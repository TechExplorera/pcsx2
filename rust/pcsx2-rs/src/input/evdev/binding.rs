// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Binding strings (`Evdev-0/Button3`, `Evdev-1/-Axis0~`, `Evdev-0/Hat0Up`, ...)
//! and the automatic mapping to PCSX2's generic controller layout.

use super::caps::*;
use super::codes::*;

/// Device prefix used in binding strings and device identifiers.
pub const PREFIX: &str = "Evdev";

/// Mirrors C++ `InputModifier`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Modifier {
    None = 0,
    Negate = 1,
    FullAxis = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Motor {
    Large = 0,
    Small = 1,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    /// Button index; hat directions are buttons at `MAX_BUTTONS + hat * 4 + dir`.
    Button(u32),
    Axis {
        index: u32,
        modifier: Modifier,
        invert: bool,
    },
    Motor(Motor),
}

/// Parses the device part, `Evdev-<n>`, returning the slot.
pub fn parse_device(device: &str) -> Option<u32> {
    let n = device.strip_prefix(PREFIX)?.strip_prefix('-')?;
    if n.is_empty() || !n.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    n.parse().ok()
}

pub fn device_identifier(slot: u32) -> String {
    format!("{PREFIX}-{slot}")
}

fn parse_index_and_invert(s: &str) -> Option<(u32, bool)> {
    let (digits, invert) = match s.strip_suffix('~') {
        Some(d) => (d, true),
        None => (s, false),
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((digits.parse().ok()?, invert))
}

/// Parses the part after the slash.
pub fn parse_binding(sub: &str) -> Option<Binding> {
    if let Some(rest) = sub.strip_prefix("Button") {
        let (i, inv) = parse_index_and_invert(rest)?;
        return (!inv && i < MAX_BUTTONS).then_some(Binding::Button(i));
    }
    for (prefix, modifier) in [
        ("+Axis", Modifier::None),
        ("-Axis", Modifier::Negate),
        ("FullAxis", Modifier::FullAxis),
    ] {
        if let Some(rest) = sub.strip_prefix(prefix) {
            let (index, invert) = parse_index_and_invert(rest)?;
            return Some(Binding::Axis {
                index,
                modifier,
                invert,
            });
        }
    }
    if let Some(rest) = sub.strip_prefix("Hat") {
        let digit_end = rest.find(|c: char| !c.is_ascii_digit())?;
        let hat: u32 = rest[..digit_end].parse().ok()?;
        let dir = HAT_DIRECTIONS
            .iter()
            .position(|d| *d == &rest[digit_end..])? as u32;
        return (hat < MAX_HATS).then_some(Binding::Button(hat_button_index(hat, dir)));
    }
    match sub {
        "LargeMotor" => Some(Binding::Motor(Motor::Large)),
        "SmallMotor" => Some(Binding::Motor(Motor::Small)),
        _ => None,
    }
}

/// Formats a binding. `display` produces the human readable form; `keep_invert`
/// controls whether the `~` suffix is kept in the config form.
pub fn format_binding(slot: u32, binding: Binding, display: bool, keep_invert: bool) -> String {
    let dev = device_identifier(slot);
    match binding {
        Binding::Button(i) if i >= MAX_BUTTONS => {
            let hat = (i - MAX_BUTTONS) / 4;
            let dir = HAT_DIRECTIONS[((i - MAX_BUTTONS) % 4) as usize];
            if display {
                format!("{dev} Hat {} {dir}", hat + 1)
            } else {
                format!("{dev}/Hat{hat}{dir}")
            }
        }
        Binding::Button(i) => {
            if display {
                format!("{dev} Button {}", i + 1)
            } else {
                format!("{dev}/Button{i}")
            }
        }
        Binding::Axis {
            index,
            modifier,
            invert,
        } => {
            let m = match modifier {
                Modifier::None => "+",
                Modifier::Negate => "-",
                Modifier::FullAxis => {
                    if display {
                        "Full "
                    } else {
                        "Full"
                    }
                }
            };
            let inv = if invert && (display || keep_invert) {
                "~"
            } else {
                ""
            };
            if display {
                format!("{dev} {m}Axis {}{inv}", index + 1)
            } else {
                format!("{dev}/{m}Axis{index}{inv}")
            }
        }
        Binding::Motor(m) => {
            let name = match m {
                Motor::Large => "LargeMotor",
                Motor::Small => "SmallMotor",
            };
            if display {
                format!(
                    "{dev} {}",
                    if m == Motor::Large {
                        "Large Motor"
                    } else {
                        "Small Motor"
                    }
                )
            } else {
                format!("{dev}/{name}")
            }
        }
    }
}

/// Mirrors C++ `GenericInputBinding` (pcsx2/Config.h). Values must match.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Generic {
    DPadUp = 1,
    DPadRight = 2,
    DPadLeft = 3,
    DPadDown = 4,
    LeftStickUp = 5,
    LeftStickRight = 6,
    LeftStickDown = 7,
    LeftStickLeft = 8,
    L3 = 9,
    RightStickUp = 10,
    RightStickRight = 11,
    RightStickDown = 12,
    RightStickLeft = 13,
    R3 = 14,
    Triangle = 15,
    Circle = 16,
    Cross = 17,
    Square = 18,
    Select = 19,
    Start = 20,
    System = 21,
    L1 = 22,
    L2 = 23,
    R1 = 24,
    R2 = 25,
    SmallMotor = 26,
    LargeMotor = 27,
}

/// Automatic mapping for devices that follow the kernel gamepad API.
/// Returns an empty list for other devices (the user binds them manually).
///
/// Note: some drivers (e.g. xpad) report the Xbox X/Y buttons as BTN_NORTH/BTN_WEST
/// instead of the documented BTN_WEST/BTN_NORTH; needs proper testing per driver.
pub fn generic_mapping(layout: &Layout) -> Vec<(Generic, Binding)> {
    let mut out = Vec::new();
    if !layout.gamepad {
        return out;
    }

    let button = |code: u16| layout.button_index(code).map(Binding::Button);
    let axis = |code: u16, modifier: Modifier| {
        layout.axis_index(code).map(|index| Binding::Axis {
            index,
            modifier,
            invert: false,
        })
    };
    let mut push = |g: Generic, b: Option<Binding>| {
        if let Some(b) = b {
            out.push((g, b));
        }
    };

    push(Generic::Cross, button(BTN_SOUTH));
    push(Generic::Circle, button(BTN_EAST));
    push(Generic::Triangle, button(BTN_NORTH));
    push(Generic::Square, button(BTN_WEST));
    push(Generic::Select, button(BTN_SELECT));
    push(Generic::Start, button(BTN_START));
    push(Generic::System, button(BTN_MODE));
    push(Generic::L1, button(BTN_TL));
    push(Generic::R1, button(BTN_TR));
    push(Generic::L3, button(BTN_THUMBL));
    push(Generic::R3, button(BTN_THUMBR));

    // Analog triggers when present, digital otherwise.
    let trigger = |code: u16| {
        layout
            .axis_index(code)
            .filter(|&i| layout.axes[i as usize].kind == AxisKind::Trigger)
            .map(|index| Binding::Axis {
                index,
                modifier: Modifier::None,
                invert: false,
            })
    };
    push(Generic::L2, trigger(ABS_Z).or_else(|| button(BTN_TL2)));
    push(Generic::R2, trigger(ABS_RZ).or_else(|| button(BTN_TR2)));

    push(Generic::LeftStickLeft, axis(ABS_X, Modifier::Negate));
    push(Generic::LeftStickRight, axis(ABS_X, Modifier::None));
    push(Generic::LeftStickUp, axis(ABS_Y, Modifier::Negate));
    push(Generic::LeftStickDown, axis(ABS_Y, Modifier::None));
    push(Generic::RightStickLeft, axis(ABS_RX, Modifier::Negate));
    push(Generic::RightStickRight, axis(ABS_RX, Modifier::None));
    push(Generic::RightStickUp, axis(ABS_RY, Modifier::Negate));
    push(Generic::RightStickDown, axis(ABS_RY, Modifier::None));

    // D-pad: dedicated buttons if the driver has them, otherwise hat 0.
    let dpad = [
        (Generic::DPadUp, BTN_DPAD_UP, HAT_UP),
        (Generic::DPadDown, BTN_DPAD_DOWN, HAT_DOWN),
        (Generic::DPadLeft, BTN_DPAD_LEFT, HAT_LEFT),
        (Generic::DPadRight, BTN_DPAD_RIGHT, HAT_RIGHT),
    ];
    for (g, code, dir) in dpad {
        let hat = (!layout.hats.is_empty()).then(|| Binding::Button(hat_button_index(0, dir)));
        push(g, button(code).or(hat));
    }

    if layout.rumble {
        push(Generic::LargeMotor, Some(Binding::Motor(Motor::Large)));
        push(Generic::SmallMotor, Some(Binding::Motor(Motor::Small)));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::super::caps::test_devices::*;
    use super::*;

    #[test]
    fn device_parsing() {
        assert_eq!(parse_device("Evdev-0"), Some(0));
        assert_eq!(parse_device("Evdev-12"), Some(12));
        for bad in [
            "Evdev", "Evdev-", "Evdev-x", "SDL-0", "Evdev-1a", "Evdev--1",
        ] {
            assert_eq!(parse_device(bad), None, "{bad}");
        }
    }

    #[test]
    fn binding_roundtrip() {
        let cases = [
            ("Button3", Binding::Button(3)),
            (
                "+Axis0",
                Binding::Axis {
                    index: 0,
                    modifier: Modifier::None,
                    invert: false,
                },
            ),
            (
                "-Axis5~",
                Binding::Axis {
                    index: 5,
                    modifier: Modifier::Negate,
                    invert: true,
                },
            ),
            (
                "FullAxis2",
                Binding::Axis {
                    index: 2,
                    modifier: Modifier::FullAxis,
                    invert: false,
                },
            ),
            ("Hat0Up", Binding::Button(128)),
            ("Hat1Right", Binding::Button(128 + 7)),
            ("LargeMotor", Binding::Motor(Motor::Large)),
            ("SmallMotor", Binding::Motor(Motor::Small)),
        ];
        for (s, b) in cases {
            assert_eq!(parse_binding(s), Some(b), "{s}");
            assert_eq!(format_binding(2, b, false, true), format!("Evdev-2/{s}"));
        }
    }

    #[test]
    fn rejects_bad_bindings() {
        for bad in [
            "",
            "Button",
            "Buttonx",
            "Button128",
            "Button3~",
            "+Axis",
            "Axis1",
            "Hat0",
            "Hat9Up",
            "Hat0Diagonal",
            "Motor",
        ] {
            assert_eq!(parse_binding(bad), None, "{bad}");
        }
    }

    #[test]
    fn display_and_invert_handling() {
        let b = Binding::Axis {
            index: 1,
            modifier: Modifier::Negate,
            invert: true,
        };
        assert_eq!(format_binding(0, b, true, false), "Evdev-0 -Axis 2~");
        assert_eq!(format_binding(0, b, false, false), "Evdev-0/-Axis1");
        assert_eq!(
            format_binding(0, Binding::Button(130), true, false),
            "Evdev-0 Hat 1 Left"
        );
        assert_eq!(
            format_binding(0, Binding::Button(0), true, false),
            "Evdev-0 Button 1"
        );
        assert_eq!(
            format_binding(
                0,
                Binding::Axis {
                    index: 0,
                    modifier: Modifier::FullAxis,
                    invert: false
                },
                true,
                false
            ),
            "Evdev-0 Full Axis 1"
        );
    }

    #[test]
    fn xbox_generic_mapping() {
        let l = Layout::from_caps(&xbox());
        let m = generic_mapping(&l);
        let get = |g| m.iter().find(|(x, _)| *x == g).map(|(_, b)| *b);
        assert_eq!(get(Generic::Cross), Some(Binding::Button(0)));
        assert_eq!(
            get(Generic::L2),
            Some(Binding::Axis {
                index: 2,
                modifier: Modifier::None,
                invert: false
            })
        );
        assert_eq!(
            get(Generic::LeftStickUp),
            Some(Binding::Axis {
                index: 1,
                modifier: Modifier::Negate,
                invert: false
            })
        );
        assert_eq!(
            get(Generic::DPadLeft),
            Some(Binding::Button(hat_button_index(0, HAT_LEFT)))
        );
        assert_eq!(get(Generic::LargeMotor), Some(Binding::Motor(Motor::Large)));
        // 4 face + select/start/system + L1/R1/L3/R3 + L2/R2 + 8 stick dirs + 4 dpad + 2 motors
        assert_eq!(m.len(), 4 + 3 + 4 + 2 + 8 + 4 + 2);
        // every mapped binding must round-trip through its string form
        for (_, b) in &m {
            let s = format_binding(0, *b, false, true);
            assert_eq!(parse_binding(s.split_once('/').unwrap().1), Some(*b));
        }
    }

    #[test]
    fn non_gamepad_has_no_generic_mapping() {
        assert!(generic_mapping(&Layout::from_caps(&generic_usb())).is_empty());
    }

    #[test]
    fn generic_values_match_cpp_enum() {
        // pcsx2/Config.h: Unknown=0, DPadUp..DPadDown, LeftStick*, L3, RightStick*, R3, face, Select, Start, System, L1, L2, R1, R2, SmallMotor, LargeMotor
        assert_eq!(Generic::DPadUp as u8, 1);
        assert_eq!(Generic::L3 as u8, 9);
        assert_eq!(Generic::Cross as u8, 17);
        assert_eq!(Generic::R2 as u8, 25);
        assert_eq!(Generic::LargeMotor as u8, 27);
    }
}
