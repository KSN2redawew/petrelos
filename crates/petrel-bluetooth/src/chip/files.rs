// SPDX-License-Identifier: GPL-3.0-or-later
//! What the chip is given at every start: a patch for its program (`.tlv`) and its settings (`.bin`
//! or `.b` and a number for the board). Which file fits, and what is changed in the settings before
//! they are sent. The files themselves stay as they are.

use std::fs;
use std::ops::Range;
use std::path::Path;

use super::Error;

/// How much the chip answers while it receives a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answers {
    /// To every piece.
    Each,
    /// Only to the last one. Waiting for the others would never end.
    Last,
}

pub struct File {
    pub name: String,
    pub bytes: Vec<u8>,
}

fn short(bytes: &[u8], at: usize) -> Option<usize> {
    let bytes = bytes.get(at..)?.first_chunk()?;
    Some(u16::from_le_bytes(*bytes).into())
}

/// The kind of a block and where its contents are.
fn block(bytes: &[u8], at: usize) -> Option<(u8, Range<usize>)> {
    let head = u32::from_le_bytes(*bytes.get(at..)?.first_chunk()?);
    let start = at + 4;
    let end = start.checked_add(usize::try_from(head >> 8).ok()?)?;
    Some((head as u8, start..end))
}

const PATCH: u8 = 1;
const SETTINGS: u8 = 2;
/// Several blocks of settings.
const COLLECTION: u8 = 4;

/// How the chip answers to a patch. The patch says it itself.
pub fn answers(patch: &File) -> Result<Answers, Error> {
    let broken = || Error::File(format!("{} is not a patch for the chip", patch.name));
    let (kind, _) = block(&patch.bytes, 0).ok_or_else(broken)?;
    // Total size, size of the data, version of the format, kind of signature, and then this.
    let mode = *patch.bytes.get(14).ok_or_else(broken)?;
    if kind != PATCH || patch.bytes.len() < 32 {
        return Err(broken());
    }
    match mode {
        // 2 leaves out only the second of two answers.
        0 | 2 => Ok(Answers::Each),
        1 | 3 => Ok(Answers::Last),
        _ => Err(broken()),
    }
}

/// What the settings must say for the kernel's plain driver to work.
pub struct Wanted {
    /// The chip's number for the speed of the port.
    pub speed: u8,
    /// Our own address. The one in the file is the same in every phone.
    pub address: [u8; 6],
}

/// Changes the settings in memory. Says whether the address is ours now.
pub fn prepare(settings: &mut File, wanted: &Wanted) -> Result<bool, Error> {
    const ADDRESS: usize = 2;
    const PORT: usize = 17;
    const DEEP_SLEEP: usize = 27;
    /// Number and length of an entry, and eight bytes for other uses.
    const HEAD: usize = 12;

    let name = settings.name.clone();
    let broken = |what: &str| Error::File(format!("{name}: {what}"));
    let bytes = &mut settings.bytes;
    let mut first = block(bytes, 0);
    // Only the first block of a collection counts, as in Linux.
    if let Some((COLLECTION, all)) = &first {
        first = block(bytes, all.start);
    }
    let Some((SETTINGS, entries)) = first else {
        return Err(broken("these are no settings for the chip"));
    };
    if entries.end > bytes.len() {
        return Err(broken("the end is missing"));
    }
    let bytes = &mut bytes[entries];
    let (mut at, mut port, mut address) = (0, false, false);
    while at + HEAD <= bytes.len() {
        let entry = short(bytes, at).zip(short(bytes, at + 2));
        let (number, length) = entry.expect("the head was checked");
        let start = at + HEAD;
        let Some(value) = bytes.get_mut(start..start + length) else {
            return Err(broken("an entry is longer than the file"));
        };
        match (number, value) {
            (PORT, [sleep, speed, _, ..]) => {
                // In-band sleep: single bytes between the packets that ask the other side to wake
                // up. The kernel's H4 driver does not know them.
                *sleep &= !0x80;
                *speed = wanted.speed;
                port = true;
            }
            // A chip in deep sleep would wait for those bytes.
            (DEEP_SLEEP, [sleep, secondary, ..]) => {
                *sleep &= !1;
                *secondary = 0;
            }
            (DEEP_SLEEP, [sleep, ..]) => *sleep &= !1,
            (ADDRESS, value) if value.len() == 6 => {
                value.copy_from_slice(&wanted.address);
                address = true;
            }
            _ => {}
        }
        at = start + length;
    }
    if !port {
        return Err(broken(
            "there are no settings for the serial port, so in-band sleep cannot be switched off",
        ));
    }
    Ok(address)
}

