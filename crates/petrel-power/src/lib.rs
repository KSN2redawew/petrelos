// SPDX-License-Identifier: GPL-3.0-or-later
//! What the phone knows about its battery.
//!
//! The level comes from a fuel gauge, which on this phone sits behind the audio processor. `Gauge`
//! asks it, if an image starts that one. The power chips still measure the voltage. A voltage is not a level: it falls under load
//! and rises on the charger, so none is made up from it.

mod gauge;

use std::fs;
use std::path::{Path, PathBuf};

pub use gauge::Gauge;

/// Everything is `None` that the phone does not say.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Battery {
    /// The gauge's level, 0 to 100.
    pub percent: Option<u8>,
    pub state: Option<State>,
    pub millivolts: Option<u32>,
    /// What comes in at the charging port.
    pub input_milliamps: Option<i32>,
    /// What the charging chip gives the battery. Which sign charging has is not known yet.
    pub charge_milliamps: Option<i32>,
    pub celsius: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Charging,
    Discharging,
    /// It has power, but does not charge.
    NotCharging,
    Full,
}

/// `None` if nothing is known. A measurement can take some milliseconds: do not call this while
/// drawing a frame.
pub fn battery() -> Option<Battery> {
    battery_in(Path::new("/sys"))
}

fn battery_in(sys: &Path) -> Option<Battery> {
    let gauge = gauge(&sys.join("class/power_supply")).unwrap_or_default();
    let adc = |name: &str| {
        entries(&sys.join("bus/iio/devices")).find_map(|device| number(&device.join(name)))
    };
    let battery = Battery {
        millivolts: gauge
            .millivolts
            // This driver gives microvolts and microamperes.
            .or_else(|| positive(adc("in_voltage_pmih010x_vbat_sns_qbg_input")? / 1000))
            .or_else(|| vbat_sensor(&sys.join("class/thermal"))),
        input_milliamps: adc("in_current_pmih010x_iin_input").and_then(milli),
        charge_milliamps: gauge
            .charge_milliamps
            .or_else(|| adc("in_current_pmih010x_ichg_fb_input").and_then(milli)),
        ..gauge
    };
    (battery != Battery::default()).then_some(battery)
}

/// The battery as the kernel's power supply class has it, if a driver is there.
fn gauge(supplies: &Path) -> Option<Battery> {
    let battery = entries(supplies).find(|supply| {
        // A mouse or a pen has a battery of the scope "Device".
        text(&supply.join("type")).as_deref() == Some("Battery")
            && text(&supply.join("scope")).as_deref() != Some("Device")
    })?;
    let percent = number(&battery.join("capacity"))
        .and_then(|level| u8::try_from(level).ok())
        .filter(|level| *level <= 100);
    let mut saw_online = false;
    let mut plugged = false;
    for supply in entries(supplies) {
        if text(&supply.join("type")).as_deref() != Some("Battery")
            && let Some(online) = number(&supply.join("online"))
        {
            saw_online = true;
            plugged |= online == 1;
        }
    }
    let charge_milliamps = number(&battery.join("current_now")).and_then(milli);
    let state = if saw_online {
        if plugged {
            if percent == Some(100) {
                Some(State::Full)
            } else {
                Some(State::Charging)
            }
        } else {
            Some(State::Discharging)
        }
    } else {
        match charge_milliamps {
            Some(..0) => Some(State::Discharging),
            Some(1..) => Some(State::Charging),
            Some(0) => {
                if percent == Some(100) {
                    Some(State::Full)
                } else {
                    Some(State::NotCharging)
                }
            }
            None => match text(&battery.join("status")).as_deref() {
                Some("Charging") => Some(State::Charging),
                Some("Discharging") => Some(State::Discharging),
                Some("Not charging") => Some(State::NotCharging),
                Some("Full") => Some(State::Full),
                _ => None,
            },
        }
    };
    let celsius = number(&battery.join("temp"))
        .map(|value| value as f32 / 10.0)
        .filter(|value| (-40.0..120.0).contains(value));
    Some(Battery {
        percent,
        state,
        millivolts: number(&battery.join("voltage_now")).and_then(|value| positive(value / 1000)),
        charge_milliamps,
        celsius,
        ..Battery::default()
    })
}

/// The power chip's guard against low voltage. The kernel shows it as a temperature sensor, but the
/// value is in millivolts.
fn vbat_sensor(sensors: &Path) -> Option<u32> {
    entries(sensors)
        .filter(|sensor| text(&sensor.join("type")).as_deref() == Some("vbat"))
        .find_map(|sensor| positive(number(&sensor.join("temp"))?))
}

/// The directory's entries in a fixed order. None if it is not there.
fn entries(directory: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    let mut paths: Vec<_> = fs::read_dir(directory)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .collect();
    paths.sort();
    paths.into_iter()
}

fn text(file: &Path) -> Option<String> {
    Some(fs::read_to_string(file).ok()?.trim().to_owned())
}

fn number(file: &Path) -> Option<i64> {
    text(file)?.parse().ok()
}

/// A sensor that is off says 0.
fn positive(value: i64) -> Option<u32> {
    u32::try_from(value).ok().filter(|value| *value > 0)
}

