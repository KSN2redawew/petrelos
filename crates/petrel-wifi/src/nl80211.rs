// SPDX-License-Identifier: GPL-3.0-or-later
//! The kernel's interface for Wi-Fi drivers.

use std::io;

use crate::Security;
use crate::elements::{Bss, CIPHER_CCMP, RSN};
use crate::handshake::Key;
use crate::netlink::{Attributes, DUMP, Message, Netlink, Reply};

const GENERIC: i32 = 16;
/// The family that knows the numbers of the others.
const CONTROL: u16 = 16;
const GET_FAMILY: u8 = 3;

mod command {
    pub const GET_INTERFACE: u8 = 5;
    pub const NEW_KEY: u8 = 11;
    pub const GET_STATION: u8 = 17;
    pub const SET_STATION: u8 = 18;
    pub const REQ_SET_REG: u8 = 27;
    pub const GET_SCAN: u8 = 32;
    pub const TRIGGER_SCAN: u8 = 33;
    pub const NEW_SCAN_RESULTS: u8 = 34;
    pub const SCAN_ABORTED: u8 = 35;
    pub const CONNECT: u8 = 46;
    pub const ROAM: u8 = 47;
    pub const DISCONNECT: u8 = 48;
}

mod attribute {
    pub const IFINDEX: u16 = 3;
    pub const MAC: u16 = 6;
    pub const KEY_DATA: u16 = 7;
    pub const KEY_IDX: u16 = 8;
    pub const KEY_CIPHER: u16 = 9;
    pub const KEY_SEQ: u16 = 10;
    pub const STA_INFO: u16 = 21;
    pub const REG_ALPHA2: u16 = 33;
    pub const WIPHY_FREQ: u16 = 38;
    pub const IE: u16 = 42;
    pub const SCAN_SSIDS: u16 = 45;
    pub const BSS: u16 = 47;
    pub const SSID: u16 = 52;
    pub const AUTH_TYPE: u16 = 53;
    pub const REASON_CODE: u16 = 54;
    pub const KEY_TYPE: u16 = 55;
    pub const TIMED_OUT: u16 = 65;
    pub const USE_MFP: u16 = 66;
    pub const STA_FLAGS2: u16 = 67;
    pub const CONTROL_PORT: u16 = 68;
    pub const PRIVACY: u16 = 70;
    pub const DISCONNECTED_BY_AP: u16 = 71;
    pub const STATUS_CODE: u16 = 72;
    pub const CIPHER_SUITES_PAIRWISE: u16 = 73;
    pub const CIPHER_SUITE_GROUP: u16 = 74;
    pub const WPA_VERSIONS: u16 = 75;
    pub const AKM_SUITES: u16 = 76;
    pub const REQ_IE: u16 = 77;
    pub const SOCKET_OWNER: u16 = 204;
}

/// The marks that newer kernels want on attributes with others inside.
const NESTED: u16 = 1 << 15;
const NO_SUCH_LINK: u16 = 3; // "leaving"

/// What the driver tells by itself.
#[derive(Debug, PartialEq, Eq)]
pub enum Event {
    Scanned,
    ScanAborted,
    /// The answer to `connect`. The element is the RSN element that the driver really sent.
    Connected {
        bssid: [u8; 6],
        element: Option<Vec<u8>>,
    },
    Refused {
        status: Option<u16>,
    },
    Roamed([u8; 6]),
    Disconnected {
        by_ap: bool,
        reason: u16,
    },
}

pub struct Radio {
    requests: Netlink,
    pub events: Netlink,
    family: u16,
    interface: u32,
}

