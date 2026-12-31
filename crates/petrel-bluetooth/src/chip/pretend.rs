// SPDX-License-Identifier: GPL-3.0-or-later
//! A pretended chip behind a pseudo-terminal, for tests. It knows what Linux's driver expects of a
//! real one, and has some faults to choose from. How the phone's chip behaves is not known from this.

use std::fs::File;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::tcgetattr;

#[derive(Debug, Clone)]
pub struct Quirks {
    /// Answers with events of its own instead of answers to the command.
    pub old: bool,
    /// Does not say anything from this command on, also after its power was off.
    pub silent_from: Option<usize>,
    pub garbled: bool,
    /// Still at the higher speed from another time.
    pub left_on: bool,
    pub ignores_speed: bool,
    pub refuses_files: bool,
    pub rom: u16,
    pub board: Option<u16>,
}

impl Default for Quirks {
    fn default() -> Self {
        Self {
            old: false,
            silent_from: None,
            garbled: false,
            left_on: false,
            ignores_speed: false,
            refuses_files: false,
            rom: 0x0200,
            board: Some(0x10c),
        }
    }
}

/// What it was told since its power was switched on.
#[derive(Debug, Clone, Default)]
pub struct Seen {
    commands: usize,
    pub patch: Vec<u8>,
    pub settings: Vec<u8>,
    pub reset: bool,
    pub unknown: usize,
}

struct Chip {
    quirks: Quirks,
    speed: u32,
    seen: Seen,
}

pub struct Pretend(Mutex<Chip>);

/// What its files begin with: the kind, and the length of the rest.
pub fn with_head(kind: u8, contents: &[u8]) -> Vec<u8> {
    let head = u32::from(kind) | u32::try_from(contents.len()).unwrap() << 8;
    [&head.to_le_bytes()[..], contents].concat()
}

pub fn entry(number: u16, value: &[u8]) -> Vec<u8> {
    let length = u16::try_from(value.len()).unwrap();
    let head = [number.to_le_bytes(), length.to_le_bytes()].concat();
    [&head[..], &[0; 8], value].concat()
}

/// Made up, with only the fields that matter.
pub fn a_patch(mode: u8, length: usize) -> Vec<u8> {
    let mut contents: Vec<_> = (0..length).map(|at| at as u8).collect();
    contents[10] = mode;
    with_head(1, &contents)
}

pub fn some_settings() -> Vec<u8> {
    let entries = [
        entry(2, &[9; 6]),
        entry(5, &[1, 2, 3, 4]),
        entry(17, &[0xc3, 0x0e, 0, 8]),
        entry(27, &[1, 0x7f]),
    ];
    with_head(2, &entries.concat())
}

const START: u32 = 115_200;

fn speed(code: u8) -> u32 {
    match code {
        0x0e => 3_000_000,
        0x11 => 3_200_000,
        _ => START,
    }
}

impl Pretend {
    /// It ends with the process.
    pub fn start(quirks: Quirks) -> (Arc<Self>, PathBuf) {
        let (chip, port, mut line) = Self::new(quirks);
        let theirs = chip.clone();
        thread::spawn(move || theirs.serve(&mut line, false));
        (chip, port)
    }

    /// The chip, the name of its port, and the chip's end of the line.
    pub fn new(quirks: Quirks) -> (Arc<Self>, PathBuf, File) {
        let line = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&line).unwrap();
        unlockpt(&line).unwrap();
        let port = ptsname(&line, Vec::new()).unwrap();
        let chip = Chip {
            speed: if quirks.left_on { 3_200_000 } else { START },
            quirks,
            seen: Seen::default(),
        };
        let port = port.into_string().unwrap().into();
        (Arc::new(Self(Mutex::new(chip))), port, line.into())
    }

    fn chip(&self) -> MutexGuard<'_, Chip> {
        self.0.lock().unwrap()
    }

    pub fn seen(&self) -> Seen {
        self.chip().seen.clone()
    }

    pub fn power(&self, on: bool) {
        // What it was told stays readable after the power is off.
        let mut chip = self.chip();
        if !on {
            chip.quirks.left_on = false;
        } else if !chip.quirks.left_on {
            chip.speed = START;
            chip.seen = Seen::default();
        }
    }

    /// Answers for ever, or until it was reset.
    pub fn serve(&self, line: &mut File, until_reset: bool) {
        let mut waiting = Vec::new();
        let mut buffer = [0; 1024];
        loop {
            let Ok(got) = line.read(&mut buffer) else {
                // Nobody has the port open.
                waiting.clear();
                thread::sleep(Duration::from_millis(1));
                continue;
            };
            waiting.extend(&buffer[..got]);
            while let [1, low, high, length, ref rest @ ..] = waiting[..]
                && rest.len() >= usize::from(length)
            {
                let contents = rest[..usize::from(length)].to_vec();
                waiting.drain(..4 + contents.len());
                let now = tcgetattr(&*line).map_or(START, |mode| mode.output_speed());
                let command = u16::from_le_bytes([low, high]);
                let answers = self.chip().told(command, &contents, now);
                let _ = line.write_all(&answers);
                if until_reset && self.chip().seen.reset {
                    return;
                }
            }
            if !matches!(waiting[..], [] | [1, ..]) {
                waiting.clear();
            }
        }
    }
}

