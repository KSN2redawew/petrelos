// SPDX-License-Identifier: GPL-3.0-or-later
//! Prints the power and volume keys as they are pressed and let go.
//!
//!   keys [seconds]

use std::thread::sleep;
use std::time::{Duration, Instant};

use petrel_input::{Key, Keys};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seconds: u64 = std::env::args()
        .nth(1)
        .map_or(Ok(10), |text| text.parse())?;
    let mut keys = Keys::open()?;
    for key in [Key::Power, Key::VolumeUp, Key::VolumeDown] {
        let found = if keys.has(key) { "found" } else { "NOT found" };
        println!("{key:?}: {found}");
    }
    let start = Instant::now();
    let mut pressed = [None; 3];
    while start.elapsed() < Duration::from_secs(seconds) {
        for event in keys.events()? {
            let since = &mut pressed[event.key as usize];
            if event.pressed {
                *since = Some(event.time);
                println!("{:?} pressed", event.key);
            } else {
                let held = since.take().map(|since| event.time - since);
                println!(
                    "{:?} let go after {:?}",
                    event.key,
                    held.unwrap_or_default()
                );
            }
        }
        sleep(Duration::from_millis(10));
    }
    Ok(())
}
