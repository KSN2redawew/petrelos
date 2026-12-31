// SPDX-License-Identifier: GPL-3.0-or-later
//! Switches the torch on for some seconds, at most 10.
//!
//!   torch [seconds]

use std::thread::sleep;
use std::time::Duration;

use petrel_torch::Torch;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let seconds: u64 = std::env::args().nth(1).map_or(Ok(2), |text| text.parse())?;
    let mut torch = Torch::open()?;
    torch.set(true)?;
    println!("on");
    sleep(Duration::from_secs(seconds.min(10)));
    torch.set(false)?;
    println!("off");
    Ok(())
}
