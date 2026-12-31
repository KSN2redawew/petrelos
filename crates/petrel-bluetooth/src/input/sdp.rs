// SPDX-License-Identifier: GPL-3.0-or-later
//! Service discovery: Classic devices are asked what they can do and how. Only what is needed for
//! input.

use std::io;
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use super::channel::Channel;
use crate::address::Address;
use crate::sys::{Input, Place};

const PORT: Place = Place::Port(1);
const INPUT: u16 = 0x1124;
/// Who made the device.
const IDENTITY: u16 = 0x1200;

/// The answers are longer than one packet, but not longer than this.
const LONGEST: usize = 1 << 16;

fn broken() -> io::Error {
    io::Error::other("the device describes itself in a way that is not understood")
}

/// A value in an answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Value<'a> {
    Number(u32),
    Text(&'a [u8]),
    List(&'a [u8]),
    Other,
}

/// Takes the first value off. None at the end, or if it is broken.
fn value<'a>(bytes: &mut &'a [u8]) -> Option<Value<'a>> {
    let (head, rest) = bytes.split_first()?;
    let (kind, size) = (head >> 3, head & 7);
    let long = |bytes: &[u8]| {
        bytes
            .iter()
            .fold(0, |sum, byte| sum << 8 | usize::from(*byte))
    };
    let (length, rest) = match size {
        0 if kind == 0 => (0, rest),
        0..=4 => (1 << size, rest),
        // The length itself has 1, 2 or 4 bytes.
        _ => {
            let (length, rest) = rest.split_at_checked(1 << (size - 5))?;
            (long(length), rest)
        }
    };
    let (contents, rest) = rest.split_at_checked(length)?;
    *bytes = rest;
    Some(match (kind, contents.len()) {
        (1 | 2 | 5, 1 | 2 | 4) => Value::Number(long(contents) as u32),
        (4, _) => Value::Text(contents),
        (6 | 7, _) => Value::List(contents),
        _ => Value::Other,
    })
}

fn values(mut bytes: &[u8]) -> impl Iterator<Item = Value<'_>> {
    std::iter::from_fn(move || value(&mut bytes))
}

/// The attributes of the first service in an answer.
struct Service<'a>(&'a [u8]);

impl<'a> Service<'a> {
    fn first(answer: &'a [u8]) -> Option<Self> {
        let Value::List(services) = values(answer).next()? else {
            return None;
        };
        match values(services).next()? {
            Value::List(service) => Some(Self(service)),
            _ => None,
        }
    }

    fn get(&self, attribute: u32) -> Option<Value<'a>> {
        let mut all = values(self.0);
        while let (Some(number), Some(value)) = (all.next(), all.next()) {
            if number == Value::Number(attribute) {
                return Some(value);
            }
        }
        None
    }

    fn number(&self, attribute: u32) -> Option<u32> {
        match self.get(attribute)? {
            Value::Number(number) => Some(number),
            _ => None,
        }
    }

    /// The report descriptor: a list of lists of a kind and a text.
    fn descriptor(&self) -> Option<&'a [u8]> {
        const REPORT: u32 = 0x22;
        let Value::List(all) = self.get(0x206)? else {
            return None;
        };
        values(all).find_map(|entry| {
            let Value::List(entry) = entry else {
                return None;
            };
            let mut entry = values(entry);
            match (entry.next()?, entry.next()?) {
                (Value::Number(REPORT), Value::Text(text)) => Some(text),
                _ => None,
            }
        })
    }
}

/// Asks for all attributes of one kind of service.
fn question(number: u16, service: u16, continuation: &[u8]) -> Vec<u8> {
    let [high, low] = service.to_be_bytes();
    let mut contents = vec![0x35, 3, 0x19, high, low];
    contents.extend([0xff, 0xff]); // as much as there is
    contents.extend([0x35, 5, 0x0a, 0, 0, 0xff, 0xff]);
    contents.push(continuation.len() as u8);
    contents.extend(continuation);
    let length = contents.len() as u16;
    let head = [number.to_be_bytes(), length.to_be_bytes()].concat();
    [&[6], &head[..], &contents].concat()
}

/// One packet of an answer: its part of the attributes, and what to ask with for more.
fn part(packet: &[u8], number: u16) -> Option<(&[u8], &[u8])> {
    let [7, a, b, _, _, length @ ..] = packet else {
        return None;
    };
    if [*a, *b] != number.to_be_bytes() {
        return None;
    }
    let (length, rest) = length.split_first_chunk()?;
    let (attributes, rest) = rest.split_at_checked(u16::from_be_bytes(*length).into())?;
    let (length, rest) = rest.split_first()?;
    Some((attributes, rest.get(..usize::from(*length))?))
}

