// SPDX-License-Identifier: GPL-3.0-or-later
//! Bluetooth: starts the phone's chip, finds devices, pairs with them, and makes keyboards, mice and
//! game controllers work. The protocols are the kernel's; this crate only tells it what to do.
//!
//! A thread of its own does all that, so no call here waits for a device.
//!
//! Only input works. The phone has no sound output yet, so there is no use for headphones, and
//! `Device::usable` says so.
//!
//! Keys stay in memory. They are not logged and not written anywhere, so devices have to be paired
//! again after a restart of the phone.

mod address;
pub mod chip;
mod details;
mod input;
mod mgmt;
mod sys;
pub mod tool;
mod worker;

use std::fmt;
use std::io;
use std::os::fd::{AsFd, BorrowedFd, OwnedFd};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};

use rustix::event::{EventfdFlags, eventfd};
use zeroize::Zeroizing;

pub use details::Kind;

/// Stands for a device. Its address is not given out: it would follow the owner around in logs and
/// pictures of the screen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct DeviceId(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Connection {
    None,
    Connecting,
    /// Its input arrives.
    Connected,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    /// It is off, asleep or too far away.
    NoAnswer,
    /// The code was wrong, or the device said no.
    NotPaired,
    /// The device has forgotten us. Only pairing again helps, after `Forget`.
    Forgotten,
    /// It has no input, or it was not paired before.
    NotUsable,
    /// Another device is being paired.
    Busy,
    Failed(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
    pub id: DeviceId,
    /// For the program `petrel-bluetooth`, and only if it is asked for it.
    pub(crate) address: address::Address,
    /// None if it has not said it.
    pub name: Option<String>,
    pub kind: Kind,
    /// 0 to 4. None if it was not heard since the last scan.
    pub bars: Option<u8>,
    pub paired: bool,
    /// It can be connected once it is paired.
    pub usable: bool,
    pub connection: Connection,
    /// What went wrong last. A new try clears it.
    pub problem: Option<Problem>,
}

/// What pairing needs from the user.
#[derive(Clone, PartialEq, Eq)]
pub enum Ask {
    /// Do both show this number? `Yes` or `No`.
    Compare(String),
    /// Enter the number that the device shows, with up to 6 digits. `Code` or `No`.
    Passkey,
    /// An old device wants its PIN, often 0000 or in its manual. `Code` or `No`.
    Pin,
    /// To be typed on the device, and then its enter key. It needs no answer, but `No` ends it.
    Type(String),
}

/// Without the numbers: who knows them can join in.
impl fmt::Debug for Ask {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(match self {
            Self::Compare(_) => "Compare",
            Self::Passkey => "Passkey",
            Self::Pin => "Pin",
            Self::Type(_) => "Type",
        })
    }
}

/// The device that is being paired.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pairing {
    pub device: DeviceId,
    /// None while there is nothing to answer. `No` ends it then too.
    pub ask: Option<Ask>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Power {
    Off,
    /// The chip gets its program, which can take some seconds.
    Starting,
    On,
    /// Why it is not on. `On(true)` tries again.
    Problem(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    pub power: Power,
    pub scanning: bool,
    /// Paired ones first, then by strength.
    pub devices: Vec<Device>,
    pub pairing: Option<Pairing>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Answer {
    Yes,
    No,
    Code(String),
}

#[derive(Clone, PartialEq, Eq)]
pub enum Command {
    /// Off at the start. Paired devices stay paired while it is off.
    On(bool),
    /// Looks for devices for about ten seconds. Only those that are ready for it can be found.
    Scan,
    /// This is the user's yes to the device: one without a display and keys is paired without any
    /// question, and then nothing proves that it is the right one. If there is more to ask, `State::pairing` has it. Input
    /// devices are connected afterwards.
    Pair(DeviceId),
    Answer(Answer),
    /// Only for paired and usable devices. Later they also come back by themselves.
    Connect(DeviceId),
    /// It does not come back by itself until it is connected again.
    Disconnect(DeviceId),
    /// Ends the pairing.
    Forget(DeviceId),
    /// What others see. "PetrelOS" at the start.
    Name(String),
}

/// Without the code.
impl fmt::Debug for Command {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Self::On(on) => write!(f, "On({on})"),
            Self::Scan => write!(f, "Scan"),
            Self::Pair(device) => write!(f, "Pair({device:?})"),
            Self::Answer(_) => write!(f, "Answer"),
            Self::Connect(device) => write!(f, "Connect({device:?})"),
            Self::Disconnect(device) => write!(f, "Disconnect({device:?})"),
            Self::Forget(device) => write!(f, "Forget({device:?})"),
            Self::Name(name) => write!(f, "Name({name:?})"),
        }
    }
}

/// The code does not stay in memory.
impl Drop for Answer {
    fn drop(&mut self) {
        if let Self::Code(code) = self {
            zeroize::Zeroize::zeroize(code);
        }
    }
}

impl Answer {
    fn code(&self) -> Option<Zeroizing<String>> {
        match self {
            Self::Code(code) => Some(Zeroizing::new(code.clone())),
            _ => None,
        }
    }
}

