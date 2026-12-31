// SPDX-License-Identifier: GPL-3.0-or-later
//! What access points say about themselves in information elements. All of it comes from the air, and
//! anybody can send anything.

use crate::Security;

const SSID: u8 = 0;
pub const RSN: u8 = 48;
const VENDOR: u8 = 221;

pub const CIPHER_TKIP: u32 = 0x000f_ac02;
pub const CIPHER_CCMP: u32 = 0x000f_ac04;
pub const CIPHER_BIP: u32 = 0x000f_ac06;

const MFP_REQUIRED: u16 = 1 << 6;
const MFP_CAPABLE: u16 = 1 << 7;

/// The ways to prove a password that this crate has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Akm {
    Psk,
    PskSha256,
}

impl Akm {
    pub fn suite(self) -> u32 {
        match self {
            Akm::Psk => 0x000f_ac02,
            Akm::PskSha256 => 0x000f_ac06,
        }
    }
}

/// How to protect a connection to one access point.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Protection {
    pub akm: Akm,
    pub group: u32,
    /// Management frames are protected too.
    pub mfp: bool,
}

impl Protection {
    /// The RSN element of our association request.
    pub fn element(&self) -> Vec<u8> {
        let mut body = vec![1, 0];
        body.extend(self.group.to_be_bytes());
        for suite in [CIPHER_CCMP, self.akm.suite()] {
            body.extend([1, 0]);
            body.extend(suite.to_be_bytes());
        }
        if self.mfp {
            body.extend((MFP_CAPABLE | MFP_REQUIRED).to_le_bytes());
            body.extend([0, 0]); // no PMKIDs
            body.extend(CIPHER_BIP.to_be_bytes());
        } else {
            body.extend([0, 0]);
        }
        let length = u8::try_from(body.len()).expect("it is short");
        [&[RSN, length], &body[..]].concat()
    }
}

/// An access point as a scan found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bss {
    pub bssid: [u8; 6],
    pub megahertz: u32,
    /// Hundredths of a dBm.
    pub signal: i32,
    /// How long ago it was heard.
    pub age_milliseconds: u32,
    /// Empty if it hides its name.
    pub ssid: Vec<u8>,
    pub security: Security,
    pub protection: Option<Protection>,
    /// Its whole RSN element, to compare it with the one in the handshake.
    pub rsn: Option<Vec<u8>>,
    /// We are connected with it.
    pub associated: bool,
}

impl Bss {
    /// Fills in what the elements say.
    pub fn read(&mut self, private: bool, elements: &[u8]) {
        if let Some((_, body)) = Elements(elements).find(|(id, _)| *id == SSID) {
            // Some hide it with zeros.
            if body.len() <= 32 && body.iter().any(|byte| *byte != 0) {
                self.ssid = body.to_vec();
            }
        }
        let rsn = Elements(elements).find(|(id, _)| *id == RSN);
        self.security = match rsn {
            Some((_, body)) => {
                self.rsn = Some([&[RSN, body.len() as u8], body].concat());
                self.protection = protection(body);
                match self.protection {
                    Some(_) => Security::Personal,
                    None => Security::Unsupported,
                }
            }
            // WEP or the first WPA. The latter is always marked private, too. OWE's open half
            // is a normal open network.
            None if private || Elements(elements).any(is_wpa1) => Security::Unsupported,
            None => Security::Open,
        };
    }
}

fn is_wpa1((id, body): (u8, &[u8])) -> bool {
    id == VENDOR && body.starts_with(&[0x00, 0x50, 0xf2, 1])
}

/// The elements in a frame, up to the first broken one.
pub struct Elements<'a>(pub &'a [u8]);

impl<'a> Iterator for Elements<'a> {
    type Item = (u8, &'a [u8]);

    fn next(&mut self) -> Option<Self::Item> {
        let (&[id, length], rest) = self.0.split_first_chunk()?;
        let (body, rest) = rest.split_at_checked(length.into())?;
        self.0 = rest;
        Some((id, body))
    }
}

/// Reads little-endian numbers and lists of suites.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> Option<&'a [u8]> {
        let (taken, rest) = self.0.split_at_checked(count)?;
        self.0 = rest;
        Some(taken)
    }

    fn number(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(self.take(2)?.try_into().ok()?))
    }

    fn suite(&mut self) -> Option<u32> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?))
    }

    fn suites(&mut self) -> Option<Vec<u32>> {
        let count = usize::from(self.number()?);
        let suites = self.take(count.checked_mul(4)?)?.chunks_exact(4);
        Some(
            suites
                .map(|s| u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
                .collect(),
        )
    }
}

/// Chooses from what an RSN element offers. `None` if nothing in it is supported.
pub fn protection(body: &[u8]) -> Option<Protection> {
    let mut reader = Reader(body);
    if reader.number()? != 1 {
        return None;
    }
    let group = reader.suite()?;
    let pairwise = reader.suites()?;
    let akms = reader.suites()?;
    let capabilities = reader.number().unwrap_or(0);
    let group_management = reader
        .number()
        .and_then(|count| reader.take(usize::from(count) * 16))
        .and_then(|_| reader.suite())
        .unwrap_or(CIPHER_BIP);
    if !pairwise.contains(&CIPHER_CCMP) || ![CIPHER_CCMP, CIPHER_TKIP].contains(&group) {
        return None;
    }
    let required = capabilities & MFP_REQUIRED != 0;
    let capable = capabilities & MFP_CAPABLE != 0;
    // Without need the common way is taken: it is the one that drivers and routers know best.
    let (akm, mfp) = if akms.contains(&Akm::Psk.suite()) {
        (Akm::Psk, required)
    } else if akms.contains(&Akm::PskSha256.suite()) {
        (Akm::PskSha256, capable || required)
    } else {
        return None;
    };
    let supported = !mfp || group_management == CIPHER_BIP;
    supported.then_some(Protection { akm, group, mfp })
}

