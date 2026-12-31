// SPDX-License-Identifier: GPL-3.0-or-later
//! Prints what is known about the battery, once a second.
//!
//!   battery [times]

use std::thread::sleep;
use std::time::{Duration, Instant};

fn main() -> Result<(), std::num::ParseIntError> {
    let times: u32 = std::env::args().nth(1).map_or(Ok(1), |text| text.parse())?;
    for time in 0..times {
        if time > 0 {
            sleep(Duration::from_secs(1));
        }
        let start = Instant::now();
        let battery = petrel_power::battery();
        println!("{battery:?} in {:?}", start.elapsed());
    }
    Ok(())
}
