// SPDX-License-Identifier: GPL-3.0-or-later
//! A virtual motor (uinput) that notes what the kernel asks of it.
//!
//!   cargo test -p petrel-haptics -- --ignored
//!
//! uinput cannot carry waveforms: `tap`, `click` and `heavy` fail on it, inside the kernel.

use std::io;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{sleep, spawn};
use std::time::{Duration, Instant};

use evdev::uinput::VirtualDevice;
use evdev::{AttributeSet, EventSummary, FFEffectCode, FFEffectKind, UInputCode};
use petrel_haptics::Haptics;

#[derive(Debug, PartialEq)]
enum Did {
    Upload { level: i16, millis: u16 },
    Play(i32),
    Erase,
}

fn follow(mut motor: VirtualDevice, did: &Sender<Did>) -> io::Result<()> {
    loop {
        let events: Vec<_> = motor.fetch_events()?.collect();
        for event in events {
            let done = match event.destructure() {
                EventSummary::UInput(event, UInputCode::UI_FF_UPLOAD, _) => {
                    let mut upload = motor.process_ff_upload(event)?;
                    let effect = upload.effect();
                    let FFEffectKind::Constant { level, .. } = effect.kind else {
                        panic!("{effect:?}");
                    };
                    upload.set_retval(0);
                    let millis = effect.replay.length;
                    Did::Upload { level, millis }
                }
                EventSummary::UInput(event, UInputCode::UI_FF_ERASE, _) => {
                    motor.process_ff_erase(event)?.set_retval(0);
                    Did::Erase
                }
                EventSummary::ForceFeedback(_, _, value) => Did::Play(value),
                _ => continue,
            };
            if did.send(done).is_err() {
                return Ok(());
            }
        }
    }
}

/// udev needs a moment to let this user open the new device.
fn open() -> Haptics {
    let start = Instant::now();
    loop {
        match Haptics::open() {
            Ok(haptics) => return haptics,
            Err(error) if start.elapsed() > Duration::from_secs(5) => panic!("{error}"),
            Err(_) => sleep(Duration::from_millis(20)),
        }
    }
}

fn next(seen: &Receiver<Did>) -> Did {
    seen.recv_timeout(Duration::from_secs(5)).unwrap()
}

#[test]
#[ignore = "needs /dev/uinput"]
fn a_buzz_ends_by_itself_and_with_its_owner() {
    let effects = [
        FFEffectCode::FF_CONSTANT,
        FFEffectCode::FF_PERIODIC,
        FFEffectCode::FF_CUSTOM,
    ];
    let motor = VirtualDevice::builder()
        .unwrap()
        .name("petrel test motor")
        .with_ff(&AttributeSet::from_iter(effects))
        .unwrap()
        .with_ff_effects_max(4)
        .build()
        .unwrap();
    let (did, seen) = channel();
    spawn(move || follow(motor, &did));

    let haptics = open();
    let start = Instant::now();
    haptics.buzz(Duration::from_millis(100));
    assert!(start.elapsed() < Duration::from_millis(50), "it waited");
    let upload = |millis| Did::Upload {
        level: 0x3fff,
        millis,
    };
    assert_eq!(next(&seen), upload(300));
    assert_eq!(next(&seen), Did::Play(1));
    // The kernel plays 0 before it erases.
    assert_eq!(next(&seen), Did::Play(0));
    assert!(start.elapsed() >= Duration::from_millis(100));
    assert_eq!(next(&seen), Did::Erase);
    assert!(haptics.take_error().is_none());

    haptics.tap();
    while haptics.take_error().is_none() {
        assert!(start.elapsed() < Duration::from_secs(5), "no error");
        sleep(Duration::from_millis(1));
    }

    haptics.buzz(Duration::from_secs(60));
    assert_eq!(next(&seen), upload(1200));
    assert_eq!(next(&seen), Did::Play(1));
    let start = Instant::now();
    drop(haptics);
    assert_eq!(next(&seen), Did::Play(0));
    assert_eq!(next(&seen), Did::Erase);
    assert!(start.elapsed() < Duration::from_millis(500));
}