/// A name that can be shown. Names are any bytes; those that are no text are written as `\xff`.
pub fn shown(ssid: &[u8]) -> String {
    let mut name = String::new();
    for part in ssid.utf8_chunks() {
        for character in part.valid().chars() {
            if character.is_control() {
                let mut buffer = [0; 4];
                for byte in character.encode_utf8(&mut buffer).bytes() {
                    name += &format!("\\x{byte:02x}");
                }
            } else {
                name.push(character);
            }
        }
        for byte in part.invalid() {
            name += &format!("\\x{byte:02x}");
        }
    }
    name
}

/// 0 to 4, from hundredths of a dBm.
pub fn bars(signal: i32) -> u8 {
    match signal / 100 {
        -55.. => 4,
        -66..-55 => 3,
        -77..-66 => 2,
        -88..-77 => 1,
        _ => 0,
    }
}

#[cfg(test)]
pub fn bss(private: bool, elements: &[u8]) -> Bss {
    let mut bss = Bss {
        bssid: [2, 0, 0, 0, 0, 1],
        megahertz: 2412,
        signal: -4000,
        age_milliseconds: 0,
        ssid: Vec::new(),
        security: Security::Unsupported,
        protection: None,
        rsn: None,
        associated: false,
    };
    bss.read(private, elements);
    bss
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rsn(group: u8, pairwise: &[u8], akms: &[u8], capabilities: u16) -> Vec<u8> {
        let mut body = vec![1, 0, 0, 0x0f, 0xac, group];
        for list in [pairwise, akms] {
            body.extend([list.len() as u8, 0]);
            for suite in list {
                body.extend([0, 0x0f, 0xac, *suite]);
            }
        }
        body.extend(capabilities.to_le_bytes());
        [&[RSN, body.len() as u8], &body[..]].concat()
    }

    #[test]
    fn security_is_recognised() {
        let personal = |elements: &[u8]| bss(true, elements).protection;
        let plain = Protection {
            akm: Akm::Psk,
            group: CIPHER_CCMP,
            mfp: false,
        };
        assert_eq!(personal(&rsn(4, &[4], &[2], 0)), Some(plain));
        // WPA2 and WPA3 together, management frame protection possible
        assert_eq!(personal(&rsn(4, &[4], &[2, 8], 0x80)), Some(plain));
        let mixed = Protection {
            group: CIPHER_TKIP,
            ..plain
        };
        assert_eq!(personal(&rsn(2, &[2, 4], &[2], 0)), Some(mixed));
        let newer = Protection {
            akm: Akm::PskSha256,
            mfp: true,
            ..plain
        };
        assert_eq!(personal(&rsn(4, &[4], &[6], 0xc0)), Some(newer));

        for unsupported in [
            rsn(4, &[4], &[8], 0xc0), // WPA3 only
            rsn(4, &[4], &[1], 0),    // enterprise
            rsn(2, &[2], &[2], 0),    // TKIP only
            rsn(4, &[], &[], 0),
            vec![RSN, 0],
            vec![RSN, 3, 1, 0, 0],
        ] {
            let found = bss(true, &unsupported);
            assert_eq!(found.security, Security::Unsupported);
        }
        assert_eq!(bss(false, &[]).security, Security::Open);
        assert_eq!(bss(true, &[]).security, Security::Unsupported); // WEP
        let wpa1 = [VENDOR, 6, 0, 0x50, 0xf2, 1, 1, 0];
        assert_eq!(bss(false, &wpa1).security, Security::Unsupported);
    }

    #[test]
    fn our_element_is_what_we_read() {
        for protection in [
            Protection {
                akm: Akm::Psk,
                group: CIPHER_CCMP,
                mfp: false,
            },
            Protection {
                akm: Akm::PskSha256,
                group: CIPHER_CCMP,
                mfp: true,
            },
        ] {
            let found = bss(true, &protection.element());
            assert_eq!(found.protection, Some(protection));
        }
    }

    #[test]
    fn names() {
        assert_eq!(bss(false, &[0, 2, b'h', b'i']).ssid, b"hi");
        assert!(bss(false, &[0, 0]).ssid.is_empty());
        assert!(bss(false, &[0, 3, 0, 0, 0]).ssid.is_empty());
        assert!(
            bss(false, &[&[0, 33][..], &[b'x'; 33]].concat())
                .ssid
                .is_empty()
        );
        assert_eq!(shown("Кафе 1".as_bytes()), "Кафе 1");
        assert_eq!(shown(b"a\xff\n\x1b[0m"), "a\\xff\\x0a\\x1b[0m");
    }

    #[test]
    fn broken_elements_do_no_harm() {
        let good = [vec![0, 2, b'h', b'i'], rsn(4, &[4], &[2, 6], 0xc0)].concat();
        for length in 0..good.len() {
            bss(true, &good[..length]);
            for value in 0..=255 {
                let mut bad = good.clone();
                bad[length] = value;
                bss(true, &bad);
            }
        }
    }

    #[test]
    fn bars_grow_with_the_signal() {
        let found: Vec<_> = [-9500, -8000, -7000, -6000, -3000, 0].map(bars).into();
        assert_eq!(found, [0, 1, 2, 3, 4, 4]);
    }
}
