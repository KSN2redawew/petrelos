// SPDX-License-Identifier: GPL-3.0-or-later
//! Low Energy devices have numbered values ("attributes") that can be read and written, and that they
//! can send by themselves.

use std::collections::VecDeque;
use std::io;
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use super::channel::Channel;

/// Longer packets than the 23 bytes that every device has to take.
const LONGEST_PACKET: u16 = 517;
/// The longest value there can be.
const LONGEST_VALUE: usize = 512;

const ERROR: u8 = 0x01;
const NOT_FOUND: u8 = 0x0a;

/// A value that the device has sent.
#[derive(Debug, PartialEq, Eq)]
pub struct Sent {
    pub handle: u16,
    pub value: Vec<u8>,
}

/// A value and what can be done with it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Characteristic {
    pub handle: u16,
    /// Up to here there may be descriptions of it.
    pub end: u16,
    pub properties: u8,
    /// None for the long numbers that makers choose themselves.
    pub kind: Option<u16>,
}

fn broken() -> io::Error {
    io::Error::other("the device answers in a way that is not understood")
}

fn short(bytes: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*bytes.get(at..)?.first_chunk()?))
}

fn pair(a: u16, b: u16) -> [u8; 4] {
    let ([a, b], [c, d]) = (a.to_le_bytes(), b.to_le_bytes());
    [a, b, c, d]
}

/// What to do with a packet that is no answer.
#[derive(Debug, PartialEq, Eq)]
enum Other {
    Sent(Sent),
    /// The device wants to hear that it has arrived.
    Confirm(Sent),
    /// It asks us something. We have no attributes.
    Reply(Vec<u8>),
    Nothing,
}

fn other(packet: &[u8]) -> Other {
    let sent = || {
        let handle = short(packet, 1)?;
        let value = packet[3..].to_vec();
        Some(Sent { handle, value })
    };
    match packet.first() {
        Some(0x1b) => sent().map_or(Other::Nothing, Other::Sent),
        Some(0x1d) => sent().map_or(Other::Nothing, Other::Confirm),
        Some(0x02) => {
            let [low, high] = LONGEST_PACKET.to_le_bytes();
            Other::Reply(vec![0x03, low, high])
        }
        // Questions have even numbers. Those with bit 6 want no answer.
        Some(code) if code % 2 == 0 && code & 0x40 == 0 && *code != 0x1e => {
            let handle = short(packet, 1).unwrap_or(0).to_le_bytes();
            // Those that look for something are told that there is nothing.
            let why = if [0x04, 0x06, 0x08, 0x10].contains(code) {
                NOT_FOUND
            } else {
                0x06 // not supported
            };
            Other::Reply(vec![ERROR, *code, handle[0], handle[1], why])
        }
        _ => Other::Nothing,
    }
}

pub struct Attributes<'a> {
    channel: Channel<'a>,
    /// How long a packet can be.
    room: usize,
    sent: VecDeque<Sent>,
}

/// An answer, or the code of the device's error.
type Answer = Result<Vec<u8>, u8>;

fn done(answer: Answer) -> io::Result<Vec<u8>> {
    answer.map_err(|code| io::Error::other(format!("the device refuses, code {code:#04x}")))
}

impl<'a> Attributes<'a> {
    pub fn new(channel: Channel<'a>) -> io::Result<Self> {
        let mut attributes = Self {
            channel,
            room: 23,
            sent: VecDeque::new(),
        };
        let [low, high] = LONGEST_PACKET.to_le_bytes();
        if let Ok(answer) = attributes.ask(&[0x02, low, high])? {
            let theirs = short(&answer, 0).ok_or_else(broken)?;
            attributes.room = theirs.clamp(23, LONGEST_PACKET).into();
        }
        Ok(attributes)
    }

    pub fn socket(&self) -> &OwnedFd {
        &self.channel.socket
    }

    fn handle_other(&mut self, packet: &[u8]) -> io::Result<()> {
        match other(packet) {
            Other::Sent(sent) => self.sent.push_back(sent),
            Other::Confirm(sent) => {
                self.sent.push_back(sent);
                self.channel.send(&[0x1e])?;
            }
            Other::Reply(reply) => self.channel.send(&reply)?,
            Other::Nothing => {}
        }
        Ok(())
    }

    /// What the device has sent by itself. Never waits.
    pub fn sent(&mut self) -> io::Result<Vec<Sent>> {
        while let Some(packet) = self.channel.receive_now()? {
            self.handle_other(&packet)?;
        }
        Ok(self.sent.drain(..).collect())
    }

    /// Something was sent while an answer was waited for.
    pub fn has_sent(&self) -> bool {
        !self.sent.is_empty()
    }

    /// Sends a question and gives the contents of the answer. There is only one at a time.
    fn ask(&mut self, question: &[u8]) -> io::Result<Answer> {
        self.channel.send(question)?;
        let until = Instant::now() + Duration::from_secs(30);
        loop {
            let packet = self.channel.receive(until)?;
            match packet[..] {
                [ERROR, asked, _, _, code] if asked == question[0] => return Ok(Err(code)),
                [code, ref answer @ ..] if code == question[0] + 1 => {
                    return Ok(Ok(answer.to_vec()));
                }
                _ => self.handle_other(&packet)?,
            }
        }
    }