/// `rom` is what the file names have of the chip's version: 0x0200 is written as 20.
pub fn rom(version: u16) -> u8 {
    ((version & 0xf00) >> 4 | version & 0xf) as u8
}

fn list(folder: &Path) -> Result<Vec<String>, Error> {
    let entries = fs::read_dir(folder)
        .map_err(|error| Error::File(format!("no files in {}: {error}", folder.display())))?;
    let mut names: Vec<_> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .collect();
    names.sort_unstable();
    Ok(names)
}

fn load(folder: &Path, name: &str) -> Result<File, Error> {
    let bytes = fs::read(folder.join(name))
        .map_err(|error| Error::File(format!("cannot read {name}: {error}")))?;
    Ok(File {
        name: name.into(),
        bytes,
    })
}

fn same(name: &str, other: &str) -> bool {
    name.eq_ignore_ascii_case(other)
}

/// The names for Hamilton (WCN7850) start with this in Linux.
const FAMILY: &str = "hmt";

fn patch_name(names: &[String], rom: u8) -> Result<&str, Error> {
    let end = format!("btfw{rom:02x}.tlv");
    let ours = format!("{FAMILY}{end}");
    let fitting = |name: &&String| {
        let from = name.len().checked_sub(end.len());
        from.and_then(|from| name.get(from..))
            .is_some_and(|tail| same(tail, &end))
    };
    let fitting: Vec<_> = names.iter().filter(fitting).collect();
    let best = fitting.iter().find(|name| same(name, &ours));
    match (best, &fitting[..]) {
        (Some(name), _) => Ok(name),
        (None, [name]) => Ok(name),
        (None, []) => Err(Error::File(format!(
            "there is no {ours} among the files ({})",
            some(names)
        ))),
        // Of another chip, or of a copy with another name: not for us to guess.
        (None, several) => Err(Error::File(format!(
            "there is no {ours}, and these could all be meant: {}",
            some(several)
        ))),
    }
}

fn some<N: AsRef<str>>(names: &[N]) -> String {
    let mut text: Vec<_> = names.iter().take(8).map(AsRef::as_ref).collect();
    if names.is_empty() {
        text.push("the folder is empty");
    }
    if names.len() > text.len() {
        text.push("...");
    }
    text.join(", ")
}

/// The settings that belong to a patch. `board` is what the chip says about the board it is on.
fn settings_name<'a>(names: &'a [String], patch: &str, board: Option<u16>) -> Option<&'a str> {
    // "hmtbtfw20.tlv" goes with "hmtnv20.bin", and in some families with "hmtbtnv20.bin".
    let patch = patch.to_ascii_lowercase();
    let (family, rest) = patch.split_once("btfw")?;
    let rom = rest.strip_suffix(".tlv")?;
    let stems = [format!("{family}btnv{rom}"), format!("{family}nv{rom}")];
    let find = |wanted: String| names.iter().find(|name| same(name, &wanted));

    if let Some(board) = board.filter(|board| ![0, 0xffff].contains(board)) {
        for stem in &stems {
            let written = [
                format!("{stem}.b{board:02x}"),
                format!("{stem}.b{board:04x}"),
            ];
            if let Some(name) = written.into_iter().find_map(find) {
                return Some(name);
            }
        }
    }
    let general = stems.iter().find_map(|stem| find(format!("{stem}.bin")));
    if let Some(name) = general {
        return Some(name);
    }
    // For another board. If there is only one, somebody has chosen it.
    let mut others = names.iter().filter(|name| {
        let name = name.to_ascii_lowercase();
        stems
            .iter()
            .any(|stem| name.starts_with(&format!("{stem}.b")))
    });
    others
        .next()
        .filter(|_| others.next().is_none())
        .map(|name| &name[..])
}