impl Radio {
    /// Fails while no Wi-Fi driver is loaded.
    pub fn open(interface: u32) -> io::Result<Self> {
        let mut requests = Netlink::open(GENERIC)?;
        let ask = Message::new(CONTROL, 0).raw(&[GET_FAMILY, 1, 0, 0]);
        let answers = requests.request(ask.attribute(2, b"nl80211\0"))?;
        let family = answers.first().and_then(|reply| {
            let all = Attributes(reply.body.get(4..)?);
            Some((all.short(1)?, groups(all.get(7)?)))
        });
        let (family, groups) = family.ok_or(io::ErrorKind::InvalidData)?;
        let events = Netlink::open(GENERIC)?;
        for group in groups {
            events.join_group(group)?;
        }
        Ok(Self {
            requests,
            events,
            family,
            interface,
        })
    }

    fn message(&self, command: u8, flags: u16) -> Message {
        Message::new(self.family, flags)
            .raw(&[command, 0, 0, 0])
            .number(attribute::IFINDEX, self.interface)
    }

    /// Requests the regulatory domain for an ISO 3166-1 alpha-2 country code (or `b"00"`).
    pub fn set_country(&mut self, alpha2: [u8; 2]) -> io::Result<()> {
        let value = [alpha2[0], alpha2[1], 0];
        let message = Message::new(self.family, 0)
            .raw(&[command::REQ_SET_REG, 0, 0, 0])
            .attribute(attribute::REG_ALPHA2, &value);
        self.requests.request(message)?;
        Ok(())
    }

    /// Also looks for a hidden network with one of these names.
    pub fn scan(&mut self, hidden: Option<&[u8]>) -> io::Result<()> {
        // The empty name asks everybody to answer.
        let mut names = list_entry(1, &[]);
        if let Some(name) = hidden {
            names.extend(list_entry(2, name));
        }
        let message = self.message(command::TRIGGER_SCAN, 0);
        let names_attribute = attribute::SCAN_SSIDS | NESTED;
        self.requests
            .request(message.attribute(names_attribute, &names))?;
        Ok(())
    }

    pub fn found(&mut self) -> io::Result<Vec<Bss>> {
        let message = self.message(command::GET_SCAN, DUMP);
        let answers = self.requests.request(message)?;
        Ok(answers.iter().filter_map(read_bss).collect())
    }

    /// Asks the driver to authenticate and associate. The answer is an event.
    pub fn connect(&mut self, bss: &Bss) -> io::Result<()> {
        let mut message = self
            .message(command::CONNECT, 0)
            .attribute(attribute::SSID, &bss.ssid)
            .attribute(attribute::MAC, &bss.bssid)
            .number(attribute::WIPHY_FREQ, bss.megahertz)
            .number(attribute::AUTH_TYPE, 0) // open: the proof is the handshake
            // The kernel disconnects if this program dies.
            .flag(attribute::SOCKET_OWNER);
        if let Some(protection) = &bss.protection {
            message = message
                .flag(attribute::PRIVACY)
                // Nothing but the handshake may pass before `authorize`.
                .flag(attribute::CONTROL_PORT)
                .attribute(attribute::IE, &protection.element())
                .number(attribute::WPA_VERSIONS, 2)
                .number(attribute::CIPHER_SUITES_PAIRWISE, CIPHER_CCMP)
                .number(attribute::CIPHER_SUITE_GROUP, protection.group)
                .number(attribute::AKM_SUITES, protection.akm.suite())
                .number(attribute::USE_MFP, protection.mfp.into());
        }
        self.requests.request(message)?;
        Ok(())
    }

    pub fn disconnect(&mut self) -> io::Result<()> {
        let message = self.message(command::DISCONNECT, 0);
        let reason = NO_SUCH_LINK.to_ne_bytes();
        self.requests
            .request(message.attribute(attribute::REASON_CODE, &reason))?;
        Ok(())
    }

    pub fn install(&mut self, key: &Key, bssid: [u8; 6]) -> io::Result<()> {
        let mut message = self
            .message(command::NEW_KEY, 0)
            .attribute(attribute::KEY_DATA, &key.bytes)
            .attribute(attribute::KEY_IDX, &[key.index])
            .number(attribute::KEY_CIPHER, key.cipher)
            .number(attribute::KEY_TYPE, key.pairwise.into());
        if key.pairwise {
            message = message.attribute(attribute::MAC, &bssid);
        } else {
            message = message.attribute(attribute::KEY_SEQ, &key.sequence);
        }
        self.requests.request(message)?;
        Ok(())
    }

