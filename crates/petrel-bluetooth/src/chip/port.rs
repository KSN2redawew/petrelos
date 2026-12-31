// SPDX-License-Identifier: GPL-3.0-or-later
//! The serial port and the packets on it ("H4": one byte for the kind, then the packet).

use std::fs::OpenOptions;
use std::io;
use std::os::fd::OwnedFd;
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::time::{Duration, Instant};

use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use rustix::termios::{
    ControlModes, OptionalActions, QueueSelector, tcdrain, tcflush, tcgetattr, tcsetattr,
};

use super::Error;
use crate::sys;

const COMMAND: u8 = 1;
const DATA: u8 = 2;
const EVENT: u8 = 4;

/// What the chip says.
#[derive(Debug, PartialEq, Eq)]
pub struct Event {
    pub code: u8,
    pub data: Vec<u8>,
}

impl Event {
    /// The answer to a command, from its status on.
    pub fn answer(&self, command: u16) -> Option<&[u8]> {
        let [low, high] = command.to_le_bytes();
        match (self.code, &self.data[..]) {
            (0x0e, [_, a, b, answer @ ..]) if [*a, *b] == [low, high] => Some(answer),
            _ => None,
        }
    }

    /// The chip does not want to do a command.
    pub fn refusal(&self, command: u16) -> Option<u8> {
        let [low, high] = command.to_le_bytes();
        match (self.code, &self.data[..]) {
            (0x0f, [status, _, a, b]) if [*a, *b] == [low, high] && *status != 0 => Some(*status),
            _ => self
                .answer(command)
                .and_then(|answer| answer.first().copied())
                .filter(|status| *status != 0),
        }
    }
}

pub struct Port {
    fd: OwnedFd,
    /// Read, but not looked at yet.
    waiting: Vec<u8>,
    /// Bytes that make no sense. With the wrong speed there are many.
    strange: usize,
}

/// Takes the first packet out. None if it is not complete yet.
fn next_event(waiting: &mut Vec<u8>, strange: &mut usize) -> Option<Event> {
    loop {
        let (length, event) = match waiting[..] {
            [] => return None,
            [EVENT, code, length, ..] => (3 + usize::from(length), Some(code)),
            // The chip's own log comes as data.
            [DATA, _, _, low, high, ..] => (5 + usize::from(u16::from_le_bytes([low, high])), None),
            [EVENT | DATA, ..] => return None,
            [byte, ..] => {
                // In-band sleep is allowed to say something at any time.
                *strange += usize::from(!(0xfc..=0xfe).contains(&byte));
                waiting.remove(0);
                continue;
            }
        };
        if waiting.len() < length {
            return None;
        }
        let packet: Vec<_> = waiting.drain(..length).collect();
        if let Some(code) = event {
            let data = packet[3..].to_vec();
            return Some(Event { code, data });
        }
    }
}

impl Port {
    /// At the speed that every chip starts with.
    pub fn open(path: &Path) -> Result<Self, Error> {
        let failed = |error: io::Error| Error::Port("open", error);
        let fd: OwnedFd = OpenOptions::new()
            .read(true)
            .write(true)
            .custom_flags(libc::O_NOCTTY | libc::O_NONBLOCK)
            .open(path)
            .map_err(failed)?
            .into();
        let mut port = Self {
            fd,
            waiting: Vec::new(),
            strange: 0,
        };
        sys::keep_port_awake(&port.fd, true).map_err(failed)?;
        port.set(super::Speed::Start, true)?;
        port.forget()?;
        Ok(port)
    }

    pub fn into_inner(self) -> OwnedFd {
        self.fd
    }

    /// 8 bits, no parity, one stop bit, and nothing changed on the way.
    fn set(&mut self, speed: super::Speed, flow: bool) -> Result<(), Error> {
        let set = || {
            let mut mode = tcgetattr(&self.fd)?;
            mode.make_raw();
            mode.control_modes |= ControlModes::CLOCAL | ControlModes::CREAD;
            mode.control_modes &= !ControlModes::CSTOPB;
            mode.control_modes.set(ControlModes::CRTSCTS, flow);
            mode.set_speed(speed.bits_per_second())?;
            tcsetattr(&self.fd, OptionalActions::Now, &mode)
        };
        set().map_err(|error| Error::Port("set up", error.into()))
    }

    fn forget(&mut self) -> Result<(), Error> {
        self.waiting.clear();
        self.strange = 0;
        tcflush(&self.fd, QueueSelector::IOFlush)
            .map_err(|error| Error::Port("empty", error.into()))
    }

    fn wait(&self, flags: PollFlags, until: Instant) -> io::Result<bool> {
        loop {
            let left = until.saturating_duration_since(Instant::now());
            let left = Timespec {
                tv_sec: left.as_secs().try_into().unwrap_or(i64::MAX),
                tv_nsec: left.subsec_nanos().into(),
            };
            let mut fds = [PollFd::new(&self.fd, flags)];
            match poll(&mut fds, Some(&left)) {
                Ok(0) => return Ok(false),
                Ok(_) if fds[0].revents().intersects(flags) => return Ok(true),
                Ok(_) => return Err(io::ErrorKind::BrokenPipe.into()),
                Err(Errno::INTR) => {}
                Err(error) => return Err(error.into()),
            }
        }
    }