fn answer(command: u16, contents: &[u8]) -> Vec<u8> {
    let [low, high] = command.to_le_bytes();
    let length = 3 + contents.len() as u8;
    [&[4, 0x0e, length, 1, low, high], contents].concat()
}

fn own_event(contents: &[u8]) -> Vec<u8> {
    [&[4, 0xff, contents.len() as u8], contents].concat()
}

impl Chip {
    fn told(&mut self, command: u16, contents: &[u8], now: u32) -> Vec<u8> {
        // The other side may have changed its speed before this was read.
        let changes = command == 0xfc48 && speed(contents[0]) == now;
        if now != self.speed && !changes {
            return Vec::new();
        }
        let number = self.seen.commands;
        self.seen.commands += 1;
        if self.quirks.silent_from.is_some_and(|from| number >= from) {
            return Vec::new();
        }
        if self.quirks.garbled {
            return vec![0x55; 20];
        }
        match (command, contents) {
            (0xfc00, [0x19]) => self.version(),
            (0xfc00, [0x23]) => match self.quirks.board {
                Some(board) => {
                    let [high, low] = board.to_be_bytes();
                    answer(command, &[0, 0x23, 2, high, low])
                }
                None => answer(command, &[1]),
            },
            (0xfc00, [0x1e, length, piece @ ..]) if piece.len() == usize::from(*length) => {
                self.piece(piece)
            }
            (0xfc48, [code]) => {
                if !self.quirks.ignores_speed {
                    self.speed = speed(*code);
                }
                [own_event(&[0, 0x92, 0]), answer(command, &[0])].concat()
            }
            (0xfc17, [0x14, 0]) => answer(command, &[0]),
            (0x0c03, []) => {
                self.seen.reset = true;
                // It also says that it wants to sleep, which must not disturb.
                [answer(command, &[0]), vec![0xfe]].concat()
            }
            _ => {
                self.seen.unknown += 1;
                answer(command, &[1])
            }
        }
    }

    fn version(&self) -> Vec<u8> {
        let [low, high] = self.quirks.rom.to_le_bytes();
        let version = [0x13, 0, 0, 0, 7, 0, low, high, 0, 1, 0x1e, 0x40];
        if self.quirks.old {
            let all = [&[0, 2][..], &version].concat();
            [own_event(&all), answer(0xfc00, &[0])].concat()
        } else {
            answer(0xfc00, &[&[0, 0x19, 12][..], &version].concat())
        }
    }

    fn piece(&mut self, piece: &[u8]) -> Vec<u8> {
        if self.quirks.refuses_files {
            return answer(0xfc00, &[1, 0x1e]);
        }
        let total = |file: &[u8]| {
            let length = file
                .first_chunk()
                .map(|head| u32::from_le_bytes(*head) >> 8);
            length.map_or(usize::MAX, |length| length as usize + 4)
        };
        let patched = self.seen.patch.len() == total(&self.seen.patch);
        let file = if patched {
            &mut self.seen.settings
        } else {
            &mut self.seen.patch
        };
        file.extend(piece);
        let last = file.len() == total(file);
        if !patched && matches!(self.seen.patch[14], 1 | 3) && !last {
            return Vec::new();
        }
        if self.quirks.old {
            [own_event(&[0, 4, 0]), answer(0xfc00, &[0])].concat()
        } else {
            answer(0xfc00, &[0, 0x1e])
        }
    }
}
