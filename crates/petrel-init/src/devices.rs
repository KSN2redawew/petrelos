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
use std::sync::{Mutex, PoisonError};

use rustix::fs::{CWD, FileType, Mode, makedev, mknodat};
use rustix::io::Errno;
use rustix::net::netlink::{KOBJECT_UEVENT, SocketAddrNetlink};
use rustix::net::{AddressFamily, RecvFlags, SocketFlags, SocketType, bind, recv, socket_with};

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
        add_character(&device);
    }
}

fn add_character(device: &Device) {
    let path = Path::new("/dev").join(&device.name);
    if let Err(error) = device.make_node(&path, FileType::CharacterDevice, device.mode) {
        log!("{}: {error}", path.display());
    }
}

/// Gives the fuse controller a driver that does nothing.
///
/// The display's device waits for the fuse driver, which PetrelOS leaves out on purpose. The kernel
/// has a driver for such cases: chosen by hand, its probe function returns at once and touches
/// nothing. The display then finds no fuse to read, and does without.
pub fn stand_in_for_fuses() {
    const DRIVER: &str = "simple-pm-bus";
    let Ok(devices) = fs::read_dir("/sys/bus/platform/devices") else {
        return;
    };
    for device in devices.flatten() {
        let name = device.file_name();
        if !name.to_string_lossy().ends_with(".qfprom") || device.path().join("driver").exists() {
            continue;
        }
        let bound = fs::write(device.path().join("driver_override"), DRIVER).and_then(|()| {
            let bind = format!("/sys/bus/platform/drivers/{DRIVER}/bind");
            fs::write(bind, name.to_string_lossy().as_bytes())
        });
        match bound {
            Ok(()) => log!("{}: left alone", name.display()),
            Err(error) => log!("{}: {error}", name.display()),
        }
    }
}

/// Handles devices that appear later, for as long as the system runs.
pub fn follow() -> io::Result<()> {
    let socket = socket_with(
        AddressFamily::NETLINK,
        SocketType::DGRAM,
        SocketFlags::CLOEXEC,
        Some(KOBJECT_UEVENT),
    )?;
    bind(&socket, &SocketAddrNetlink::new(0, 1))?;
    update(); // what appeared before the socket was there
    let mut message = vec![0; 16 << 10];
    loop {
        match recv(&socket, &mut message[..], RecvFlags::empty()) {
            Ok((size, _)) => added(&String::from_utf8_lossy(&message[..size])),
            Err(Errno::INTR) => {}
            // Some messages were lost.
            Err(Errno::NOBUFS) => update(),
            Err(error) => return Err(error.into()),
        }
    }
}

/// One kernel message: "add@/devices/...", then KEY=VALUE fields, each ending in a zero byte.
fn added(message: &str) {
    let fields = message.replace('\0', "\n");
    let has = |field: &str| fields.lines().any(|line| line == field);
    let Some(sysfs) = message
        .split('\0')
        .next()
        .and_then(|m| m.strip_prefix("add@"))
    else {
        return;
    };
    let Some(device) = Device::parse(&fields) else {
        return;
    };
    if !has("SUBSYSTEM=block") {
        add_character(&device);
    } else if !sysfs.contains("/devices/virtual/") {
        lock_and_log(&device);
    }
}

fn lock_storage() {
    let mut physical = 0;
    for (device, sysfs) in list("block") {
        if sysfs.contains("/devices/virtual/") {
            continue; // loop, ram and the like
        }
        physical += 1;
        lock_and_log(&device);
    }
    if physical == 0 {
        log!("storage: no physical block devices");
    }
}

fn lock_and_log(device: &Device) {
    match lock(device) {
        Ok(()) => log!("storage: {} is read-only", device.name),
        Err(error) => log!("storage: {} IS NOT LOCKED: {error}", device.name),
    }
}

fn lock(device: &Device) -> io::Result<()> {
    // One at a time: they share the temporary node.
    static NODE: Mutex<()> = Mutex::new(());
    let _node = NODE.lock().unwrap_or_else(PoisonError::into_inner);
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
