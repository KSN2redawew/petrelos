// SPDX-License-Identifier: GPL-3.0-or-later
//! Moves the phone's motor once.
//!
//!   vibrate tap|click|heavy|MILLISECONDS

use std::thread::sleep;
use std::time::Duration;

use petrel_haptics::{Haptics, LONGEST};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let what = std::env::args().nth(1).unwrap_or_else(|| "tap".into());
    let haptics = Haptics::open()?;
    match what.as_str() {
        "tap" => haptics.tap(),
        "click" => haptics.click(),
        "heavy" => haptics.heavy(),
        time => haptics.buzz(Duration::from_millis(time.parse()?)),
    }
    // Dropping `haptics` would end the vibration.
    sleep(LONGEST + Duration::from_millis(300));
    match haptics.take_error() {
        Some(error) => Err(error.into()),
        None => {
            println!("{what}: done");
            Ok(())
        }
    }
}