/// Where the controller comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// The phone's chip. It has power only while Bluetooth is on.
    Chip(chip::Options),
    /// One that the kernel has already, by its number.
    Controller(u16),
}

impl Default for Source {
    fn default() -> Self {
        Self::Chip(chip::Options::default())
    }
}

/// What the threads and the interface have in common.
struct Shared {
    /// The state, and whether it was not fetched yet.
    state: Mutex<(State, bool)>,
    /// Readable when it was not fetched yet.
    changed: OwnedFd,
    /// Tells the thread that there is a command, or news from a device.
    wake: OwnedFd,
}

impl Shared {
    fn publish(&self, state: State) {
        let mut shared = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        if shared.0 != state {
            *shared = (state, true);
            signal(&self.changed);
        }
    }
}

fn event() -> io::Result<OwnedFd> {
    let flags = EventfdFlags::CLOEXEC | EventfdFlags::NONBLOCK;
    Ok(eventfd(0, flags)?)
}

fn signal(event: &OwnedFd) {
    // It can only fail if it is readable already.
    let _ = rustix::io::write(event, &1u64.to_ne_bytes());
}

fn clear(event: &OwnedFd) {
    // It fails if nothing was signalled.
    let _ = rustix::io::read(event, &mut [0; 8]);
}

/// It is readable (for `poll`) when `state` has something new. Dropping it disconnects everything and
/// switches the chip off.
pub struct Bluetooth {
    shared: Arc<Shared>,
    /// None only while it is dropped.
    commands: Option<Sender<Command>>,
    thread: Option<JoinHandle<()>>,
}

impl Bluetooth {
    /// Nothing happens to the chip before `Command::On`.
    pub fn start(source: Source) -> Self {
        let event = || event().expect("two descriptors are free when the program starts");
        let state = State {
            power: Power::Off,
            scanning: false,
            devices: Vec::new(),
            pairing: None,
        };
        let shared = Arc::new(Shared {
            state: Mutex::new((state, true)),
            changed: event(),
            wake: event(),
        });
        signal(&shared.changed);
        let (commands, received) = mpsc::channel();
        let theirs = shared.clone();
        let thread = thread::Builder::new()
            .name("bluetooth".into())
            .spawn(move || {
                if let Err(error) = worker::run(&theirs, &received, source) {
                    eprintln!("bluetooth: stopped: {error}");
                    theirs.publish(State {
                        power: Power::Problem(error.to_string()),
                        scanning: false,
                        devices: Vec::new(),
                        pairing: None,
                    });
                }
            })
            .inspect_err(|error| eprintln!("bluetooth: no thread: {error}"))
            .ok();
        Self {
            shared,
            commands: Some(commands),
            thread,
        }
    }

    pub fn send(&self, command: Command) {
        if let Some(commands) = &self.commands {
            // Without a listener the state says that there is a problem.
            let _ = commands.send(command);
            signal(&self.shared.wake);
        }
    }

    pub fn set_on(&self, on: bool) {
        self.send(Command::On(on));
    }

    pub fn scan(&self) {
        self.send(Command::Scan);
    }

    pub fn pair(&self, device: DeviceId) {
        self.send(Command::Pair(device));
    }

    pub fn answer(&self, answer: Answer) {
        self.send(Command::Answer(answer));
    }

    pub fn connect(&self, device: DeviceId) {
        self.send(Command::Connect(device));
    }

    pub fn disconnect(&self, device: DeviceId) {
        self.send(Command::Disconnect(device));
    }

    pub fn forget(&self, device: DeviceId) {
        self.send(Command::Forget(device));
    }

    /// Only if it changed since the last call. The first call always has one.
    pub fn state(&self) -> Option<State> {
        let mut shared = self
            .shared
            .state
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        clear(&self.shared.changed);
        std::mem::take(&mut shared.1).then(|| shared.0.clone())
    }
}

impl AsFd for Bluetooth {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.shared.changed.as_fd()
    }
}

impl Drop for Bluetooth {
    fn drop(&mut self) {
        self.commands = None;
        signal(&self.shared.wake);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_not_printed() {
        let answer = Command::Answer(Answer::Code("123456".into()));
        assert_eq!(format!("{answer:?}"), "Answer");
        assert_eq!(format!("{:?}", Ask::Type("123456".into())), "Type");
        assert_eq!(format!("{:?}", Ask::Compare("123456".into())), "Compare");
    }

    #[test]
    fn the_first_state_is_there_at_once() {
        let bluetooth = Bluetooth::start(Source::Controller(0));
        assert_eq!(bluetooth.state().map(|state| state.power), Some(Power::Off));
        // Not switched on, so it touches nothing on this machine.
        drop(bluetooth);
    }

    #[test]
    fn a_missing_chip_is_a_problem_and_no_end() {
        let bluetooth = Bluetooth::start(Source::Chip(chip::Options {
            power: Some("/dev/there is no such device".into()),
            ..chip::Options::default()
        }));
        for _ in 0..2 {
            bluetooth.set_on(true);
            while !matches!(
                bluetooth.state().map(|state| state.power),
                Some(Power::Problem(_))
            ) {
                thread::sleep(std::time::Duration::from_millis(5));
            }
        }
    }
}