fn ask(channel: &Channel, service: u16) -> io::Result<Vec<u8>> {
    let mut answer = Vec::new();
    let mut continuation = Vec::new();
    for number in 1.. {
        channel.send(&question(number, service, &continuation))?;
        let packet = channel.receive(Instant::now() + Duration::from_secs(10))?;
        let (attributes, more) = part(&packet, number).ok_or_else(broken)?;
        answer.extend(attributes);
        if more.is_empty() {
            break;
        }
        // Without new bytes it could go on for ever.
        if attributes.is_empty() || answer.len() > LONGEST {
            return Err(broken());
        }
        continuation = more.to_vec();
    }
    Ok(answer)
}

fn input(service: &[u8], identity: &[u8]) -> Option<Input> {
    let service = Service::first(service)?;
    let identity = Service::first(identity);
    let who = |attribute| {
        let number = identity.as_ref()?.number(attribute)?;
        u16::try_from(number).ok()
    };
    let short = |attribute| service.number(attribute).map(|number| number as u8);
    Some(Input {
        descriptor: service.descriptor()?.to_vec(),
        parser: service.number(0x201).map_or(0x100, |number| number as u16),
        subclass: short(0x202).unwrap_or(0),
        country: short(0x203).unwrap_or(0),
        vendor: who(0x201).unwrap_or(0),
        product: who(0x202).unwrap_or(0),
        version: who(0x203).unwrap_or(0),
    })
}

/// What the kernel must know about a device before it can use its input.
pub fn describe(own: Address, device: Address, stop: &OwnedFd) -> io::Result<Input> {
    let patience = Duration::from_secs(20);
    let channel = Channel::open(own, device, PORT, false, stop, patience)?;
    let service = ask(&channel, INPUT)?;
    // Game controllers are told apart by this, but it is not everywhere.
    let identity = ask(&channel, IDENTITY).unwrap_or_default();
    input(&service, &identity).ok_or_else(broken)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(contents: &[u8]) -> Vec<u8> {
        [
            &[0x36],
            &(contents.len() as u16).to_be_bytes()[..],
            contents,
        ]
        .concat()
    }

    fn attribute(number: u16, value: &[u8]) -> Vec<u8> {
        [&[9], &number.to_be_bytes()[..], value].concat()
    }

    fn a_keyboard() -> Vec<u8> {
        let descriptor = [&[0x25, 4][..], &[5, 1, 9, 6]].concat();
        let descriptor = list(&[&[8, 0x22][..], &descriptor].concat());
        let attributes = [
            attribute(0, &[0x0a, 0, 1, 0, 0]),
            attribute(0x201, &[9, 1, 0x11]),
            attribute(0x202, &[8, 0x40]),
            attribute(0x203, &[8, 33]),
            attribute(0x204, &[0x28, 1]),
            attribute(0x206, &list(&descriptor)),
        ];
        list(&list(&attributes.concat()))
    }

    #[test]
    fn a_keyboard_is_described() {
        let identity = [
            attribute(0x201, &[9, 0x05, 0x4c]),
            attribute(0x202, &[9, 0x0c, 0xe6]),
        ];
        let identity = list(&list(&identity.concat()));
        let expected = Input {
            descriptor: vec![5, 1, 9, 6],
            parser: 0x111,
            country: 33,
            subclass: 0x40,
            vendor: 0x54c,
            product: 0xce6,
            version: 0,
        };
        assert_eq!(input(&a_keyboard(), &identity), Some(expected));
        assert!(input(&a_keyboard(), &[]).is_some());
        assert_eq!(input(&list(&[]), &identity), None);
    }

    #[test]
    fn questions_and_parts() {
        let expected = [
            6, 0, 1, 0, 15, 0x35, 3, 0x19, 0x11, 0x24, 0xff, 0xff, 0x35, 5, 0x0a, 0, 0, 0xff, 0xff,
            0,
        ];
        assert_eq!(question(1, INPUT, &[]), expected);
        assert_eq!(question(1, INPUT, &[7, 8])[4], 17);
        let packet = [7, 0, 1, 0, 6, 0, 2, 9, 9, 1, 5];
        assert_eq!(part(&packet, 1), Some((&[9, 9][..], &[5][..])));
        assert_eq!(part(&packet, 2), None);
        for length in 0..packet.len() {
            assert_eq!(part(&packet[..length], 1), None);
        }
    }

    #[test]
    fn nonsense_ends() {
        let whole = a_keyboard();
        for length in 0..whole.len() {
            assert_eq!(input(&whole[..length], &[]), None);
        }
        for byte in 0..=255 {
            for at in 0..whole.len() {
                let mut changed = whole.clone();
                changed[at] = byte;
                let _ = input(&changed, &changed);
            }
            let _ = input(&[byte; 64], &[byte; 64]);
        }
    }
}
