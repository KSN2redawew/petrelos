// SPDX-License-Identifier: GPL-3.0-or-later
//! Device nodes, and the lock on physical storage.
//!
//! Physical block devices get no node in /dev. Each is set read-only the moment it is seen. That
//! stops writes from programs, but not from kernel drivers (Linux only warns about those), which is
//! why images leave the storage drivers out in the first place. See docs/safety.md.

use std::fs::{self, File};
use std::io;
use std::os::fd::AsRawFd;
use std::path::Path;

use rustix::fs::{CWD, FileType, Mode, makedev, mknodat};

use crate::log::log;

#[derive(Debug, PartialEq, Eq)]
struct Device {
    major: u32,
    minor: u32,
    name: String,
    mode: u32,
}

impl Device {
    /// From a `uevent` file in sysfs.
    fn parse(uevent: &str) -> Option<Self> {
        let field = |key: &str| {
            let mut lines = uevent.lines();
            lines.find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
        };
        let name = field("DEVNAME")?;
        // The name becomes a path below /dev.
        if name.starts_with('/') || name.split('/').any(|part| matches!(part, "" | "." | "..")) {
            return None;
        }
        Some(Self {
            major: field("MAJOR")?.parse().ok()?,
            minor: field("MINOR")?.parse().ok()?,
            name: name.to_owned(),
            mode: field("DEVMODE")
                .and_then(|mode| u32::from_str_radix(mode, 8).ok())
                .unwrap_or(0o600),
        })
    }

    fn make_node(&self, path: &Path, kind: FileType, mode: u32) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let device = makedev(self.major, self.minor);
        match mknodat(CWD, path, kind, Mode::from_raw_mode(mode), device) {
            Err(rustix::io::Errno::EXIST) => Ok(()),
            result => Ok(result?),
        }
    }
}

/// Every device of one class ("char" or "block"), with its path in sysfs.
fn list(class: &str) -> Vec<(Device, String)> {
    let Ok(entries) = fs::read_dir(format!("/sys/dev/{class}")) else {
        return Vec::new();
    };
    let devices = entries.flatten().filter_map(|entry| {
        let uevent = fs::read_to_string(entry.path().join("uevent")).ok()?;
        let target = fs::read_link(entry.path()).ok()?;
        Some((
            Device::parse(&uevent)?,
            target.to_string_lossy().into_owned(),
        ))
    });
    devices.collect()
}

pub fn update() {
    update_characters();
    lock_storage();
}

pub fn update_characters() {
    for (device, _) in list("char") {
        let path = Path::new("/dev").join(&device.name);
        if let Err(error) = device.make_node(&path, FileType::CharacterDevice, device.mode) {
            log!("{}: {error}", path.display());
        }
    }
}

fn lock_storage() {
    let mut physical = 0;
    for (device, sysfs) in list("block") {
        if sysfs.contains("/devices/virtual/") {
            continue; // loop, ram and the like
        }
        physical += 1;
        match lock(&device) {
            Ok(()) => log!("storage: {} is read-only", device.name),
            Err(error) => log!("storage: {} IS NOT LOCKED: {error}", device.name),
        }
    }
    if physical == 0 {
        log!("storage: no physical block devices");
    }
}

fn lock(device: &Device) -> io::Result<()> {
    let path = Path::new("/dev/.lock");
    device.make_node(path, FileType::BlockDevice, 0o400)?;
    let result = File::open(path).and_then(|file| set_read_only(&file));
    fs::remove_file(path)?;
    result
}

fn set_read_only(file: &File) -> io::Result<()> {
    const BLKROSET: u64 = 0x125d;
    const BLKROGET: u64 = 0x125e;
    let on: libc::c_int = 1;
    // SAFETY: BLKROSET reads one int from the pointer, which is valid for the call.
    if unsafe { libc::ioctl(file.as_raw_fd(), BLKROSET as _, &raw const on) } != 0 {
        return Err(io::Error::last_os_error());
    }
    let mut state: libc::c_int = 0;
    // SAFETY: BLKROGET writes one int to the pointer, which is valid for the call.
    if unsafe { libc::ioctl(file.as_raw_fd(), BLKROGET as _, &raw mut state) } != 0 {
        return Err(io::Error::last_os_error());
    }
    if state == 0 {
        return Err(io::Error::other(
            "the kernel did not keep the read-only flag",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uevents() {
        let device = Device::parse("MAJOR=13\nMINOR=70\nDEVNAME=input/event6\nDEVMODE=0660\n");
        let expected = Device {
            major: 13,
            minor: 70,
            name: "input/event6".into(),
            mode: 0o660,
        };
        assert_eq!(device, Some(expected));
        assert_eq!(
            Device::parse("MAJOR=1\nMINOR=3\nDEVNAME=x").unwrap().mode,
            0o600
        );
        assert_eq!(Device::parse("MAJOR=1\nMINOR=3\n"), None);
    }

    #[test]
    fn device_names_stay_below_dev() {
        for name in ["/etc/x", "../x", "a/../../x", "", "a//b"] {
            let uevent = format!("MAJOR=1\nMINOR=3\nDEVNAME={name}\n");
            assert_eq!(Device::parse(&uevent), None, "{name:?}");
        }
    }
}
