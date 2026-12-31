// SPDX-License-Identifier: GPL-3.0-or-later
//! The power key.

use std::io;
use std::os::fd::{AsFd, BorrowedFd};

use evdev::{Device, EventSummary, KeyCode};

pub struct PowerKey {
    device: Device,
}

impl PowerKey {
    pub fn open() -> io::Result<Self> {
        for (_, device) in evdev::enumerate() {
            let has = |keys: &evdev::AttributeSetRef<KeyCode>| keys.contains(KeyCode::KEY_POWER);
            if device.supported_keys().is_some_and(has) {
                device.set_nonblocking(true)?;
                return Ok(Self { device });
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "there is no power key",
        ))
    }

    /// How often it was pressed since the last call. Does not wait.
    pub fn presses(&mut self) -> io::Result<usize> {
        let mut presses = 0;
        loop {
            match self.device.fetch_events() {
                Ok(events) => {
                    presses += events
                        .filter(|event| {
                            matches!(
                                event.destructure(),
                                EventSummary::Key(_, KeyCode::KEY_POWER, 1)
                            )
                        })
                        .count();
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(presses),
                Err(error) => return Err(error),
            }
        }
    }
}

/// Readable when `presses` has something to take in.
impl AsFd for PowerKey {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.device.as_fd()
    }
}
