// SPDX-License-Identifier: GPL-3.0-or-later
//! Addresses of devices. They follow their owners around, so they are not printed by accident.

use std::fmt;

/// The numbers are the kernel's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Kind {
    Classic = 0,
    /// Low Energy, given to the maker of the device.
    Public = 1,
    /// Low Energy, made up by the device.
    Random = 2,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub struct Address {
    /// The last byte first, as everywhere in Bluetooth.
    pub bytes: [u8; 6],
    pub kind: Kind,
}

impl Address {
    /// From the seven bytes that the kernel uses.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let (bytes, rest) = bytes.split_first_chunk()?;
        let kind = match rest.first()? {
            0 => Kind::Classic,
            1 => Kind::Public,
            2 => Kind::Random,
            _ => return None,
        };
        Some(Self {
            bytes: *bytes,
            kind,
        })
    }

    pub fn written(self) -> [u8; 7] {
        let [a, b, c, d, e, f] = self.bytes;
        [a, b, c, d, e, f, self.kind as u8]
    }

    pub fn low_energy(self) -> bool {
        self.kind != Kind::Classic
    }

    /// The whole address, for people who asked for it.
    pub fn text(self) -> String {
        let [a, b, c, d, e, f] = self.bytes;
        format!("{f:02x}:{e:02x}:{d:02x}:{c:02x}:{b:02x}:{a:02x}")
    }
}

/// Without the address itself.
impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "Address({:?})", self.kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_and_written() {
        let bytes = [1, 2, 3, 4, 5, 6, 2];
        let address = Address::read(&bytes).unwrap();
        assert_eq!(address.written(), bytes);
        assert_eq!(address.text(), "06:05:04:03:02:01");
        assert_eq!(format!("{address:?}"), "Address(Random)");
        assert_eq!(Address::read(&bytes[..6]), None);
        assert_eq!(Address::read(&[0, 0, 0, 0, 0, 0, 3]), None);
    }
}
