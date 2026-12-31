// SPDX-License-Identifier: GPL-3.0-or-later
//! A virtual touch panel (uinput) with one finger drawing circles, for tests without a phone.
//!
//!   finger [seconds] [power]
//!
//! With `power` it is a power key instead, pressed after 3 and after 5 seconds.

use std::f32::consts::TAU;
use std::thread::sleep;
use std::time::{Duration, Instant};

use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AbsoluteAxisEvent, AttributeSet, KeyCode, KeyEvent, UinputAbsSetup,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seconds: u64 = std::env::args()
        .nth(1)
        .map_or(Ok(10), |text| text.parse())?;
    if std::env::args().nth(2).is_some_and(|word| word == "power") {
        let mut keys = AttributeSet::new();
        keys.insert(KeyCode::KEY_POWER);
        let mut key = VirtualDevice::builder()?
            .name("petrel test key")
            .with_keys(&keys)?
            .build()?;
        for wait in [3, 2] {
            sleep(Duration::from_secs(wait));
            for value in [1, 0] {
                key.emit(&[*KeyEvent::new(KeyCode::KEY_POWER, value)])?;
            }
            println!("power key pressed");
        }
        sleep(Duration::from_secs(seconds.saturating_sub(5)));
        return Ok(());
    }
    // The ranges of the OnePlus 13's panel.
    let axis = |code, last| UinputAbsSetup::new(code, AbsInfo::new(0, 0, last, 0, 0, 0));
    let mut panel = VirtualDevice::builder()?
        .name("petrel test panel")
        .with_absolute_axis(&axis(AbsoluteAxisCode::ABS_MT_SLOT, 9))?
        .with_absolute_axis(&axis(AbsoluteAxisCode::ABS_MT_TRACKING_ID, 65535))?
        .with_absolute_axis(&axis(AbsoluteAxisCode::ABS_MT_POSITION_X, 23040))?
        .with_absolute_axis(&axis(AbsoluteAxisCode::ABS_MT_POSITION_Y, 50688))?
        .build()?;
    let event = |code, value| *AbsoluteAxisEvent::new(code, value);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(seconds) {
        let angle = start.elapsed().as_secs_f32() * TAU / 2.0;
        panel.emit(&[
            event(AbsoluteAxisCode::ABS_MT_TRACKING_ID, 1),
            event(
                AbsoluteAxisCode::ABS_MT_POSITION_X,
                (11520.0 + 9000.0 * angle.cos()) as i32,
            ),
            event(
                AbsoluteAxisCode::ABS_MT_POSITION_Y,
                (25344.0 + 9000.0 * angle.sin()) as i32,
            ),
        ])?;
        sleep(Duration::from_millis(8));
    }
    Ok(())
}
