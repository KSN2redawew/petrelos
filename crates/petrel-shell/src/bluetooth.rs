// SPDX-License-Identifier: GPL-3.0-or-later
//! What the shell knows about Bluetooth, and what it asks for.

use petrel_render::Icon;

use crate::icons;
use crate::system::System;
use crate::wifi::plain;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GadgetKind {
    Keyboard,
    Mouse,
    Controller,
    /// Pens, remote controls and the like.
    OtherInput,
    Audio,
    Other,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GadgetLink {
    None,
    Connecting,
    Connected,
}

/// A device that can be reached over Bluetooth.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Gadget {
    pub id: usize,
    /// None if it has not said it.
    pub name: Option<String>,
    pub kind: GadgetKind,
    pub paired: bool,
    /// It can be connected once it is paired.
    pub usable: bool,
    pub link: GadgetLink,
    /// What went wrong last.
    pub problem: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum BluetoothPower {
    #[default]
    Off,
    Starting,
    On,
    Problem(String),
}

/// What pairing needs from the user.
#[derive(Clone, PartialEq, Eq)]
pub enum PairingAsk {
    /// Do both show this number?
    Compare(String),
    /// The number that the device shows.
    Code,
    /// The device's own PIN.
    Pin,
    /// To be typed on the device.
    Type(String),
}

/// Written by hand, so that no number ever gets into a log.
impl std::fmt::Debug for PairingAsk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Compare(_) => "Compare",
            Self::Code => "Code",
            Self::Pin => "Pin",
            Self::Type(_) => "Type",
        })
    }
}

/// What the radio says. Without one there is no sign of Bluetooth anywhere.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bluetooth {
    pub present: bool,
    pub power: BluetoothPower,
    pub scanning: bool,
    /// Paired ones first, then by strength.
    pub gadgets: Vec<Gadget>,
    /// The device that is being paired, and what there is to answer.
    pub pairing: Option<(usize, Option<PairingAsk>)>,
}

impl Bluetooth {
    /// On, or on its way there.
    pub fn is_on(&self) -> bool {
        matches!(self.power, BluetoothPower::On | BluetoothPower::Starting)
    }

    pub(crate) fn gadget(&self, id: usize) -> Option<&Gadget> {
        self.gadgets.iter().find(|gadget| gadget.id == id)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum BluetoothCommand {
    On(bool),
    Scan,
    Pair(usize),
    /// The answer to `PairingAsk::Compare`, and "no" ends any pairing.
    Agree(bool),
    Code(String),
    Connect(usize),
    Disconnect(usize),
    Forget(usize),
}

/// Written by hand, so that no code ever gets into a log.
impl std::fmt::Debug for BluetoothCommand {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::On(on) => write!(f, "On({on})"),
            Self::Scan => f.write_str("Scan"),
            Self::Pair(id) => write!(f, "Pair({id})"),
            Self::Agree(yes) => write!(f, "Agree({yes})"),
            Self::Code(_) => f.write_str("Code"),
            Self::Connect(id) => write!(f, "Connect({id})"),
            Self::Disconnect(id) => write!(f, "Disconnect({id})"),
            Self::Forget(id) => write!(f, "Forget({id})"),
        }
    }
}

/// How long it rests between two looks for devices while the page is open, in seconds.
const REST: f64 = 4.0;
/// How long what was asked for is shown before the radio has confirmed it.
const TRUST: f64 = 4.0;

/// Bluetooth as it is shown: what the radio told, and what was just asked of it.
#[derive(Default)]
pub(crate) struct Blue {
    pub state: Bluetooth,
    told: Bluetooth,
    trusted: f64,
    commands: Vec<BluetoothCommand>,
    /// One of its pages is on the screen.
    pub watched: bool,
    /// The one with new devices, so it looks for them.
    pub looks: bool,
    next_scan: f64,
}

impl Blue {
    pub fn ask(&mut self, now: f64, command: BluetoothCommand) {
        let state = &mut self.state;
        let link = |state: &mut Bluetooth, id: usize, link: GadgetLink| {
            if let Some(gadget) = state.gadgets.iter_mut().find(|gadget| gadget.id == id) {
                (gadget.link, gadget.problem) = (link, None);
            }
        };
        match &command {
            BluetoothCommand::On(true) => state.power = BluetoothPower::Starting,
            BluetoothCommand::On(false) => {
                state.power = BluetoothPower::Off;
                state.pairing = None;
            }
            BluetoothCommand::Pair(id) => state.pairing = Some((*id, None)),
            BluetoothCommand::Agree(false) => state.pairing = None,
            BluetoothCommand::Agree(true) | BluetoothCommand::Code(_) => {
                if let Some((_, ask)) = &mut state.pairing {
                    *ask = None;
                }
            }
            BluetoothCommand::Connect(id) => link(state, *id, GadgetLink::Connecting),
            BluetoothCommand::Disconnect(id) => link(state, *id, GadgetLink::None),
            BluetoothCommand::Forget(id) => state.gadgets.retain(|gadget| gadget.id != *id),
            BluetoothCommand::Scan => {}
        }
        self.trusted = now + TRUST;
        self.commands.push(command);
    }

