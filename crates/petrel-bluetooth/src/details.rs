// SPDX-License-Identifier: GPL-3.0-or-later
//! What devices say about themselves when they are found, and what kind of device that makes them.

/// What a device is, as far as it says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Keyboard,
    Mouse,
    /// Gamepads, joysticks and remote controls for games.
    Controller,
    /// Pens, remote controls and other devices for input.
    OtherInput,
    Audio,
    Phone,
    Computer,
    Watch,
    Unknown,
}

impl Kind {
    /// Its input can be used. That is all that works so far.
    pub fn is_input(self) -> bool {
        matches!(
            self,
            Self::Keyboard | Self::Mouse | Self::Controller | Self::OtherInput
        )
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Details {
    pub name: Option<String>,
    class: Option<u32>,
    appearance: Option<u16>,
    /// It has the service for input.
    input: bool,
}

/// The services for input, in Classic and in Low Energy.
const INPUT_SERVICES: [u16; 2] = [0x1124, 0x1812];

/// Names are shown, so they must not change how the rest of the screen reads.
pub fn shown(name: &[u8]) -> Option<String> {
    let name = name.split(|byte| *byte == 0).next()?;
    let name = String::from_utf8_lossy(name);
    let allowed = |c: &char| !c.is_control() && !('\u{202a}'..='\u{202e}').contains(c);
    let name: String = name.chars().filter(allowed).take(64).collect();
    let name = name.trim();
    (!name.is_empty()).then(|| name.into())
}

impl Details {
    /// Goes through the values up to the first broken one.
    pub fn read(mut bytes: &[u8]) -> Self {
        let mut details = Self::default();
        while let [length, rest @ ..] = bytes
            && let Some((entry, rest)) = rest.split_at_checked((*length).into())
        {
            if let [kind, value @ ..] = entry {
                details.add(*kind, value);
            }
            bytes = rest;
        }
        details
    }

    fn add(&mut self, kind: u8, value: &[u8]) {
        match (kind, value) {
            // Lists of services with short numbers, whole or not.
            (0x02 | 0x03, services) => {
                self.input |= services.chunks_exact(2).any(|service| {
                    INPUT_SERVICES
                        .map(u16::to_le_bytes)
                        .contains(&[service[0], service[1]])
                });
            }
            // A shortened name is better than none.
            (0x08, name) if self.name.is_none() => self.name = shown(name),
            (0x09, name) => self.name = shown(name).or(self.name.take()),
            (0x0d, [a, b, c]) => self.class = Some(u32::from_le_bytes([*a, *b, *c, 0])),
            (0x19, [a, b]) => self.appearance = Some(u16::from_le_bytes([*a, *b])),
            _ => {}
        }
    }

    /// Adds what is new. Devices do not say everything at once.
    pub fn merge(&mut self, newer: Self) {
        self.name = newer.name.or(self.name.take());
        self.class = newer.class.or(self.class);
        self.appearance = newer.appearance.or(self.appearance);
        self.input |= newer.input;
    }

    pub fn kind(&self) -> Kind {
        let class = self.class.map_or(Kind::Unknown, of_class);
        let appearance = self.appearance.map_or(Kind::Unknown, of_appearance);
        match (class, appearance) {
            (Kind::Unknown, Kind::Unknown) if self.input => Kind::OtherInput,
            (Kind::Unknown, kind) | (kind, _) => kind,
        }
    }
}

/// The class of Classic devices: 5 bits for the main kind, 6 below that for more.
fn of_class(class: u32) -> Kind {
    let (major, minor) = (class >> 8 & 0x1f, class >> 2 & 0x3f);
    match (major, minor >> 4, minor & 0xf) {
        (1, ..) => Kind::Computer,
        (2, ..) => Kind::Phone,
        (4, ..) => Kind::Audio,
        // Two bits say keyboard, pointing device or both. Both is a keyboard with a touchpad.
        (5, 1 | 3, _) => Kind::Keyboard,
        (5, 2, _) => Kind::Mouse,
        (5, _, 1 | 2) => Kind::Controller,
        (5, ..) => Kind::OtherInput,
        (7, _, 1) => Kind::Watch,
        _ => Kind::Unknown,
    }
}

/// Low Energy: 10 bits for the category, 6 for more.
fn of_appearance(appearance: u16) -> Kind {
    match (appearance >> 6, appearance & 0x3f) {
        (1, _) => Kind::Phone,
        (2, _) => Kind::Computer,
        (3, _) => Kind::Watch,
        (15, 1) => Kind::Keyboard,
        (15, 2 | 9) => Kind::Mouse, // 9 is a touchpad
        (15, 3 | 4) => Kind::Controller,
        (15, _) => Kind::OtherInput,
        (33 | 34 | 37, _) => Kind::Audio,
        _ => Kind::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(kind: u8, value: &[u8]) -> Vec<u8> {
        [&[value.len() as u8 + 1, kind], value].concat()
    }

    #[test]
    fn names_and_kinds() {
        let bytes = [
            entry(1, &[6]),
            entry(8, b"Keys"),
            entry(9, b"Keys To Go\0\0"),
            entry(0x0d, &[0x40, 0x25, 0]),
        ];
        let details = Details::read(&bytes.concat());
        assert_eq!(details.name.as_deref(), Some("Keys To Go"));
        assert_eq!(details.kind(), Kind::Keyboard);

        let kind = |kind, value: &[u8]| Details::read(&entry(kind, value)).kind();
        assert_eq!(kind(0x0d, &[0x80, 0x25, 0]), Kind::Mouse);
        assert_eq!(kind(0x0d, &[0xc0, 0x25, 0]), Kind::Keyboard);
        assert_eq!(kind(0x0d, &[0x08, 0x25, 0]), Kind::Controller);
        assert_eq!(kind(0x0d, &[0x04, 0x04, 0x24]), Kind::Audio);
        assert_eq!(kind(0x0d, &[0x0c, 0x02, 0x5a]), Kind::Phone);
        assert_eq!(kind(0x19, &[0xc2, 0x03]), Kind::Mouse);
        assert_eq!(kind(0x19, &[0xc4, 0x03]), Kind::Controller);
        assert_eq!(kind(0x03, &[0x0f, 0x18, 0x12, 0x18]), Kind::OtherInput);
        assert_eq!(kind(0x03, &[0x0f, 0x18]), Kind::Unknown);
    }

    #[test]
    fn later_news_do_not_erase_the_earlier() {
        let mut details = Details::read(&entry(9, b"Mouse"));
        details.merge(Details::read(&entry(0x19, &[0xc2, 3])));
        assert_eq!(details.name.as_deref(), Some("Mouse"));
        assert_eq!(details.kind(), Kind::Mouse);
        details.merge(Details::read(&entry(9, b"Better Mouse")));
        assert_eq!(details.name.as_deref(), Some("Better Mouse"));
    }

    #[test]
    fn names_cannot_play_tricks() {
        assert_eq!(
            shown("a\u{202e}b\nc\x1b[0m".as_bytes()),
            Some("abc[0m".into())
        );
        assert_eq!(shown(b"  \0hidden"), None);
        assert_eq!(shown(&[b'x'; 200]).unwrap().len(), 64);
        assert!(shown(&[0xff; 3]).is_some());
    }

    #[test]
    fn nonsense_ends() {
        for value in 0..=255 {
            for length in 0..40 {
                Details::read(&vec![value; length]);
            }
        }
    }
}
