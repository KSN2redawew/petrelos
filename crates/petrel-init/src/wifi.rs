// SPDX-License-Identifier: GPL-3.0-or-later
//! Starts the Wi-Fi chip, once its drivers are loaded. They wait to be told that the firmware is there.

use std::fs::{self, File};
use std::io::{self, Write};
use std::path::Path;

use crate::log::log;

const DRIVER: &str = "/sys/kernel/cnss";

pub fn start() -> io::Result<()> {
    start_in(Path::new(DRIVER))
}

fn start_in(driver: &Path) -> io::Result<()> {
    // Without this, the driver stops the whole system when the chip does not answer in time.
    let recovery = driver.join("recovery");
    write(&recovery, "1")?;
    if !fs::read_to_string(&recovery)?.contains("WLAN recovery Enabled") {
        return Err(io::Error::other("the driver would not recover by itself"));
    }
    write(&driver.join("fs_ready"), "1")?;
    log!("wifi: the chip starts");
    Ok(())
}

/// Never creates the file: then this is not the driver.
fn write(file: &Path, text: &str) -> io::Result<()> {
    let result = File::options().write(true).open(file);
    let result = result.and_then(|mut file| file.write_all(text.as_bytes()));
    result.map_err(|error| io::Error::other(format!("{}: {error}", file.display())))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is written stays as it is here, so recovery never reads back as switched on.
    #[test]
    fn the_chip_stays_off_without_recovery() {
        let driver = std::env::temp_dir().join(format!("petrel-wifi-{}", std::process::id()));
        fs::create_dir_all(&driver).unwrap();
        assert!(start_in(&driver).is_err());
        assert_eq!(fs::read_dir(&driver).unwrap().count(), 0);
        for file in ["recovery", "fs_ready"] {
            fs::write(driver.join(file), "").unwrap();
        }
        assert!(start_in(&driver).is_err());
        assert_eq!(fs::read_to_string(driver.join("fs_ready")).unwrap(), "");
        fs::remove_dir_all(&driver).unwrap();
    }
}
