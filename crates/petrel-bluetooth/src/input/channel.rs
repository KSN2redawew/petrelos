// SPDX-License-Identifier: GPL-3.0-or-later
//! A connection to one place in a device. Waiting for it can always be stopped.

use std::io;
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;

use crate::address::Address;
use crate::sys::{self, Place};

pub struct Channel<'a> {
    pub socket: OwnedFd,
    stop: &'a OwnedFd,
}

/// The work was stopped, which is no failure of the device.
fn stopped() -> io::Error {
    io::ErrorKind::ConnectionAborted.into()
}

/// The kernel has an error of the same kind, but with a number.
pub fn is_stop(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::ConnectionAborted && error.raw_os_error().is_none()
}

/// Waits for one of these, or until the time is over (false). Fails if it is stopped.
pub fn wait(fds: &[PollFd], stop: &OwnedFd, until: Option<Instant>) -> io::Result<bool> {
    let mut all = fds.to_vec();
    all.push(PollFd::new(stop, PollFlags::IN));
    loop {
        let left = until.map(|until| {
            let left = until.saturating_duration_since(Instant::now());
            Timespec {
                tv_sec: left.as_secs().try_into().unwrap_or(i64::MAX),
                tv_nsec: left.subsec_nanos().into(),
            }
        });
        match poll(&mut all, left.as_ref()) {
            Ok(0) => return Ok(false),
            Ok(_) if all.last().is_some_and(|stop| !stop.revents().is_empty()) => {
                return Err(stopped());
            }
            Ok(_) => return Ok(true),
            Err(Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
    }
}

impl<'a> Channel<'a> {
    pub fn open(
        own: Address,
        to: Address,
        place: Place,
        encrypted: bool,
        stop: &'a OwnedFd,
        patience: Duration,
    ) -> io::Result<Self> {
        let socket = sys::connect(own, to, place, encrypted)?;
        let fds = [PollFd::new(&socket, PollFlags::OUT)];
        if !wait(&fds, stop, Some(Instant::now() + patience))? {
            return Err(io::ErrorKind::TimedOut.into());
        }
        sys::failure(&socket)?;
        Ok(Self { socket, stop })
    }

    pub fn send(&self, packet: &[u8]) -> io::Result<()> {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            match rustix::io::write(&self.socket, packet) {
                Ok(_) => return Ok(()), // packets go whole or not at all
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) => {
                    let fds = [PollFd::new(&self.socket, PollFlags::OUT)];
                    if !wait(&fds, self.stop, Some(until))? {
                        return Err(io::ErrorKind::TimedOut.into());
                    }
                }
                Err(error) => return Err(error.into()),
            }
        }
    }

    /// The next packet, or None if there is none now.
    pub fn receive_now(&self) -> io::Result<Option<Vec<u8>>> {
        let mut buffer = [0; 2048];
        loop {
            return match rustix::io::read(&self.socket, &mut buffer) {
                Ok(0) => Err(io::ErrorKind::UnexpectedEof.into()),
                Ok(got) => Ok(Some(buffer[..got].to_vec())),
                Err(Errno::AGAIN) => Ok(None),
                Err(Errno::INTR) => continue,
                Err(error) => Err(error.into()),
            };
        }
    }

    pub fn receive(&self, until: Instant) -> io::Result<Vec<u8>> {
        loop {
            if let Some(packet) = self.receive_now()? {
                return Ok(packet);
            }
            let fds = [PollFd::new(&self.socket, PollFlags::IN)];
            if !wait(&fds, self.stop, Some(until))? {
                return Err(io::ErrorKind::TimedOut.into());
            }
        }
    }
}