fn milli(micro: i64) -> Option<i32> {
    i32::try_from(micro / 1000).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A directory like /sys with these files, removed at the end.
    struct Sys(PathBuf);

    impl Sys {
        fn new(name: &str, files: &[(&str, &str)]) -> Self {
            let name = format!("petrel-power-{name}-{}", std::process::id());
            let root = std::env::temp_dir().join(name);
            for (path, text) in files {
                let path = root.join(path);
                fs::create_dir_all(path.parent().unwrap()).unwrap();
                fs::write(path, format!("{text}\n")).unwrap();
            }
            Self(root)
        }
    }

    impl Drop for Sys {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    const VBAT: [(&str, &str); 4] = [
        ("class/thermal/thermal_zone0/type", "pm8550-bcl-vbat"),
        ("class/thermal/thermal_zone0/temp", "0"),
        ("class/thermal/thermal_zone7/type", "vbat"),
        ("class/thermal/thermal_zone7/temp", "4012"),
    ];

    #[test]
    fn nothing_is_known() {
        let sys = Sys::new("nothing", &[]);
        assert_eq!(battery_in(&sys.0), None);
        let off = [
            ("class/thermal/thermal_zone7/type", "vbat"),
            ("class/thermal/thermal_zone7/temp", "0"),
        ];
        let sys = Sys::new("off", &off);
        assert_eq!(battery_in(&sys.0), None);
    }

    #[test]
    fn a_voltage_is_not_a_level() {
        let sys = Sys::new("voltage", &VBAT);
        let expected = Battery {
            millivolts: Some(4012),
            ..Battery::default()
        };
        assert_eq!(battery_in(&sys.0), Some(expected));
    }

    #[test]
    fn prefers_the_converter_to_the_guard() {
        let adc = [
            (
                "bus/iio/devices/iio:device0/in_voltage_pmih010x_vbat_sns_qbg_input",
                "3987654",
            ),
            (
                "bus/iio/devices/iio:device0/in_current_pmih010x_iin_input",
                "512345",
            ),
            (
                "bus/iio/devices/iio:device0/in_current_pmih010x_ichg_fb_input",
                "-201000",
            ),
        ];
        let sys = Sys::new("adc", &[&VBAT[..], &adc].concat());
        let expected = Battery {
            millivolts: Some(3987),
            input_milliamps: Some(512),
            charge_milliamps: Some(-201),
            ..Battery::default()
        };
        assert_eq!(battery_in(&sys.0), Some(expected));
    }

    #[test]
    fn a_gauge_knows_the_level() {
        let gauge = [
            ("class/power_supply/a-pen/type", "Battery"),
            ("class/power_supply/a-pen/scope", "Device"),
            ("class/power_supply/a-pen/capacity", "3"),
            ("class/power_supply/battery/type", "Battery"),
            ("class/power_supply/battery/capacity", "81"),
            ("class/power_supply/battery/status", "Charging"),
            ("class/power_supply/battery/voltage_now", "4020000"),
            ("class/power_supply/usb/type", "USB"),
        ];
        let sys = Sys::new("gauge", &[&VBAT[..], &gauge].concat());
        let expected = Battery {
            percent: Some(81),
            state: Some(State::Charging),
            millivolts: Some(4020),
            ..Battery::default()
        };
        assert_eq!(battery_in(&sys.0), Some(expected));
    }

    #[test]
    fn current_now_overrides_dummy_charging_status() {
        let gauge = [
            ("class/power_supply/battery/type", "Battery"),
            ("class/power_supply/battery/capacity", "74"),
            ("class/power_supply/battery/status", "Charging"),
            ("class/power_supply/battery/voltage_now", "3990000"),
            ("class/power_supply/battery/current_now", "-450000"),
            ("class/power_supply/battery/temp", "315"),
        ];
        let sys = Sys::new("bq27541", &gauge);
        let expected = Battery {
            percent: Some(74),
            state: Some(State::Discharging),
            millivolts: Some(3990),
            charge_milliamps: Some(-450),
            celsius: Some(31.5),
            ..Battery::default()
        };
        assert_eq!(battery_in(&sys.0), Some(expected));
    }

    #[test]
    fn usb_online_determines_charging_state() {
        let on = [
            ("class/power_supply/battery/type", "Battery"),
            ("class/power_supply/battery/capacity", "19"),
            ("class/power_supply/battery/status", "Discharging"),
            ("class/power_supply/battery/current_now", "-334000"),
            ("class/power_supply/usb/type", "USB"),
            ("class/power_supply/usb/online", "1"),
        ];
        let sys_on = Sys::new("usb_on", &on);
        assert_eq!(battery_in(&sys_on.0).unwrap().state, Some(State::Charging));

        let off = [
            ("class/power_supply/battery/type", "Battery"),
            ("class/power_supply/battery/capacity", "50"),
            ("class/power_supply/battery/status", "Charging"),
            ("class/power_supply/usb/type", "USB"),
            ("class/power_supply/usb/online", "0"),
        ];
        let sys_off = Sys::new("usb_off", &off);
        assert_eq!(
            battery_in(&sys_off.0).unwrap().state,
            Some(State::Discharging)
        );
    }

    #[test]
    fn ignores_nonsense() {
        let gauge = [
            ("class/power_supply/battery/type", "Battery"),
            ("class/power_supply/battery/capacity", "101"),
            ("class/power_supply/battery/status", "Unknown"),
            ("class/power_supply/battery/voltage_now", "-5"),
        ];
        let sys = Sys::new("nonsense", &gauge);
        assert_eq!(battery_in(&sys.0), None);
    }
}
