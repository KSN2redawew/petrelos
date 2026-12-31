// SPDX-License-Identifier: GPL-3.0-or-later
//! Netlink messages: how programs talk to the kernel about networks.

use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::time::Duration;

use crate::sys;

const ERROR: u16 = 2;
const DONE: u16 = 3;
const HEADER: usize = 16;

const REQUEST: u16 = 1;
const ACK: u16 = 4;
pub const DUMP: u16 = 0x300;
pub const CREATE: u16 = 0x400;
pub const REPLACE: u16 = 0x100;

/// A message in the making.
pub struct Message(Vec<u8>);

impl Message {
    pub fn new(kind: u16, flags: u16) -> Self {
        let mut bytes = vec![0; HEADER];
        bytes[4..6].copy_from_slice(&kind.to_ne_bytes());
        bytes[6..8].copy_from_slice(&(flags | REQUEST | ACK).to_ne_bytes());
        Self(bytes)
    }

    /// The fixed part that follows the header.
    pub fn raw(mut self, bytes: &[u8]) -> Self {
        self.0.extend(bytes);
        self.pad();
        self
    }

    fn pad(&mut self) {
        self.0.resize(self.0.len().next_multiple_of(4), 0);
    }

    pub fn attribute(mut self, kind: u16, value: &[u8]) -> Self {
        let length = u16::try_from(value.len() + 4).expect("attributes are short");
        self.0.extend(length.to_ne_bytes());
        self.0.extend(kind.to_ne_bytes());
        self.raw(value)
    }

    pub fn flag(self, kind: u16) -> Self {
        self.attribute(kind, &[])
    }

    pub fn number(self, kind: u16, value: u32) -> Self {
        self.attribute(kind, &value.to_ne_bytes())
    }

    fn finish(mut self, sequence: u32) -> zeroize::Zeroizing<Vec<u8>> {
        let length = u32::try_from(self.0.len()).expect("messages are short");
        self.0[..4].copy_from_slice(&length.to_ne_bytes());
        self.0[8..12].copy_from_slice(&sequence.to_ne_bytes());
        // Some have keys.
        zeroize::Zeroizing::new(self.0)
    }
}

/// Goes through the attributes, up to the first broken one.
#[derive(Clone, Copy)]
pub struct Attributes<'a>(pub &'a [u8]);

impl<'a> Iterator for Attributes<'a> {
    type Item = (u16, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let length = usize::from(u16::from_ne_bytes(*self.0.first_chunk()?));
        let kind = u16::from_ne_bytes(self.0.get(2..4)?.try_into().ok()?);
        let value = self.0.get(4..length)?;
        self.0 = self.0.get(length.next_multiple_of(4)..).unwrap_or(&[]);
        Some((kind & 0x3fff, value)) // without the marks for nested ones and byte order
    }
}

impl<'a> Attributes<'a> {
    pub fn get(mut self, kind: u16) -> Option<&'a [u8]> {
        self.find(|(found, _)| *found == kind)
            .map(|(_, value)| value)
    }

    pub fn has(self, kind: u16) -> bool {
        self.get(kind).is_some()
    }

    pub fn array<const N: usize>(self, kind: u16) -> Option<[u8; N]> {
        self.get(kind)?.try_into().ok()
    }

    pub fn number(self, kind: u16) -> Option<u32> {
        self.array(kind).map(u32::from_ne_bytes)
    }

    pub fn short(self, kind: u16) -> Option<u16> {
        self.array(kind).map(u16::from_ne_bytes)
    }
}

/// One message from the kernel, without its header.
#[derive(Debug, PartialEq, Eq)]
pub struct Reply {
    pub kind: u16,
    pub sequence: u32,
    pub body: Vec<u8>,
}

