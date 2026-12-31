// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel's own file systems. Nothing here is backed by the phone's storage.

use std::fs;
use std::io;

use rustix::mount::{MountFlags, mount};

pub fn mount_early() -> io::Result<()> {
    let safe = MountFlags::NOSUID | MountFlags::NODEV | MountFlags::NOEXEC;
    let mut result = Ok(());
    for (kind, target, flags, data) in [
        ("proc", "/proc", safe, c""),
        ("sysfs", "/sys", safe, c""),
        // The kernel has no devtmpfs: devices.rs fills this in.
        (
            "tmpfs",
            "/dev",
            MountFlags::NOSUID | MountFlags::NOEXEC,
            c"mode=0755,size=1m",
        ),
        (
            "tmpfs",
            "/run",
            MountFlags::NOSUID | MountFlags::NODEV,
            c"mode=0755",
        ),
        ("pstore", "/sys/fs/pstore", safe, c""),
        ("configfs", "/sys/kernel/config", safe, c""),
    ] {
        // Already there for sysfs' own mount points; a real problem shows up in the mount.
        let _ = fs::create_dir_all(target);
        if let Err(error) = mount(kind, target, kind, flags, data) {
            let error = io::Error::from(error);
            result = Err(io::Error::new(error.kind(), format!("{target}: {error}")));
        }
        if target == "/dev" {
            crate::devices::update_characters();
        }
    }
    result
}
