// SPDX-License-Identifier: GPL-3.0-or-later
//! Input devices whose reports come from this program: the kernel's `/dev/uhid`.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::unix::fs::OpenOptionsExt;

use crate::sys::Input;

/// What a report is for. The numbers are the kernel's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Use {
    Feature = 0,
    Output = 1,
    Input = 2,
}

impl Use {
    fn read(number: u8) -> Option<Self> {
        match number {
            0 => Some(Self::Feature),
            1 => Some(Self::Output),
            2 => Some(Self::Input),
            _ => None,
        }
    }
}

/// What the kernel wants.
#[derive(Debug, PartialEq, Eq)]
pub enum Request {
    /// Send this to the device. The report's number comes first, if the device numbers them.
    Output(Vec<u8>),
    Get {
        id: u32,
        number: u8,
        kind: Use,
    },
    Set {
        id: u32,
        kind: Use,
        report: Vec<u8>,
    },
}

const LONGEST: usize = 4096;
/// A `struct uhid_event`: a number and the largest of its contents.
const EVENT: usize = 4 + 128 + 64 + 64 + 2 + 2 + 4 * 4 + LONGEST;

fn request(event: &[u8]) -> Option<Request> {
    let (code, data) = event.split_first_chunk()?;
    let number = |at: usize| Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?));
    let short = |at: usize| Some(u16::from_le_bytes(*data.get(at..)?.first_chunk()?));
    match u32::from_le_bytes(*code) {
        6 => {
            let length = short(LONGEST)?.into();
            Some(Request::Output(data.get(..length)?.to_vec()))
        }
        9 => Some(Request::Get {
            id: number(0)?,
            number: *data.get(4)?,
            kind: Use::read(*data.get(5)?)?,
        }),
        13 => Some(Request::Set {
            id: number(0)?,
            kind: Use::read(*data.get(5)?)?,
            report: data.get(8..)?.get(..short(6)?.into())?.to_vec(),
        }),
        _ => None, // it starts, stops, opens and closes the device
    }
}

fn text(room: usize, text: &str) -> Vec<u8> {
    let end = text.floor_char_boundary(room - 1);
    let mut bytes = text.as_bytes()[..end].to_vec();
    bytes.resize(room, 0);
    bytes
}

fn new_device(name: &str, input: &Input) -> io::Result<Vec<u8>> {
    const BLUETOOTH: u16 = 5;
    if input.descriptor.is_empty() || input.descriptor.len() > LONGEST {
        return Err(io::Error::other("the device does not describe its reports"));
    }
    let mut event = 11u32.to_le_bytes().to_vec();
    event.extend(text(128, name));
    event.extend([0; 128]); // where it is, and its address, which stays here
    event.extend((input.descriptor.len() as u16).to_le_bytes());
    event.extend(BLUETOOTH.to_le_bytes());
    let numbers = [
        input.vendor,
        input.product,
        input.version,
        input.country.into(),
    ];
    event.extend(numbers.into_iter().flat_map(|n| u32::from(n).to_le_bytes()));
    event.extend(&input.descriptor);
    Ok(event)
}

/// It is there as long as this lives.
pub struct Device(File);

impl Device {
    pub fn new(name: &str, input: &Input) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true).write(true);
        let mut file = options.custom_flags(libc::O_NONBLOCK).open("/dev/uhid")?;
        file.write_all(&new_device(name, input)?)?;
        Ok(Self(file))
    }

    pub fn input(&mut self, report: &[u8]) -> io::Result<()> {
        let report = &report[..report.len().min(LONGEST)];
        let length = (report.len() as u16).to_le_bytes();
        self.0
            .write_all(&[&12u32.to_le_bytes(), &length[..], report].concat())
    }

    /// The answer to `Get`. None if it cannot be had.
    pub fn got(&mut self, id: u32, report: Option<&[u8]>) -> io::Result<()> {
        const FAILED: u16 = 5;
        let error = if report.is_none() { FAILED } else { 0 };
        let report = report.unwrap_or_default();
        let mut event = [10u32, id].map(u32::to_le_bytes).concat();
        event.extend(error.to_le_bytes());
        event.extend((report.len() as u16).to_le_bytes());
        event.extend(report);
        self.0.write_all(&event)
    }

    /// The answer to `Set`.
    pub fn set(&mut self, id: u32, done: bool) -> io::Result<()> {
        let mut event = [14u32, id].map(u32::to_le_bytes).concat();
        event.extend(if done { [0, 0] } else { [5, 0] });
        self.0.write_all(&event)
    }

    /// The next request, if there is one now.
    pub fn request(&mut self) -> io::Result<Option<Request>> {
        let mut event = vec![0; EVENT];
        loop {
            match self.0.read(&mut event) {
                Ok(got) => {
                    if let Some(request) = request(&event[..got]) {
                        return Ok(Some(request));
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                Err(error) => return Err(error),
            }
        }
    }
}

impl AsFd for Device {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.0.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_are_read() {
        let mut output = 6u32.to_le_bytes().to_vec();
        output.extend([1, 2]);
        output.resize(4 + LONGEST, 0);
        output.extend([2, 0, 1]);
        assert_eq!(request(&output), Some(Request::Output(vec![1, 2])));

        let get = [9, 0, 0, 0, 7, 0, 0, 0, 3, 0];
        let expected = Request::Get {
            id: 7,
            number: 3,
            kind: Use::Feature,
        };
        assert_eq!(request(&get), Some(expected));

        let set = [13, 0, 0, 0, 7, 0, 0, 0, 3, 1, 2, 0, 3, 9];
        let expected = Request::Set {
            id: 7,
            kind: Use::Output,
            report: vec![3, 9],
        };
        assert_eq!(request(&set), Some(expected));
        assert_eq!(request(&set[..13]), None);
        assert_eq!(request(&[2, 0, 0, 0]), None);
    }

    #[test]
    fn a_new_device_has_the_kernels_layout() {
        let input = Input {
            descriptor: vec![5, 1, 9],
            vendor: 0x54c,
            ..Input::default()
        };
        let event = new_device("Keys", &input).unwrap();
        assert_eq!(event.len(), EVENT - LONGEST + 3);
        assert_eq!(event[..9], *b"\x0b\0\0\0Keys\0");
        assert_eq!(event[260..268], [3, 0, 5, 0, 0x4c, 5, 0, 0]);
        assert_eq!(event[280..], [5, 1, 9]);
        assert!(new_device("Keys", &Input::default()).is_err());
    }
}
