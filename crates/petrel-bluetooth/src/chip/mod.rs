// SPDX-License-Identifier: GPL-3.0-or-later
//! Starts Qualcomm's Bluetooth chip on a serial port and hands it to the kernel.
//!
//! The kernel's own driver for these chips needs a description of the chip in the device tree, which
//! the phone does not have. So this does what the driver would do: it switches the chip on, asks for
//! its version, gives it its patch and its settings, and then attaches the port with plain H4.
//!
//! Safety: `/dev/btpower` gets "on" and "off" and nothing else (`sys::chip_power`). The chip gets six
//! commands: read the version, read the board's number, take a piece of a file, change the speed,
//! log nothing, reset. All of them act on its working memory, which is gone when it is switched off.
//! No command that writes fuses or other lasting memory is in this program.

mod files;
mod port;
#[cfg(test)]
mod pretend;

use std::fmt;
use std::fs::{self, OpenOptions};
use std::io;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::thread::sleep;
use std::time::{Duration, Instant};

use files::{Answers, Wanted};
use port::Port;

use crate::sys;

/// Why the chip does not run.
#[derive(Debug)]
pub enum Error {
    /// The patch or the settings are not there or not usable.
    File(String),
    Power(io::Error),
    /// The serial port: what was tried, and what came of it.
    Port(&'static str, io::Error),
    /// No answer to this.
    Silent(&'static str),
    /// There is an answer, but not one that can be read.
    Garbled(&'static str),
    /// The chip does not want to, and gives this code.
    Refused(&'static str, u8),
    /// It does not understand us at the higher speed.
    Speed,
    /// The kernel did not take the port.
    Attach(io::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::File(what) => write!(f, "{what}"),
            Self::Power(error) => write!(f, "the chip cannot be switched on: {error}"),
            Self::Port(what, error) => write!(f, "cannot {what} the serial port: {error}"),
            Self::Silent(what) => write!(f, "the chip does not answer ({what})"),
            Self::Garbled(what) => write!(f, "the chip cannot be understood ({what})"),
            Self::Refused(what, code) => write!(f, "the chip refuses ({what}, code {code:#04x})"),
            Self::Speed => write!(f, "the chip does not follow to the higher speed"),
            Self::Attach(error) => write!(f, "the kernel does not take the chip: {error}"),
        }
    }
}

/// Of the serial port. The numbers for the chip are Qualcomm's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Speed {
    /// 115,200 bits per second. Enough for keyboards and mice, but the patch takes half a minute.
    Start,
    /// 3,000,000
    Fast,
    /// 3,200,000, as in Linux for this chip.
    Faster,
}

impl Speed {
    fn bits_per_second(self) -> u32 {
        match self {
            Self::Start => 115_200,
            Self::Fast => 3_000_000,
            Self::Faster => 3_200_000,
        }
    }

    fn code(self) -> u8 {
        match self {
            Self::Start => 0,
            Self::Fast => 0x0e,
            Self::Faster => 0x11,
        }
    }
}

/// Where everything is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    /// None if the chip has its power already.
    pub power: Option<PathBuf>,
    pub port: PathBuf,
    /// The folder with the patch and the settings.
    pub files: PathBuf,
    pub speed: Speed,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            power: Some("/dev/btpower".into()),
            port: "/dev/ttyHS0".into(),
            files: "/run/dev/bt".into(),
            speed: Speed::Faster,
        }
    }
}

trait Switch: Send {
    fn set(&mut self, on: bool) -> io::Result<()>;
}

struct PowerDevice(fs::File);

impl Switch for PowerDevice {
    fn set(&mut self, on: bool) -> io::Result<()> {
        let until = Instant::now() + Duration::from_secs(5);
        loop {
            match sys::chip_power(&self.0, on) {
                // The driver is not ready yet.
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                    if Instant::now() > until {
                        return Err(error);
                    }
                    sleep(Duration::from_millis(100));
                }
                result => return result,
            }
        }
    }
}

struct NoSwitch;

impl Switch for NoSwitch {
    fn set(&mut self, _: bool) -> io::Result<()> {
        Ok(())
    }
}

/// The chip's power. It goes off when this is dropped.
struct Power(Box<dyn Switch>);

impl Power {
    fn open(path: Option<&Path>) -> Result<Self, Error> {
        let Some(path) = path else {
            return Ok(Self(Box::new(NoSwitch)));
        };
        let device = OpenOptions::new().read(true).write(true).open(path);
        Ok(Self(Box::new(PowerDevice(device.map_err(Error::Power)?))))
    }