pub fn patch(folder: &Path, rom: u8) -> Result<File, Error> {
    load(folder, patch_name(&list(folder)?, rom)?)
}

pub fn settings(folder: &Path, patch: &File, board: Option<u16>) -> Result<File, Error> {
    let names = list(folder)?;
    match settings_name(&names, &patch.name, board) {
        Some(name) => load(folder, name),
        None => {
            let board = board.map_or("unknown".into(), |board| format!("{board:#x}"));
            Err(Error::File(format!(
                "no settings fit {} on board {board} ({})",
                patch.name,
                some(&names)
            )))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::pretend::{a_patch, entry, some_settings, with_head};
    use super::*;

    fn file(bytes: Vec<u8>) -> File {
        let name = "test".into();
        File { name, bytes }
    }

    const WANTED: Wanted = Wanted {
        speed: 0x11,
        address: [1, 2, 3, 4, 5, 6],
    };

    #[test]
    fn in_band_sleep_is_switched_off() {
        let mut settings = file(some_settings());
        assert!(prepare(&mut settings, &WANTED).unwrap());
        let entries = [
            entry(2, &WANTED.address),
            entry(5, &[1, 2, 3, 4]),
            entry(17, &[0x43, 0x11, 0, 8]),
            entry(27, &[0, 0]),
        ];
        let expected = with_head(SETTINGS, &entries.concat());
        assert!(settings.bytes == expected);

        // In a collection the first block is changed, and the second is left alone.
        let two = [some_settings(), some_settings()].concat();
        let mut settings = file(with_head(COLLECTION, &two));
        assert!(prepare(&mut settings, &WANTED).unwrap());
        let two = [expected, some_settings()].concat();
        assert!(settings.bytes == with_head(COLLECTION, &two));
    }

    #[test]
    fn hamilton_deep_sleep_clears_both_flags() {
        let raw = [
            entry(17, &[0x15, 0x11, 0x22, 0x00, 0x2e, 0x00]),
            entry(27, &[0x01, 0x01, 0x0a, 0x28, 0, 0, 0, 0xff, 0xff, 0, 0, 1]),
        ];
        let mut settings = file(with_head(SETTINGS, &raw.concat()));
        assert!(!prepare(&mut settings, &WANTED).unwrap());
        let expected = [
            entry(17, &[0x15, 0x11, 0x22, 0x00, 0x2e, 0x00]),
            entry(27, &[0x00, 0x00, 0x0a, 0x28, 0, 0, 0, 0xff, 0xff, 0, 0, 1]),
        ];
        assert!(settings.bytes == with_head(SETTINGS, &expected.concat()));

        // A one-byte tag 27 still clears bit 0 without failing.
        let short = [entry(17, &[0x15, 0x11, 0, 0]), entry(27, &[0x03])];
        let mut settings = file(with_head(SETTINGS, &short.concat()));
        assert!(!prepare(&mut settings, &WANTED).unwrap());
        let expected = [entry(17, &[0x15, 0x11, 0, 0]), entry(27, &[0x02])];
        assert!(settings.bytes == with_head(SETTINGS, &expected.concat()));
    }

    #[test]
    fn settings_without_what_matters_are_refused() {
        for bytes in [
            Vec::new(),
            vec![2, 0, 0],
            with_head(SETTINGS, &entry(2, &[0; 6])),
            with_head(SETTINGS, &entry(17, &[0; 2])),
            with_head(PATCH, &entry(17, &[0; 4])),
            with_head(COLLECTION, &[]),
        ] {
            assert!(prepare(&mut file(bytes), &WANTED).is_err());
        }
        let whole = some_settings();
        for length in 0..whole.len() {
            assert!(prepare(&mut file(whole[..length].to_vec()), &WANTED).is_err());
        }
        // An address of another length is left as it is.
        let odd = [entry(2, &[0; 5]), entry(17, &[0; 4])].concat();
        assert!(!prepare(&mut file(with_head(SETTINGS, &odd)), &WANTED).unwrap());
    }

    #[test]
    fn nonsense_does_no_harm() {
        for value in 0..=255 {
            for length in 0..64 {
                let _ = prepare(&mut file(vec![value; length]), &WANTED);
                let _ = answers(&file(vec![value; length]));
            }
        }
    }

    #[test]
    fn the_patch_says_when_the_chip_answers() {
        let mode = |mode| answers(&file(a_patch(mode, 100))).ok();
        assert_eq!(mode(0), Some(Answers::Each));
        assert_eq!(mode(1), Some(Answers::Last));
        assert_eq!(mode(2), Some(Answers::Each));
        assert_eq!(mode(3), Some(Answers::Last));
        assert_eq!(mode(4), None);
        assert!(answers(&file(some_settings())).is_err());
        assert!(answers(&file(a_patch(0, 20))).is_err());
    }

    #[test]
    fn versions_in_file_names() {
        assert_eq!(rom(0x0200), 0x20);
        assert_eq!(rom(0x0201), 0x21);
        assert_eq!(rom(0x1100), 0x10);
    }

    fn names(names: &[&str]) -> Vec<String> {
        names.iter().map(|&name| name.into()).collect()
    }

    #[test]
    fn the_right_patch_or_none() {
        let find = |list: &[&str]| patch_name(&names(list), 0x20).map(String::from).ok();
        let ours = Some("hmtbtfw20.tlv".to_owned());
        assert_eq!(find(&["hmtbtfw10.tlv", "hmtbtfw20.tlv"]), ours);
        assert_eq!(find(&["hmtbtfw20.tlv", "brhbtfw20.tlv"]), ours);
        // Another name, but no doubt about it.
        let other = Some("xyzbtfw20.tlv".to_owned());
        assert_eq!(find(&["xyzbtfw20.tlv", "xyzbtfw10.tlv", "readme"]), other);
        assert_eq!(find(&["xyzbtfw20.tlv", "brhbtfw20.tlv"]), None);
        assert_eq!(find(&["hmtbtfw10.tlv", "é20.tlv"]), None);
        assert_eq!(find(&[]), None);
    }

    #[test]
    fn settings_for_the_board_before_others() {
        let find = |list: &[&str], board| {
            settings_name(&names(list), "hmtbtfw20.tlv", board).map(String::from)
        };
        let all = ["hmtnv20.b10c", "hmtnv20.b10d", "hmtnv20.bin"];
        assert_eq!(find(&all, Some(0x10c)), Some("hmtnv20.b10c".into()));
        assert_eq!(find(&all, Some(0x10e)), Some("hmtnv20.bin".into()));
        assert_eq!(find(&all, Some(0)), Some("hmtnv20.bin".into()));
        assert_eq!(find(&all, None), Some("hmtnv20.bin".into()));
        assert_eq!(find(&all[..2], None), None);
        assert_eq!(find(&all[..1], None), Some("hmtnv20.b10c".into()));
        assert_eq!(
            find(&["hmtbtnv20.b0112"], Some(0x112)),
            Some("hmtbtnv20.b0112".into())
        );
        assert_eq!(find(&["hmtnv10.bin", "brhbtnv20.bin"], None), None);
    }
}
