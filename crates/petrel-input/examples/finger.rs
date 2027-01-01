// SPDX-License-Identifier: GPL-3.0-or-later
//! A virtual touch panel (uinput) with one finger drawing circles, for tests without a phone.
//!
//!   finger [seconds] [power|up|down|both|desk]
//!
//! With `desk` it is a mouse and a keyboard that seem to come over Bluetooth: the mouse
//! unlocks the screen after 3 seconds, and the keyboard types.
//!
//! With `both` it is the power key together with volume down.
//!
//! With `power`, `up` or `down` it is the power key or a volume key instead, pressed after 3 and
//! after 5 seconds. A desktop reacts to these keys too: use them in a virtual machine.

use std::f32::consts::TAU;
use std::thread::sleep;
use std::time::{Duration, Instant};

use evdev::uinput::VirtualDevice;
use evdev::{
    AbsInfo, AbsoluteAxisCode, AbsoluteAxisEvent, AttributeSet, BusType, InputId, KeyCode,
    KeyEvent, RelativeAxisCode, RelativeAxisEvent, UinputAbsSetup,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seconds: u64 = std::env::args()
        .nth(1)
        .map_or(Ok(10), |text| text.parse())?;
    let code = match std::env::args().nth(2).as_deref() {
        None => None,
        Some("desk") => return desk(seconds),
        Some("power") => Some(KeyCode::KEY_POWER),
        Some("up") => Some(KeyCode::KEY_VOLUMEUP),
        Some("down") => Some(KeyCode::KEY_VOLUMEDOWN),
        Some("both") => return both(seconds),
        Some(other) => return Err(format!("unknown key {other}").into()),
    };
    if let Some(code) = code {
        let mut keys = AttributeSet::new();
        keys.insert(code);
        let mut key = VirtualDevice::builder()?
            .name("petrel test key")
            .input_id(InputId::new(BusType::BUS_HOST, 1, 1, 1))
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
        .input_id(InputId::new(BusType::BUS_HOST, 1, 1, 1))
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

/// Power together with volume down.
fn both(seconds: u64) -> Result<(), Box<dyn std::error::Error>> {
    let codes = [KeyCode::KEY_POWER, KeyCode::KEY_VOLUMEDOWN];
    let mut key = VirtualDevice::builder()?
        .name("petrel test key")
        .input_id(InputId::new(BusType::BUS_HOST, 1, 1, 1))
        .with_keys(&AttributeSet::from_iter(codes))?
        .build()?;
    sleep(Duration::from_secs(4));
    for down in [1, 0] {
        for code in codes {
            key.emit(&[*KeyEvent::new(code, down)])?;
            sleep(Duration::from_millis(60));
        }
    }
    sleep(Duration::from_secs(seconds.saturating_sub(5)));
    Ok(())
}

fn desk(seconds: u64) -> Result<(), Box<dyn std::error::Error>> {
    let id = InputId::new(BusType::BUS_BLUETOOTH, 1, 1, 1);
    let codes = [
        KeyCode::KEY_A,
        KeyCode::KEY_H,
        KeyCode::KEY_I,
        KeyCode::KEY_ENTER,
        KeyCode::KEY_POWER,
    ];
    let mut keyboard = VirtualDevice::builder()?
        .name("petrel test keyboard")
        .input_id(id.clone())
        .with_keys(&AttributeSet::from_iter(codes))?
        .build()?;
    let axes = [RelativeAxisCode::REL_X, RelativeAxisCode::REL_Y];
    let mut mouse = VirtualDevice::builder()?
        .name("petrel test mouse")
        .input_id(id)
        .with_keys(&AttributeSet::from_iter([KeyCode::BTN_LEFT]))?
        .with_relative_axes(&AttributeSet::from_iter(axes))?
        .build()?;
    let pause = |milliseconds| sleep(Duration::from_millis(milliseconds));
    // The interface looks for new devices once a second.
    pause(3000);
    let mut go = |x: i32, y: i32, drag: bool| -> std::io::Result<()> {
        let button = |down| *KeyEvent::new(KeyCode::BTN_LEFT, down);
        if drag {
            mouse.emit(&[button(1)])?;
        }
        for _ in 0..20 {
            mouse.emit(&[
                *RelativeAxisEvent::new(RelativeAxisCode::REL_X, x / 20),
                *RelativeAxisEvent::new(RelativeAxisCode::REL_Y, y / 20),
            ])?;
            pause(8);
        }
        if !drag {
            mouse.emit(&[button(1)])?;
            pause(40);
        }
        mouse.emit(&[button(0)])?;
        pause(1200);
        Ok(())
    };
    go(0, -900, true)?; // From the middle upwards: unlocks.
    go(-9000, 9000, false)?; // Into the corner, where nothing is.
    println!("the mouse unlocked it");
    for key in [KeyCode::KEY_H, KeyCode::KEY_I] {
        keyboard.emit(&[*KeyEvent::new(key, 1)])?;
        keyboard.emit(&[*KeyEvent::new(key, 0)])?;
    }
    sleep(Duration::from_secs(seconds.saturating_sub(7)));
    Ok(())
}
