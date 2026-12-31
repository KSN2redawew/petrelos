// SPDX-License-Identifier: GPL-3.0-or-later
//! Messages go to the kernel log, so they reach pstore and `dmesg` with the drivers' own.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::sync::OnceLock;

static KMSG: OnceLock<File> = OnceLock::new();

pub fn open() {
    match OpenOptions::new().write(true).open("/dev/kmsg") {
        Ok(file) => drop(KMSG.set(file)),
        Err(error) => eprintln!("petrel-init: /dev/kmsg: {error}"),
    }
}

/// Lets informational messages through to the consoles, pstore's among them.
pub fn keep_everything() {
    if let Err(error) = std::fs::write("/proc/sys/kernel/printk", "7 4 1 7") {
        log!("console log level: {error}");
    }
}

pub fn write(message: &str) {
    // Priority 4 (warning): kept by every console log level the bootloader sets.
    let line = format!("<4>petrel-init: {}\n", message.replace('\n', " | "));
    match KMSG.get() {
        // The kernel takes one record per write. There is nowhere to report a failure to.
        Some(mut file) => drop(file.write_all(line.as_bytes())),
        None => eprint!("{line}"),
    }
}

macro_rules! log {
    ($($arg:tt)*) => { $crate::log::write(&format!($($arg)*)) };
}
pub(crate) use log;
