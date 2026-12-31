// SPDX-License-Identifier: GPL-3.0-or-later
//! What the interface tells PID 1, by two files.

use std::fs;
use std::path::Path;
use std::time::Duration;

/// Written once a second while the interface works.
const ALIVE: &str = "/run/petrel/alive";
/// Exists since a finger touched the screen: somebody sees what is on it.
const USED: &str = "/run/petrel/used";

pub fn prepare() {
    if let Err(error) = fs::create_dir_all("/run/petrel") {
        crate::log::log!("interface: {error}");
    }
}

pub fn is_alive() -> bool {
    let written = fs::metadata(ALIVE).and_then(|file| file.modified());
    // The clock may have been set back since: that counts as just now.
    written.is_ok_and(|at| at.elapsed().unwrap_or_default() < Duration::from_secs(4))
}

pub fn is_used() -> bool {
    Path::new(USED).exists()
}