    fn on(&mut self) -> Result<(), Error> {
        self.0.set(true).map_err(Error::Power)?;
        // The driver waits for the power to be stable; this is for the chip's own start.
        sleep(Duration::from_millis(50));
        Ok(())
    }

    fn off(&mut self) {
        if let Err(error) = self.0.set(false) {
            eprintln!("bluetooth: the chip stays on: {error}");
        }
    }
}

impl Drop for Power {
    fn drop(&mut self) {
        self.off();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Version {
    product: u32,
    patch: u16,
    rom: u16,
    chip: u32,
}

impl Version {
    fn read(bytes: &[u8]) -> Option<Self> {
        let bytes: &[u8; 12] = bytes.try_into().ok()?;
        let [a, b, c, d, e, f, g, h, i, j, k, l] = *bytes;
        Some(Self {
            product: u32::from_le_bytes([a, b, c, d]),
            patch: u16::from_le_bytes([e, f]),
            rom: u16::from_le_bytes([g, h]),
            chip: u32::from_le_bytes([i, j, k, l]),
        })
    }
}

/// Most of Qualcomm's own commands are one, with the real one in the first byte.
const VENDOR: u16 = 0xfc00;
const PIECE: u8 = 0x1e;

const ANSWER_TIME: Duration = Duration::from_secs(2);
/// After the last piece the chip checks the whole file.
const CHECK_TIME: Duration = Duration::from_secs(10);

fn version(port: &mut Port) -> Result<Version, Error> {
    const VERSION: u8 = 0x19;
    let what = "its version";
    let version = port.ask(what, VENDOR, &[VERSION], ANSWER_TIME, |event| {
        // Newer chips give an answer to the command, older ones an event of their own.
        if let Some([0, VERSION, _, version @ ..]) = event.answer(VENDOR) {
            return Version::read(version);
        }
        match (event.code, &event.data[..]) {
            (0xff, [0, 2, version @ ..]) => Version::read(version),
            _ => None,
        }
    })?;
    if version.rom == 0 || version.chip == 0 {
        return Err(Error::Garbled(what));
    }
    Ok(version)
}

/// The number of the board that the chip is on. Not all chips know it.
fn board(port: &mut Port) -> Result<u16, Error> {
    const BOARD: u8 = 0x23;
    let what = "its board";
    port.ask(what, VENDOR, &[BOARD], ANSWER_TIME, |event| {
        match event.answer(VENDOR) {
            Some([0, BOARD, _, high, low, ..]) => Some(u16::from_be_bytes([*high, *low])),
            _ => None,
        }
    })
}

fn send_file(
    port: &mut Port,
    what: &'static str,
    file: &files::File,
    answers: Answers,
) -> Result<(), Error> {
    /// As much as fits into a command.
    const LENGTH: usize = 243;
    let pieces = file.bytes.chunks(LENGTH);
    let last = pieces.len() - 1;
    for (number, piece) in pieces.enumerate() {
        let contents = [&[PIECE, piece.len() as u8], piece].concat();
        if number != last && answers == Answers::Last {
            port.send(VENDOR, &contents)?;
            continue;
        }
        let patience = if number == last {
            CHECK_TIME
        } else {
            ANSWER_TIME
        };
        let taken = port.ask(what, VENDOR, &contents, patience, |event| {
            if let Some([0, PIECE, ..]) = event.answer(VENDOR) {
                return Some(0);
            }
            match (event.code, &event.data[..]) {
                (0xff, [0, 4, result, ..]) => Some(*result),
                _ => None,
            }
        })?;
        if taken != 0 {
            return Err(Error::Refused(what, taken));
        }
    }
    // Older chips answer twice to every piece.
    port.settle()
}

/// From the first word to the last. After this the chip speaks plain HCI.
fn prepare(port: &mut Port, folder: &Path, speed: Speed, address: [u8; 6]) -> Result<(), Error> {
    const LOG: u16 = 0xfc17;
    const RESET: u16 = 0x0c03;
    let found = version(port)?;
    eprintln!(
        "bluetooth: chip {:#010x}, product {:#x}, version {:#06x}, patch {:#x}",
        found.chip, found.product, found.rom, found.patch
    );
    // Before anything is sent, so that nothing is half done if one is missing.
    let patch = files::patch(folder, files::rom(found.rom))?;
    let answers = files::answers(&patch)?;

    if speed != Speed::Start {
        port.change_speed(speed)?;
        match version(port) {
            Ok(again) if again == found => {}
            Ok(_) | Err(Error::Silent(_) | Error::Garbled(_)) => return Err(Error::Speed),
            Err(error) => return Err(error),
        }
    }

    eprintln!("bluetooth: patch {}", patch.name);
    send_file(port, "the patch", &patch, answers)?;
    let board = match board(port) {
        Ok(board) => Some(board),
        Err(Error::Refused(..) | Error::Silent(_)) => None,
        Err(error) => return Err(error),
    };
    let mut settings = files::settings(folder, &patch, board)?;
    let board = board.map_or("unknown".into(), |board| format!("{board:#x}"));
    eprintln!("bluetooth: settings {}, board {board}", settings.name);
    let wanted = Wanted {
        speed: speed.code(),
        address,
    };
    if !files::prepare(&mut settings, &wanted)? {
        eprintln!("bluetooth: the settings have no address, so the chip keeps its own");
    }
    send_file(port, "the settings", &settings, Answers::Each)?;

    let done = |command| move |event: &port::Event| event.answer(command)?.first().copied();
    // Its log would come as data of a connection that the kernel does not know.
    match port.ask("no log", LOG, &[0x14, 0], ANSWER_TIME, done(LOG)) {
        Ok(0) => {}
        Ok(code) => eprintln!("bluetooth: no-log command returned status {code:#04x}"),
        Err(error @ (Error::Refused(..) | Error::Silent(_))) => {
            eprintln!("bluetooth: {error}");
        }
        Err(error) => return Err(error),
    }
    match port.ask("a reset", RESET, &[], ANSWER_TIME, done(RESET))? {
        0 => port.settle(),
        code => Err(Error::Refused("a reset", code)),
    }
}

fn attempt(
    power: &mut Power,
    options: &Options,
    speed: Speed,
    address: [u8; 6],
) -> Result<Port, Error> {
    power.on()?;
    let mut port = Port::open(&options.port)?;
    prepare(&mut port, &options.files, speed, address)?;
    Ok(port)
}

/// Tries it twice: a chip that somebody left on, or that does not like the speed, gets a second
/// chance after its power was off.
fn prepare_twice(power: &mut Power, options: &Options, address: [u8; 6]) -> Result<Port, Error> {
    let error = match attempt(power, options, options.speed, address) {
        Ok(port) => return Ok(port),
        Err(error) => error,
    };
    let speed = match error {
        Error::Speed => Speed::Start,
        Error::Power(_) | Error::Silent(_) | Error::Garbled(_) => options.speed,
        _ => return Err(error),
    };
    eprintln!("bluetooth: {error}; once more");
    power.off();
    attempt(power, options, speed, address)
}

/// The running chip. Dropping it takes it from the kernel and switches it off.
pub struct Chip {
    port: OwnedFd,
    /// The kernel's number for it.
    pub index: u16,
    // Fields are dropped in this order, after `drop` below: first the port, then the power.
    _power: Power,
}

impl Chip {
    pub fn start(options: &Options, address: [u8; 6]) -> Result<Self, Error> {
        let mut power = Power::open(options.power.as_deref())?;
        let port = prepare_twice(&mut power, options, address)?.into_inner();
        let index = sys::attach(&port).map_err(Error::Attach)?;
        Ok(Self {
            port,
            index,
            _power: power,
        })
    }
}

impl Drop for Chip {
    fn drop(&mut self) {
        if let Err(error) = sys::detach(&self.port) {
            eprintln!("bluetooth: the kernel keeps the serial port: {error}");
        }
        // Closing the port also ends this, but then the driver complains.
        let _ = sys::keep_port_awake(&self.port, false);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::pretend::{Pretend, Quirks, a_patch, some_settings};
    use super::*;

    const OURS: [u8; 6] = [1, 2, 3, 4, 5, 0xc2];

    /// Switches the pretended chip and notes it.
    struct Noted(Arc<Mutex<Vec<bool>>>, Arc<Pretend>);

    impl Switch for Noted {
        fn set(&mut self, on: bool) -> io::Result<()> {
            self.0.lock().unwrap().push(on);
            self.1.power(on);
            Ok(())
        }
    }

    struct Outcome {
        result: Result<(), Error>,
        power: Vec<bool>,
        chip: Arc<Pretend>,
        patch: Vec<u8>,
    }

    fn run(mode: u8, speed: Speed, quirks: Quirks) -> Outcome {
        static NUMBER: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let number = NUMBER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let folder = format!("petrel-bluetooth-{}-{number}", std::process::id());
        let files = std::env::temp_dir().join(folder);
        fs::create_dir(&files).unwrap();
        let patch = a_patch(mode, 1000);
        fs::write(files.join("hmtbtfw20.tlv"), &patch).unwrap();
        fs::write(files.join("hmtnv20.bin"), some_settings()).unwrap();

        let (chip, port) = Pretend::start(quirks);
        let noted = Arc::new(Mutex::new(Vec::new()));
        let mut power = Power(Box::new(Noted(noted.clone(), chip.clone())));
        let options = Options {
            power: None,
            port,
            files: files.clone(),
            speed,
        };
        let result = prepare_twice(&mut power, &options, OURS).map(|_| ());
        drop(power);
        fs::remove_dir_all(files).unwrap();
        let power = noted.lock().unwrap().clone();
        Outcome {
            result,
            power,
            chip,
            patch,
        }
    }

    fn settings_as_sent(speed: Speed) -> Vec<u8> {
        let mut file = files::File {
            name: String::new(),
            bytes: some_settings(),
        };
        let wanted = Wanted {
            speed: speed.code(),
            address: OURS,
        };
        files::prepare(&mut file, &wanted).unwrap();
        file.bytes
    }

    fn works(mode: u8, speed: Speed, ends_at: Speed, power: &[bool], quirks: Quirks) {
        let outcome = run(mode, speed, quirks);
        outcome.result.unwrap();
        assert_eq!(outcome.power, power);
        let seen = outcome.chip.seen();
        assert!(seen.patch == outcome.patch);
        assert!(seen.settings == settings_as_sent(ends_at));
        assert!(seen.reset);
        assert_eq!(seen.unknown, 0);
    }

    #[test]
    fn a_chip_that_answers_to_everything() {
        let speed = Speed::Faster;
        works(0, speed, speed, &[true, false], Quirks::default());
    }

    #[test]
    fn a_chip_that_answers_only_at_the_end() {
        let speed = Speed::Fast;
        works(3, speed, speed, &[true, false], Quirks::default());
        works(1, speed, speed, &[true, false], Quirks::default());
    }

    #[test]
    fn a_chip_of_the_old_kind() {
        let quirks = Quirks {
            old: true,
            board: None,
            ..Quirks::default()
        };
        works(2, Speed::Start, Speed::Start, &[true, false], quirks);
    }

    #[test]
    fn a_chip_that_was_left_on() {
        let quirks = Quirks {
            left_on: true,
            ..Quirks::default()
        };
        let power = [true, false, true, false];
        works(3, Speed::Faster, Speed::Faster, &power, quirks);
    }

    #[test]
    fn a_chip_that_stays_slow() {
        let quirks = Quirks {
            ignores_speed: true,
            ..Quirks::default()
        };
        let power = [true, false, true, false];
        works(3, Speed::Faster, Speed::Start, &power, quirks);
    }

    #[test]
    fn it_is_off_after_every_failure() {
        type Expected = fn(&Error) -> bool;
        let cases: [(Quirks, Expected, usize); 5] = [
            (
                Quirks {
                    silent_from: Some(0),
                    ..Quirks::default()
                },
                |error| matches!(error, Error::Silent("its version")),
                4,
            ),
            (
                Quirks {
                    garbled: true,
                    ..Quirks::default()
                },
                |error| matches!(error, Error::Garbled("its version")),
                4,
            ),
            // Nothing is left out, so it says no to the first piece.
            (
                Quirks {
                    refuses_files: true,
                    ..Quirks::default()
                },
                |error| matches!(error, Error::Refused("the patch", 1)),
                2,
            ),
            // Version, speed, version, and then the pieces of the patch.
            (
                Quirks {
                    silent_from: Some(4),
                    ..Quirks::default()
                },
                |error| matches!(error, Error::Silent("the patch")),
                4,
            ),
            (
                Quirks {
                    rom: 0x0100,
                    ..Quirks::default()
                },
                |error| matches!(error, Error::File(_)),
                2,
            ),
        ];
        for (quirks, expected, switched) in cases {
            let outcome = run(0, Speed::Faster, quirks);
            let error = outcome.result.unwrap_err();
            assert!(expected(&error), "{error:?}");
            assert!(!error.to_string().is_empty());
            assert_eq!(outcome.power.len(), switched);
            assert_eq!(outcome.power.last(), Some(&false));
            assert!(!outcome.chip.seen().reset);
        }
    }

    #[test]
    fn without_a_port_it_goes_off_too() {
        let noted = Arc::new(Mutex::new(Vec::new()));
        let (chip, _) = Pretend::start(Quirks::default());
        let mut power = Power(Box::new(Noted(noted.clone(), chip)));
        let options = Options {
            port: "/dev/there is no such port".into(),
            ..Options::default()
        };
        let result = prepare_twice(&mut power, &options, OURS).map(|_| ());
        assert!(matches!(result, Err(Error::Port("open", _))));
        drop(power);
        assert_eq!(*noted.lock().unwrap(), [true, false]);
    }
}
