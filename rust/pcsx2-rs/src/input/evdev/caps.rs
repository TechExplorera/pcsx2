// SPDX-FileCopyrightText: 2002-2026 PCSX2 Dev Team
// SPDX-License-Identifier: GPL-3.0+

//! Device capabilities and the PCSX2-facing layout derived from them.
//!
//! Everything here is pure (no I/O) so it can be unit tested with synthetic devices.

use super::codes::*;

/// Kernel `input_absinfo` subset we use.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AbsInfo {
    pub value: i32,
    pub minimum: i32,
    pub maximum: i32,
}

/// Raw capabilities as reported by the kernel.
#[derive(Clone, Debug, Default)]
pub struct Capabilities {
    pub name: String,
    pub vendor: u16,
    pub product: u16,
    /// Supported EV_KEY codes, ascending.
    pub keys: Vec<u16>,
    /// Supported EV_ABS codes with their ranges, ascending by code.
    pub abs: Vec<(u16, AbsInfo)>,
    pub ff_rumble: bool,
    pub accelerometer: bool,
}

impl Capabilities {
    pub fn has_key(&self, code: u16) -> bool {
        self.keys.binary_search(&code).is_ok()
    }

    pub fn has_abs(&self, code: u16) -> bool {
        self.abs.iter().any(|(c, _)| *c == code)
    }

    /// True for joysticks and gamepads; false for keyboards, mice, touchpads and motion sensors.
    pub fn is_controller(&self) -> bool {
        if self.accelerometer || self.has_key(BTN_TOUCH) {
            return false;
        }
        self.keys.iter().any(|&k| {
            (BTN_JOYSTICK..BTN_DIGI).contains(&k)
                || (BTN_TRIGGER_HAPPY..=BTN_TRIGGER_HAPPY40).contains(&k)
        })
    }

    /// True if the device follows the kernel gamepad API (Documentation/input/gamepad.rst).
    pub fn is_gamepad(&self) -> bool {
        self.has_key(BTN_GAMEPAD)
    }
}

/// How an absolute axis is normalized.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AxisKind {
    /// Centered stick axis, normalized to -1..1.
    Centered,
    /// Analog trigger at rest at its minimum, normalized to 0..1.
    Trigger,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Axis {
    pub code: u16,
    pub minimum: i32,
    pub maximum: i32,
    pub kind: AxisKind,
}

impl Axis {
    /// Normalizes a raw kernel value.
    pub fn normalize(&self, raw: i32) -> f32 {
        let range = i64::from(self.maximum) - i64::from(self.minimum);
        if range <= 0 {
            return 0.0;
        }
        let t = (i64::from(raw) - i64::from(self.minimum)) as f64 / range as f64;
        let v = match self.kind {
            AxisKind::Trigger => t,
            AxisKind::Centered => t * 2.0 - 1.0,
        };
        let lo = if self.kind == AxisKind::Trigger {
            0.0
        } else {
            -1.0
        };
        v.clamp(lo, 1.0) as f32
    }
}

/// Hat directions, in the order used for binding indices.
pub const HAT_DIRECTIONS: [&str; 4] = ["Up", "Down", "Left", "Right"];
pub const HAT_UP: u32 = 0;
pub const HAT_DOWN: u32 = 1;
pub const HAT_LEFT: u32 = 2;
pub const HAT_RIGHT: u32 = 3;

/// Buttons occupy indices `0..MAX_BUTTONS`; hat directions follow at
/// `MAX_BUTTONS + hat * 4 + direction` (same scheme as the DInput source).
pub const MAX_BUTTONS: u32 = 128;
pub const MAX_HATS: u32 = 4;

/// Pressed state of the four directions for a hat's X/Y values (-1, 0, 1).
pub fn hat_directions(x: i32, y: i32) -> [bool; 4] {
    [y < 0, y > 0, x < 0, x > 0]
}

pub fn hat_button_index(hat: u32, direction: u32) -> u32 {
    MAX_BUTTONS + hat * 4 + direction
}

/// Controller family, mirrors C++ `InputLayout`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum ControllerFamily {
    Unknown = 0,
    Xbox = 1,
    Playstation = 2,
    Nintendo = 3,
    Generic = 4,
}

/// The mapping between kernel codes and PCSX2 binding indices for one device.
#[derive(Clone, Debug, Default)]
pub struct Layout {
    /// `buttons[i]` is the key code of button index `i`.
    pub buttons: Vec<u16>,
    /// `axes[i]` describes axis index `i`.
    pub axes: Vec<Axis>,
    /// Hat index -> (ABS_HATnX, ABS_HATnY) codes; both are always present.
    pub hats: Vec<(u16, u16)>,
    pub rumble: bool,
    pub gamepad: bool,
    pub family: Option<ControllerFamily>,
}

