// SPDX-License-Identifier: GPL-3.0-or-later
//! Classic devices. The kernel's `hidp` does the work once both connections are there.

use std::io;
use std::os::fd::OwnedFd;
use std::time::Duration;

use rustix::event::{PollFd, PollFlags};

use super::channel::{Channel, is_stop, wait};
use super::{Job, Start, sdp};
use crate::sys::{self, Input, Place};

pub const CONTROL: Place = Place::Port(17);
pub const REPORTS: Place = Place::Port(19);

pub fn run(job: Job, stop: &OwnedFd, up: impl Fn(Option<Input>)) -> io::Result<()> {
    let input = match job.known {
        Some(input) => input,
        None => sdp::describe(job.own, job.device, stop)?,
    };
    let (control, reports) = match job.start {
        Start::Called(control, reports) => (control, reports),
        Start::Call => {
            let open = |place| {
                let patience = Duration::from_secs(20);
                // Encrypted: what is typed is nobody else's business, and nobody else types.
                let channel = Channel::open(job.own, job.device, place, true, stop, patience);
                channel.map(|channel| channel.socket)
            };
            (open(CONTROL)?, open(REPORTS)?)
        }
    };
    sys::add_input(&control, &reports, &input, &job.name)?;
    up(Some(input));
    // The kernel reads them. Here they only tell when the device is gone.
    let nothing = PollFlags::empty();
    let fds = [
        PollFd::new(&control, nothing),
        PollFd::new(&reports, nothing),
    ];
    match wait(&fds, stop, None) {
        Ok(_) => {}
        Err(error) if is_stop(&error) => {}
        Err(error) => return Err(error),
    }
    // It may have ended by itself.
    let _ = sys::remove_input(job.device.bytes);
    Ok(())
}
