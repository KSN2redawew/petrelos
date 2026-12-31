// SPDX-License-Identifier: GPL-3.0-or-later
//! A virtual touch panel (uinput) with one finger drawing circles, for tests without a phone.
//!
//!   finger [seconds] [power|up|down]
//!
//! With `power`, `up` or `down` it is the power key or a volume key instead, pressed after 3 and
//! after 5 seconds. A desktop reacts to these keys too: use them in a virtual machine.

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
    let code = match std::env::args().nth(2).as_deref() {
        None => None,
        Some("power") => Some(KeyCode::KEY_POWER),
        Some("up") => Some(KeyCode::KEY_VOLUMEUP),
        Some("down") => Some(KeyCode::KEY_VOLUMEDOWN),
        Some(other) => return Err(format!("unknown key {other}").into()),
    };
    if let Some(code) = code {
        let mut keys = AttributeSet::new();
        keys.insert(code);
        let mut key = VirtualDevice::builder()?
            .name("petrel test key")
            .with_keys(&keys)?
            .build()?;
        for wait in [3, 2] {
            sleep(Duration::from_secs(wait));
            key.emit(&[*KeyEvent::new(code, 1)])?;
            sleep(Duration::from_millis(100));
            key.emit(&[*KeyEvent::new(code, 0)])?;
            println!("{code:?} pressed");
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