/// Takes a packet of messages apart, up to the first broken one.
fn replies(mut packet: &[u8]) -> Vec<Reply> {
    let mut replies = Vec::new();
    while let Some(length) = packet.first_chunk() {
        let length = u32::from_ne_bytes(*length) as usize;
        let Some(message) = packet.get(..length).filter(|all| all.len() >= HEADER) else {
            break;
        };
        replies.push(Reply {
            kind: u16::from_ne_bytes([message[4], message[5]]),
            sequence: u32::from_ne_bytes([message[8], message[9], message[10], message[11]]),
            body: message[HEADER..].to_vec(),
        });
        packet = packet.get(length.next_multiple_of(4)..).unwrap_or(&[]);
    }
    replies
}

/// A socket to the kernel. One is used either for requests or for events.
pub struct Netlink {
    fd: OwnedFd,
    sequence: u32,
    buffer: Vec<u8>,
}

impl Netlink {
    pub fn open(protocol: i32) -> io::Result<Self> {
        let fd = sys::netlink(protocol)?;
        // The kernel answers before `send` returns, so this is only a safety net.
        sys::set_patience(&fd, Duration::from_secs(5))?;
        Ok(Self {
            fd,
            sequence: 0,
            buffer: vec![0; 1 << 16],
        })
    }

    pub fn join_group(&self, group: u32) -> io::Result<()> {
        sys::join_group(&self.fd, group)
    }

    /// Sends it and waits for the kernel's answers and its verdict.
    pub fn request(&mut self, message: Message) -> io::Result<Vec<Reply>> {
        self.sequence = self.sequence.wrapping_add(1);
        sys::send(&self.fd, &message.finish(self.sequence))?;
        let mut answers = Vec::new();
        loop {
            for reply in replies(sys::receive(&self.fd, &mut self.buffer, true)?) {
                if reply.sequence != self.sequence {
                    continue; // late, from a request that was given up
                }
                match reply.kind {
                    ERROR | DONE => {
                        let code = reply
                            .body
                            .first_chunk()
                            .map_or(0, |c| i32::from_ne_bytes(*c));
                        if code < 0 {
                            return Err(io::Error::from_raw_os_error(code.saturating_neg()));
                        }
                        return Ok(answers);
                    }
                    _ => answers.push(reply),
                }
            }
        }
    }

    /// The events that have arrived. Never waits. An error can mean that some were lost.
    pub fn events(&mut self) -> io::Result<Vec<Reply>> {
        let mut events = Vec::new();
        loop {
            match sys::receive(&self.fd, &mut self.buffer, false) {
                Ok(packet) => events.extend(replies(packet)),
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(events),
                Err(error) => return Err(error),
            }
        }
    }
}

impl AsFd for Netlink {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.fd.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_can_be_read() {
        let inner = Message(Vec::new()).number(1, 7).attribute(2, b"abc").0;
        let message = Message::new(20, DUMP).raw(&[9; 4]);
        let bytes = message.attribute(5 | 1 << 15, &inner).flag(6).finish(3);
        let [reply] = &replies(&bytes)[..] else {
            panic!()
        };
        assert_eq!((reply.kind, reply.sequence), (20, 3));
        let all = Attributes(&reply.body[4..]);
        let nested = Attributes(all.get(5).unwrap());
        assert_eq!(nested.number(1), Some(7));
        assert_eq!(nested.get(2), Some(&b"abc"[..]));
        assert_eq!(nested.number(2), None);
        assert!(all.has(6) && !all.has(7));

        let twice = [&bytes[..], &bytes[..]].concat();
        assert_eq!(replies(&twice).len(), 2);
        for length in 0..bytes.len() {
            assert_eq!(replies(&bytes[..length]), []);
            Attributes(&reply.body[..length.min(reply.body.len())]).count();
        }
    }

    #[test]
    fn nonsense_ends() {
        for value in 0..=255 {
            let nonsense = [value; 64];
            Attributes(&nonsense).count();
            replies(&nonsense);
        }
        assert_eq!(Attributes(&[0; 16]).count(), 0);
        assert_eq!(replies(&[0; 64]), []);
    }
}