    /// Lets normal traffic pass.
    pub fn authorize(&mut self, bssid: [u8; 6]) -> io::Result<()> {
        let authorized = (1u32 << 1).to_ne_bytes();
        let message = self
            .message(command::SET_STATION, 0)
            .attribute(attribute::MAC, &bssid)
            // Which flags, and their values.
            .attribute(attribute::STA_FLAGS2, &[authorized, authorized].concat());
        self.requests.request(message)?;
        Ok(())
    }

    /// The signal of the access point in dBm.
    pub fn signal(&mut self, bssid: [u8; 6]) -> Option<i8> {
        // Qualcomm's driver has something else in a list of all stations.
        let message = self
            .message(command::GET_STATION, 0)
            .attribute(attribute::MAC, &bssid);
        let answers = self.requests.request(message).ok()?;
        let all = Attributes(answers.first()?.body.get(4..)?);
        let info = Attributes(all.get(attribute::STA_INFO)?);
        Some(info.array::<1>(7)?[0].cast_signed())
    }

    /// The name of the network it is connected with.
    pub fn network(&mut self) -> Option<Vec<u8>> {
        let message = self.message(command::GET_INTERFACE, 0);
        let answers = self.requests.request(message).ok()?;
        let all = Attributes(answers.first()?.body.get(4..)?);
        Some(all.get(attribute::SSID)?.to_vec())
    }

    /// An error can mean that events were lost.
    pub fn events(&mut self) -> io::Result<Vec<Event>> {
        let events = self.events.events()?;
        let ours = events.iter().filter(|event| event.kind == self.family);
        Ok(ours
            .filter_map(|event| read_event(&event.body, self.interface))
            .collect())
    }
}

/// An attribute by itself, for lists.
fn list_entry(kind: u16, value: &[u8]) -> Vec<u8> {
    let length = u16::try_from(value.len() + 4).expect("names are short");
    let mut entry = [length.to_ne_bytes(), kind.to_ne_bytes()].concat();
    entry.extend(value);
    entry.resize(entry.len().next_multiple_of(4), 0);
    entry
}

/// The groups that tell about connections and scans.
fn groups(list: &[u8]) -> Vec<u32> {
    Attributes(list)
        .filter_map(|(_, group)| {
            let group = Attributes(group);
            let wanted = [&b"mlme\0"[..], b"scan\0"].contains(&group.get(1)?);
            wanted.then(|| group.number(2))?
        })
        .collect()
}

fn read_event(body: &[u8], interface: u32) -> Option<Event> {
    let all = Attributes(body.get(4..)?);
    if all.number(attribute::IFINDEX) != Some(interface) {
        return None;
    }
    Some(match body[0] {
        command::NEW_SCAN_RESULTS => Event::Scanned,
        command::SCAN_ABORTED => Event::ScanAborted,
        command::CONNECT => {
            let status = all.short(attribute::STATUS_CODE);
            let bssid = all.array(attribute::MAC);
            match (status, bssid) {
                (Some(0), Some(bssid)) => {
                    let sent = all.get(attribute::REQ_IE).unwrap_or(&[]);
                    let element = crate::elements::Elements(sent).find(|(id, _)| *id == RSN);
                    let whole = |(id, body): (u8, &[u8])| [&[id, body.len() as u8], body].concat();
                    let element = element.map(whole);
                    Event::Connected { bssid, element }
                }
                _ if all.has(attribute::TIMED_OUT) => Event::Refused { status: None },
                _ => Event::Refused { status },
            }
        }
        command::ROAM => Event::Roamed(all.array(attribute::MAC)?),
        command::DISCONNECT => Event::Disconnected {
            by_ap: all.has(attribute::DISCONNECTED_BY_AP),
            reason: all.short(attribute::REASON_CODE).unwrap_or(0),
        },
        _ => return None,
    })
}