fn is_hat_code(code: u16) -> bool {
    (ABS_HAT0X..=ABS_HAT3Y).contains(&code)
}

impl Layout {
    pub fn from_caps(caps: &Capabilities) -> Self {
        let gamepad = caps.is_gamepad();

        let buttons: Vec<u16> = caps
            .keys
            .iter()
            .copied()
            .filter(|&k| k >= BTN_MISC && !(BTN_DIGI..BTN_DIGI + 0x10).contains(&k))
            .take(MAX_BUTTONS as usize)
            .collect();

        let axes = caps
            .abs
            .iter()
            .filter(|(c, _)| *c <= ABS_MISC && !is_hat_code(*c))
            .map(|&(code, info)| {
                let trigger_code = matches!(code, ABS_Z | ABS_RZ | ABS_GAS | ABS_BRAKE);
                let kind = if gamepad && trigger_code && info.minimum >= 0 {
                    AxisKind::Trigger
                } else {
                    AxisKind::Centered
                };
                Axis {
                    code,
                    minimum: info.minimum,
                    maximum: info.maximum,
                    kind,
                }
            })
            .collect();

        let hats = (0..MAX_HATS as u16)
            .map(|h| (ABS_HAT0X + h * 2, ABS_HAT0Y + h * 2))
            .filter(|&(x, y)| caps.has_abs(x) && caps.has_abs(y))
            .collect();

        let family = if !gamepad {
            None
        } else {
            Some(match caps.vendor {
                0x045e => ControllerFamily::Xbox,
                0x054c => ControllerFamily::Playstation,
                0x057e => ControllerFamily::Nintendo,
                _ => ControllerFamily::Generic,
            })
        };

        Self {
            buttons,
            axes,
            hats,
            rumble: caps.ff_rumble,
            gamepad,
            family,
        }
    }

    pub fn button_index(&self, code: u16) -> Option<u32> {
        self.buttons
            .iter()
            .position(|&c| c == code)
            .map(|i| i as u32)
    }

    pub fn axis_index(&self, code: u16) -> Option<u32> {
        self.axes
            .iter()
            .position(|a| a.code == code)
            .map(|i| i as u32)
    }

    /// Returns `(hat index, is_y_axis)` for a hat code.
    pub fn hat_for_code(&self, code: u16) -> Option<(u32, bool)> {
        self.hats.iter().enumerate().find_map(|(i, &(x, y))| {
            if code == x {
                Some((i as u32, false))
            } else if code == y {
                Some((i as u32, true))
            } else {
                None
            }
        })
    }
}

#[cfg(test)]
pub(crate) mod test_devices {
    use super::*;

    fn abs(min: i32, max: i32, value: i32) -> AbsInfo {
        AbsInfo {
            value,
            minimum: min,
            maximum: max,
        }
    }

    /// An xpad-like Xbox controller.
    pub fn xbox() -> Capabilities {
        Capabilities {
            name: "Microsoft X-Box 360 pad".into(),
            vendor: 0x045e,
            product: 0x028e,
            keys: vec![
                BTN_SOUTH, BTN_EAST, BTN_NORTH, BTN_WEST, BTN_TL, BTN_TR, BTN_SELECT, BTN_START,
                BTN_MODE, BTN_THUMBL, BTN_THUMBR,
            ],
            abs: vec![
                (ABS_X, abs(-32768, 32767, 0)),
                (ABS_Y, abs(-32768, 32767, 0)),
                (ABS_Z, abs(0, 255, 0)),
                (ABS_RX, abs(-32768, 32767, 0)),
                (ABS_RY, abs(-32768, 32767, 0)),
                (ABS_RZ, abs(0, 255, 0)),
                (ABS_HAT0X, abs(-1, 1, 0)),
                (ABS_HAT0Y, abs(-1, 1, 0)),
            ],
            ff_rumble: true,
            accelerometer: false,
        }
    }

    /// A generic DirectInput-style USB pad (joystick button range, Z/RZ as right stick).
    pub fn generic_usb() -> Capabilities {
        Capabilities {
            name: "USB Gamepad".into(),
            vendor: 0x0079,
            product: 0x0006,
            keys: (0x120..0x12c).collect(),
            abs: vec![
                (ABS_X, abs(0, 255, 128)),
                (ABS_Y, abs(0, 255, 128)),
                (ABS_Z, abs(0, 255, 128)),
                (ABS_RZ, abs(0, 255, 128)),
                (ABS_HAT0X, abs(-1, 1, 0)),
                (ABS_HAT0Y, abs(-1, 1, 0)),
            ],
            ff_rumble: false,
            accelerometer: false,
        }
    }