    /// Asks again and again for what lies between two handles. `read` takes an answer apart and gives
    /// the last handle in it.
    fn collect(
        &mut self,
        code: u8,
        (mut start, end): (u16, u16),
        what: &[u8],
        mut read: impl FnMut(&[u8]) -> Option<u16>,
    ) -> io::Result<()> {
        while start <= end {
            let question = [&[code], &pair(start, end)[..], what].concat();
            let answer = match self.ask(&question)? {
                Err(NOT_FOUND) => break,
                answer => done(answer)?,
            };
            let last = read(&answer).ok_or_else(broken)?;
            // Going back would never end.
            if last < start {
                return Err(broken());
            }
            match last.checked_add(1) {
                Some(next) => start = next,
                None => break,
            }
        }
        Ok(())
    }

    /// Where the services of one kind begin and end.
    pub fn services(&mut self, kind: u16) -> io::Result<Vec<(u16, u16)>> {
        const PRIMARY: u16 = 0x2800;
        let mut services = Vec::new();
        let what = pair(PRIMARY, kind);
        self.collect(0x06, (1, 0xffff), &what, |answer| {
            for place in answer.chunks_exact(4) {
                services.push((short(place, 0)?, short(place, 2)?));
            }
            services.last().map(|(_, end)| *end)
        })?;
        Ok(services)
    }

    pub fn characteristics(&mut self, place: (u16, u16)) -> io::Result<Vec<Characteristic>> {
        const DECLARATION: u16 = 0x2803;
        let mut found: Vec<Characteristic> = Vec::new();
        let what = DECLARATION.to_le_bytes();
        self.collect(0x08, place, &what, |answer| {
            let (length, entries) = answer.split_first()?;
            let mut last = None;
            for entry in entries.chunks_exact(usize::from(*length).max(1)) {
                let declared = short(entry, 0)?;
                // The one before ends here.
                if let Some(before) = found.last_mut() {
                    before.end = declared.saturating_sub(1);
                }
                found.push(Characteristic {
                    properties: *entry.get(2)?,
                    handle: short(entry, 3)?,
                    kind: short(entry, 5).filter(|_| entry.len() == 7),
                    end: place.1,
                });
                last = Some(declared);
            }
            last
        })?;
        Ok(found)
    }

    /// The descriptions of a value: handles and kinds.
    pub fn descriptions(&mut self, of: &Characteristic) -> io::Result<Vec<(u16, u16)>> {
        let mut found = Vec::new();
        let Some(start) = of.handle.checked_add(1) else {
            return Ok(found);
        };
        self.collect(0x04, (start, of.end), &[], |answer| {
            let (format, entries) = answer.split_first()?;
            // Format 1 has short numbers, format 2 long ones, which do not matter here.
            let length = if *format == 1 { 4 } else { 18 };
            let mut last = None;
            for entry in entries.chunks_exact(length) {
                let handle = short(entry, 0)?;
                if length == 4 {
                    found.push((handle, short(entry, 2)?));
                }
                last = Some(handle);
            }
            last
        })?;
        Ok(found)
    }

    /// Reads a value of any length.
    pub fn read(&mut self, handle: u16) -> io::Result<Vec<u8>> {
        let [low, high] = handle.to_le_bytes();
        let mut value = done(self.ask(&[0x0a, low, high])?)?;
        let mut last = value.len();
        // A full packet can mean that there is more.
        while last == self.room - 1 && value.len() < LONGEST_VALUE {
            let [a, b] = (value.len() as u16).to_le_bytes();
            match self.ask(&[0x0c, low, high, a, b])? {
                Ok(more) => {
                    last = more.len();
                    value.extend(more);
                }
                // It was all there was.
                Err(0x07 | 0x0b) => break,
                Err(code) => return done(Err(code)),
            }
        }
        Ok(value)
    }

    pub fn write(&mut self, handle: u16, value: &[u8]) -> io::Result<()> {
        let question = [&[0x12], &handle.to_le_bytes()[..], value].concat();
        if question.len() > self.room {
            return Err(io::Error::other("the value is too long"));
        }
        done(self.ask(&question)?).map(|_| ())
    }

    /// Without an answer, for values that change all the time.
    pub fn write_quickly(&mut self, handle: u16, value: &[u8]) -> io::Result<()> {
        let packet = [&[0x52], &handle.to_le_bytes()[..], value].concat();
        if packet.len() > self.room {
            return Err(io::Error::other("the value is too long"));
        }
        self.channel.send(&packet)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packets_that_are_no_answers() {
        let sent = || Sent {
            handle: 0x102,
            value: vec![7, 8],
        };
        assert_eq!(other(&[0x1b, 2, 1, 7, 8]), Other::Sent(sent()));
        assert_eq!(other(&[0x1d, 2, 1, 7, 8]), Other::Confirm(sent()));
        assert_eq!(other(&[0x1b, 2]), Other::Nothing);
        assert_eq!(other(&[]), Other::Nothing);
        // Our side has nothing to look at.
        let reply = |packet: &[u8]| match other(packet) {
            Other::Reply(reply) => reply,
            other => panic!("{other:?}"),
        };
        assert_eq!(reply(&[0x02, 23, 0]), [0x03, 5, 2]);
        assert_eq!(
            reply(&[0x10, 1, 0, 255, 255, 0, 0x28]),
            [1, 0x10, 1, 0, 0x0a]
        );
        assert_eq!(reply(&[0x0a, 3, 0]), [1, 0x0a, 3, 0, 6]);
        // A command wants no answer, and neither does an answer.
        assert_eq!(other(&[0x52, 1, 0, 1]), Other::Nothing);
        assert_eq!(other(&[0x0b, 1]), Other::Nothing);
        assert_eq!(other(&[0x1e]), Other::Nothing);
    }
}