fn read_bss(reply: &Reply) -> Option<Bss> {
    const PRIVACY: u16 = 1 << 4;
    let all = Attributes(reply.body.get(4..)?);
    let bss = Attributes(all.get(attribute::BSS)?);
    let signal = match (bss.number(7), bss.array::<1>(8)) {
        (Some(hundredths), _) => hundredths.cast_signed(),
        // From 0 to 100, for drivers that do not know better.
        (None, Some([percent])) => i32::from(percent.min(100)) * 50 - 10000,
        (None, None) => -10000,
    };
    let mut found = Bss {
        bssid: bss.array(1)?,
        megahertz: bss.number(2)?,
        signal,
        age_milliseconds: bss.number(10).unwrap_or(0),
        ssid: Vec::new(),
        security: Security::Unsupported,
        protection: None,
        rsn: None,
        associated: bss.number(9) == Some(1),
    };
    let private = bss.short(5).unwrap_or(0) & PRIVACY != 0;
    let elements = bss.get(6).or_else(|| bss.get(11)).unwrap_or(&[]);
    found.read(private, elements);
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn attributes(list: &[(u16, &[u8])]) -> Vec<u8> {
        let mut bytes = vec![0; 4];
        for (kind, value) in list {
            bytes.extend(list_entry(*kind, value));
        }
        bytes
    }

    #[test]
    fn events_are_read() {
        let us = 7u32.to_ne_bytes();
        let read = |command: u8, list: &[(u16, &[u8])]| {
            let mut body = attributes(&[&[(attribute::IFINDEX, &us[..])], list].concat());
            body[0] = command;
            for length in 0..body.len() {
                read_event(&body[..length], 7);
            }
            assert_eq!(read_event(&body, 8), None);
            read_event(&body, 7)
        };
        let status = |code: u16| code.to_ne_bytes();
        let connected = read(
            command::CONNECT,
            &[
                (attribute::STATUS_CODE, &status(0)),
                (attribute::MAC, &[1; 6]),
                (attribute::REQ_IE, &[0, 1, b'x', RSN, 2, 1, 0]),
            ],
        );
        let expected = Event::Connected {
            bssid: [1; 6],
            element: Some(vec![RSN, 2, 1, 0]),
        };
        assert_eq!(connected, Some(expected));
        let refused = read(command::CONNECT, &[(attribute::STATUS_CODE, &status(17))]);
        assert_eq!(refused, Some(Event::Refused { status: Some(17) }));
        let lost = read(
            command::DISCONNECT,
            &[
                (attribute::REASON_CODE, &status(15)),
                (attribute::DISCONNECTED_BY_AP, &[]),
            ],
        );
        let expected = Event::Disconnected {
            by_ap: true,
            reason: 15,
        };
        assert_eq!(lost, Some(expected));
        assert_eq!(read(command::ROAM, &[]), None);
    }

    #[test]
    fn scan_results_are_read() {
        let mut inside = attributes(&[
            (1, &[2; 6]),
            (2, &5180u32.to_ne_bytes()),
            (5, &0x10u16.to_ne_bytes()),
            (6, &[0, 2, b'h', b'i']),
            (7, &(-4200i32).to_ne_bytes()),
        ]);
        inside.drain(..4);
        let reply = |inside: &[u8]| Reply {
            kind: 0,
            sequence: 0,
            body: attributes(&[(attribute::BSS, inside)]),
        };
        let found = read_bss(&reply(&inside)).unwrap();
        assert_eq!((found.megahertz, found.signal), (5180, -4200));
        assert_eq!(
            (found.ssid, found.security),
            (b"hi".into(), Security::Unsupported)
        );
        for length in 0..inside.len() {
            read_bss(&reply(&inside[..length]));
        }
    }
}