    pub fn ds4_motion_sensors() -> Capabilities {
        Capabilities {
            name: "Sony Wireless Controller Motion Sensors".into(),
            vendor: 0x054c,
            abs: vec![(ABS_X, abs(-32768, 32767, 0))],
            accelerometer: true,
            ..Default::default()
        }
    }

    pub fn keyboard() -> Capabilities {
        Capabilities {
            name: "AT Keyboard".into(),
            keys: (1..0x80).collect(),
            ..Default::default()
        }
    }

    pub fn touchpad() -> Capabilities {
        Capabilities {
            name: "Touchpad".into(),
            keys: vec![0x110, BTN_TOUCH],
            abs: vec![(ABS_X, abs(0, 1000, 0))],
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::test_devices::*;
    use super::*;

    #[test]
    fn classifies_devices() {
        assert!(xbox().is_controller() && xbox().is_gamepad());
        assert!(generic_usb().is_controller() && !generic_usb().is_gamepad());
        assert!(!ds4_motion_sensors().is_controller());
        assert!(!keyboard().is_controller());
        assert!(!touchpad().is_controller());
    }

    #[test]
    fn xbox_layout() {
        let l = Layout::from_caps(&xbox());
        assert_eq!(l.buttons.len(), 11);
        assert_eq!(l.button_index(BTN_SOUTH), Some(0));
        assert_eq!(l.axes.len(), 6, "hats must not be axes");
        assert_eq!(
            l.axes[l.axis_index(ABS_Z).unwrap() as usize].kind,
            AxisKind::Trigger
        );
        assert_eq!(
            l.axes[l.axis_index(ABS_X).unwrap() as usize].kind,
            AxisKind::Centered
        );
        assert_eq!(l.hats, vec![(ABS_HAT0X, ABS_HAT0Y)]);
        assert_eq!(l.hat_for_code(ABS_HAT0Y), Some((0, true)));
        assert_eq!(l.family, Some(ControllerFamily::Xbox));
        assert!(l.rumble);
    }

    #[test]
    fn generic_pad_keeps_z_centered() {
        let l = Layout::from_caps(&generic_usb());
        assert!(l.axes.iter().all(|a| a.kind == AxisKind::Centered));
        assert_eq!(l.family, None);
        assert_eq!(l.buttons.len(), 12);
    }

    #[test]
    fn normalization() {
        let stick = Axis {
            code: ABS_X,
            minimum: -32768,
            maximum: 32767,
            kind: AxisKind::Centered,
        };
        assert_eq!(stick.normalize(-32768), -1.0);
        assert_eq!(stick.normalize(32767), 1.0);
        assert!(stick.normalize(0).abs() < 1e-4);
        assert_eq!(stick.normalize(i32::MAX), 1.0, "clamped");

        let byte = Axis {
            code: ABS_X,
            minimum: 0,
            maximum: 255,
            kind: AxisKind::Centered,
        };
        assert!((byte.normalize(128)).abs() < 0.01);

        let trig = Axis {
            code: ABS_Z,
            minimum: 0,
            maximum: 1023,
            kind: AxisKind::Trigger,
        };
        assert_eq!(trig.normalize(0), 0.0);
        assert_eq!(trig.normalize(1023), 1.0);
        assert_eq!(trig.normalize(-5), 0.0);

        let empty = Axis {
            code: ABS_X,
            minimum: 5,
            maximum: 5,
            kind: AxisKind::Centered,
        };
        assert_eq!(empty.normalize(5), 0.0);
    }

    #[test]
    fn hats() {
        assert_eq!(hat_directions(0, -1), [true, false, false, false]);
        assert_eq!(hat_directions(1, 1), [false, true, false, true]);
        assert_eq!(hat_directions(0, 0), [false; 4]);
        assert_eq!(hat_button_index(0, HAT_UP), 128);
        assert_eq!(hat_button_index(1, HAT_RIGHT), 128 + 7);
    }

    #[test]
    fn button_cap_and_digitizer_filter() {
        let caps = Capabilities {
            keys: (0x100..0x300).collect(),
            ..Default::default()
        };
        let l = Layout::from_caps(&caps);
        assert_eq!(l.buttons.len(), MAX_BUTTONS as usize);
        assert!(!l.buttons.contains(&BTN_TOUCH));
    }
}