    pub fn send(&mut self, command: u16, contents: &[u8]) -> Result<(), Error> {
        let [low, high] = command.to_le_bytes();
        let length = u8::try_from(contents.len()).expect("commands are short");
        let packet = [&[COMMAND, low, high, length], contents].concat();
        let until = Instant::now() + Duration::from_secs(5);
        let mut left = &packet[..];
        while !left.is_empty() {
            match rustix::io::write(&self.fd, left) {
                Ok(written) => left = &left[written..],
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) => {
                    let ready = self.wait(PollFlags::OUT, until);
                    if !ready.map_err(|error| Error::Port("write to", error))? {
                        // The chip holds its line: it is off, or not there.
                        return Err(Error::Silent("does not take anything"));
                    }
                }
                Err(error) => return Err(Error::Port("write to", error.into())),
            }
        }
        Ok(())
    }

    /// The next event, or None if there is none for so long.
    pub fn event(&mut self, patience: Duration) -> Result<Option<Event>, Error> {
        let until = Instant::now() + patience;
        loop {
            if let Some(event) = next_event(&mut self.waiting, &mut self.strange) {
                return Ok(Some(event));
            }
            let failed = |error| Error::Port("read from", error);
            if !self.wait(PollFlags::IN, until).map_err(failed)? {
                return Ok(None);
            }
            let mut buffer = [0; 1024];
            match rustix::io::read(&self.fd, &mut buffer) {
                Ok(0) => return Err(failed(io::ErrorKind::UnexpectedEof.into())),
                Ok(got) => self.waiting.extend(&buffer[..got]),
                Err(Errno::INTR | Errno::AGAIN) => {}
                Err(error) => return Err(failed(error.into())),
            }
        }
    }

    /// Sends a command and waits for the event that `fits`. All others are left out.
    pub fn ask<T>(
        &mut self,
        what: &'static str,
        command: u16,
        contents: &[u8],
        patience: Duration,
        fits: impl Fn(&Event) -> Option<T>,
    ) -> Result<T, Error> {
        self.send(command, contents)?;
        let until = Instant::now() + patience;
        while let Some(event) = self.event(until.saturating_duration_since(Instant::now()))? {
            if let Some(answer) = fits(&event) {
                return Ok(answer);
            }
            if let Some(code) = event.refusal(command) {
                return Err(Error::Refused(what, code));
            }
        }
        // A lost byte or two is noise. More than that is a language we do not speak.
        Err(if self.strange > 2 || !self.waiting.is_empty() {
            Error::Garbled(what)
        } else {
            Error::Silent(what)
        })
    }

    /// Drops what still comes, until it is quiet.
    pub fn settle(&mut self) -> Result<(), Error> {
        for _ in 0..50 {
            if self.event(Duration::from_millis(20))?.is_none() {
                self.waiting.clear();
                break;
            }
        }
        self.strange = 0;
        Ok(())
    }

    /// Changes the speed on both sides.
    pub fn change_speed(&mut self, speed: super::Speed) -> Result<(), Error> {
        const SET_SPEED: u16 = 0xfc48;
        let failed = |error: io::Error| Error::Port("change the speed of", error);
        // The answer comes at the new speed, so the chip has to wait with it until we are there.
        self.set(super::Speed::Start, false)?;
        sys::set_ready(&self.fd, false).map_err(failed)?;
        self.send(SET_SPEED, &[speed.code()])?;
        tcdrain(&self.fd).map_err(|error| failed(error.into()))?;
        std::thread::sleep(Duration::from_millis(5));
        self.set(speed, true)?;
        sys::set_ready(&self.fd, true).map_err(failed)?;
        // Chips differ in how they answer, and some do not. The next command shows whether it worked.
        self.settle()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn events(bytes: &[u8]) -> (Vec<Event>, usize, usize) {
        let (mut waiting, mut strange) = (bytes.to_vec(), 0);
        let events = std::iter::from_fn(|| next_event(&mut waiting, &mut strange)).collect();
        (events, waiting.len(), strange)
    }

    #[test]
    fn packets_are_taken_apart() {
        let event = |code, data: &[u8]| Event {
            code,
            data: data.into(),
        };
        let one = [4, 0x0e, 4, 1, 3, 12, 0];
        let (found, left, strange) = events(&one);
        assert_eq!(found, [event(0x0e, &[1, 3, 12, 0])]);
        assert_eq!((left, strange), (0, 0));
        assert_eq!(found[0].answer(0x0c03), Some(&[0][..]));
        assert_eq!(found[0].answer(0x0c04), None);
        assert_eq!(found[0].refusal(0x0c03), None);

        // Sleep bytes and the chip's log between the events.
        let log = [2, 0xdc, 0x2e, 3, 0, 4, 4, 4];
        let mixed = [&[0xfe, 0xfd][..], &one, &log, &[0xfe], &one].concat();
        let (found, left, strange) = events(&mixed);
        assert_eq!((found.len(), left, strange), (2, 0, 0));

        for length in 0..one.len() {
            assert_eq!(events(&one[..length]).0, []);
        }
        assert_eq!(events(&[0x55; 9]), (Vec::new(), 0, 9));
    }

    #[test]
    fn refusals() {
        let event = |code, data: &[u8]| Event {
            code,
            data: data.into(),
        };
        assert_eq!(event(0x0f, &[1, 1, 0, 0xfc]).refusal(0xfc00), Some(1));
        assert_eq!(event(0x0f, &[0, 1, 0, 0xfc]).refusal(0xfc00), None);
        assert_eq!(event(0x0e, &[1, 0, 0xfc, 0x12]).refusal(0xfc00), Some(0x12));
        assert_eq!(event(0x0e, &[1, 0, 0xfc]).refusal(0xfc00), None);
        assert_eq!(event(0xff, &[1, 0, 0xfc, 0x12]).refusal(0xfc00), None);
    }
}