    /// Takes over what the radio says. True if somebody can see the difference.
    pub fn tell(&mut self, now: f64, told: Bluetooth) -> bool {
        let mut new = told.clone();
        // The radio may not know yet what was just asked of it.
        if now < self.trusted && told.present {
            if told.power == self.told.power {
                new.power = self.state.power.clone();
            }
            if told.pairing == self.told.pairing {
                new.pairing.clone_from(&self.state.pairing);
            }
            if told.gadgets == self.told.gadgets {
                new.gadgets.clone_from(&self.state.gadgets);
            }
        }
        self.told = told;
        self.show(new)
    }

    fn show(&mut self, new: Bluetooth) -> bool {
        let old = std::mem::replace(&mut self.state, new);
        let new = &self.state;
        let connected = |state: &Bluetooth| connected(state).map(str::to_owned);
        (old.present, &old.power) != (new.present, &new.power)
            || connected(&old) != connected(new)
            || self.watched && old != *new
    }

    /// Goes back to what the radio said, if it never confirmed what was asked. True if that is seen.
    pub fn check(&mut self, now: f64) -> bool {
        if self.trusted == 0.0 || now < self.trusted {
            return false;
        }
        self.trusted = 0.0;
        self.show(self.told.clone())
    }

    pub fn take(&mut self, now: f64) -> Vec<BluetoothCommand> {
        let state = &self.state;
        if state.pairing.is_some() && !self.watched {
            // Nobody sees the question any more.
            self.ask(now, BluetoothCommand::Agree(false));
        } else if state.scanning {
            self.next_scan = now + REST;
        } else if self.looks
            && state.power == BluetoothPower::On
            && state.pairing.is_none()
            && now >= self.next_scan
        {
            self.next_scan = now + REST;
            self.commands.push(BluetoothCommand::Scan);
        }
        std::mem::take(&mut self.commands)
    }

    /// The next look for devices does not wait.
    pub fn hurry(&mut self) {
        self.next_scan = 0.0;
    }
}

impl System {
    pub fn ask_bluetooth(&mut self, command: BluetoothCommand) {
        self.blue.ask(self.now, command);
    }

    /// Made up, for pictures.
    pub fn pose_bluetooth(&mut self, name: &str) {
        let gadget = |id, name: &str, kind, paired, link| Gadget {
            id,
            name: Some(name.to_owned()),
            kind,
            paired,
            usable: kind != GadgetKind::Audio,
            link,
            problem: None,
        };
        use GadgetKind::{Audio, Controller, Keyboard, Mouse};
        let mut state = Bluetooth {
            present: true,
            power: BluetoothPower::On,
            scanning: true,
            gadgets: vec![
                gadget(0, "Example Keyboard", Keyboard, true, GadgetLink::Connected),
                gadget(1, "Example Mouse", Mouse, true, GadgetLink::None),
                gadget(2, "Example Gamepad", Controller, false, GadgetLink::None),
                gadget(3, "Example Earbuds", Audio, false, GadgetLink::None),
            ],
            pairing: None,
        };
        let number = || "482916".to_owned();
        match name {
            "pairing" => state.pairing = Some((2, Some(PairingAsk::Compare(number())))),
            "pairing-type" => state.pairing = Some((2, Some(PairingAsk::Type(number())))),
            "pairing-code" => state.pairing = Some((2, Some(PairingAsk::Code))),
            _ => {}
        }
        self.blue.told = state.clone();
        self.blue.state = state;
    }
}

/// The name of a device as it is shown. Anybody can call theirs anything.
pub(crate) fn name(gadget: &Gadget) -> String {
    let shown = plain(gadget.name.as_deref().unwrap_or_default());
    if !shown.is_empty() {
        return shown;
    }
    match gadget.kind {
        GadgetKind::Keyboard => "Keyboard",
        GadgetKind::Mouse => "Mouse",
        GadgetKind::Controller => "Game controller",
        GadgetKind::OtherInput => "Input device",
        GadgetKind::Audio => "Headphones or speaker",
        GadgetKind::Other => "Device without a name",
    }
    .to_owned()
}

pub(crate) fn icon(kind: GadgetKind) -> Icon {
    match kind {
        GadgetKind::Keyboard => icons::KEYBOARD,
        GadgetKind::Mouse => icons::MOUSE,
        GadgetKind::Controller => icons::GAMEPAD,
        GadgetKind::Audio => icons::HEADPHONES,
        GadgetKind::OtherInput | GadgetKind::Other => icons::BLUETOOTH,
    }
}

/// A connected device's own name.
fn connected(state: &Bluetooth) -> Option<&str> {
    let mut gadgets = state.gadgets.iter();
    let gadget = gadgets.find(|gadget| gadget.link == GadgetLink::Connected)?;
    Some(gadget.name.as_deref().unwrap_or_default())
}

/// What goes on, in a few words.
pub(crate) fn state(state: &Bluetooth) -> String {
    match &state.power {
        BluetoothPower::Off => "Off".to_owned(),
        BluetoothPower::Starting => "Starting…".to_owned(),
        BluetoothPower::Problem(_) => "Could not start".to_owned(),
        BluetoothPower::On => {
            let mut gadgets = state.gadgets.iter();
            gadgets
                .find(|gadget| gadget.link == GadgetLink::Connected)
                .map_or_else(|| "Not connected".to_owned(), name)
        }
    }
}
