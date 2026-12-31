// SPDX-License-Identifier: GPL-3.0-or-later
//! Pretended devices for input. Each has a controller of its own and uses the kernel's other half:
//! it waits, pairs and answers like a keyboard would.

use std::io;
use std::os::fd::OwnedFd;
use std::time::{Duration, Instant};

use crate::address::{Address, Kind};
use crate::mgmt::{self, Event, Manager, command};
use crate::sys::{self, Place};

const DISCOVERABLE: u16 = 0x06;
const PRIVACY: u16 = 0x2f;
const LOW_ENERGY_ONLY: u16 = 0x2a;
const APPEARANCE: u16 = 0x43;
const ADVERTISE: u16 = 0x3e;

/// What a device can do for pairing. The numbers are the kernel's.
#[derive(Clone, Copy, PartialEq)]
pub enum Ability {
    ShowsNumber = 1,
    Types = 2,
    Nothing = 3,
    /// From the time before Simple Pairing.
    OnlyPin = 0,
}

pub struct Model {
    pub name: &'static str,
    /// Of the class for Classic, all of the appearance for Low Energy.
    pub kind: u16,
    pub low_energy: bool,
    /// Changes its address all the time.
    pub private: bool,
    pub ability: Ability,
    pub descriptor: &'static [u8],
    /// Something pressed or moved, and the rest afterwards.
    pub reports: [&'static [u8]; 2],
    /// Reports have a number.
    pub number: Option<u8>,
}

pub const KEYBOARD: &[u8] = &[
    5, 1, 9, 6, 0xa1, 1, 5, 7, 0x19, 0xe0, 0x29, 0xe7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2,
    0x95, 1, 0x75, 8, 0x81, 1, 0x95, 5, 0x75, 1, 5, 8, 0x19, 1, 0x29, 5, 0x91, 2, 0x95, 1, 0x75, 3,
    0x91, 1, 0x95, 6, 0x75, 8, 0x15, 0, 0x25, 0x65, 5, 7, 0x19, 0, 0x29, 0x65, 0x81, 0, 0xc0,
];
/// The same with number 1.
pub const NUMBERED_KEYBOARD: &[u8] = &[
    5, 1, 9, 6, 0xa1, 1, 0x85, 1, 5, 7, 0x19, 0xe0, 0x29, 0xe7, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8,
    0x81, 2, 0x95, 1, 0x75, 8, 0x81, 1, 0x95, 5, 0x75, 1, 5, 8, 0x19, 1, 0x29, 5, 0x91, 2, 0x95, 1,
    0x75, 3, 0x91, 1, 0x95, 6, 0x75, 8, 0x15, 0, 0x25, 0x65, 5, 7, 0x19, 0, 0x29, 0x65, 0x81, 0,
    0xc0,
];
pub const MOUSE: &[u8] = &[
    5, 1, 9, 2, 0xa1, 1, 9, 1, 0xa1, 0, 5, 9, 0x19, 1, 0x29, 3, 0x15, 0, 0x25, 1, 0x95, 3, 0x75, 1,
    0x81, 2, 0x95, 1, 0x75, 5, 0x81, 1, 5, 1, 9, 0x30, 9, 0x31, 0x15, 0x81, 0x25, 0x7f, 0x75, 8,
    0x95, 2, 0x81, 6, 0xc0, 0xc0,
];
pub const GAMEPAD: &[u8] = &[
    5, 1, 9, 5, 0xa1, 1, 9, 0x30, 9, 0x31, 0x15, 0, 0x26, 0xff, 0, 0x75, 8, 0x95, 2, 0x81, 2, 5, 9,
    0x19, 1, 0x29, 8, 0x15, 0, 0x25, 1, 0x75, 1, 0x95, 8, 0x81, 2, 0xc0,
];

/// One attribute of a Low Energy device: its number is its place in the table, from 1.
struct Attribute {
    kind: u16,
    value: Vec<u8>,
}

pub struct Device {
    pub model: &'static Model,
    own: Address,
    manager: Manager,
    listeners: Vec<OwnedFd>,
    /// Service discovery, or attributes.
    questions: Vec<OwnedFd>,
    control: Option<OwnedFd>,
    reports: Option<OwnedFd>,
    phone: Option<Address>,
    asks: Option<(Address, bool)>,
    table: Vec<Attribute>,
    sends: bool,
    /// A call has two halves.
    calls: Option<(OwnedFd, bool, Instant)>,
}

fn list(contents: &[u8]) -> Vec<u8> {
    [
        &[0x36],
        &(contents.len() as u16).to_be_bytes()[..],
        contents,
    ]
    .concat()
}

fn attribute(number: u16, value: &[u8]) -> Vec<u8> {
    [&[9], &number.to_be_bytes()[..], value].concat()
}

impl Device {
    pub fn new(model: &'static Model, index: u16, address: [u8; 6]) -> io::Result<Self> {
        let mut manager = Manager::open(index)?;
        manager.wait_for_controller(Duration::from_secs(10))?;
        if manager.info()?.current & mgmt::POWERED != 0 {
            manager.request(command::POWERED, &[0])?;
        }
        let kind = if model.low_energy {
            Kind::Public
        } else {
            Kind::Classic
        };
        let own = Address {
            bytes: address,
            kind,
        };
        manager.request(command::NAME, &mgmt::name(model.name))?;
        manager.request(command::ABILITIES, &[model.ability as u8])?;
        manager.request(command::BONDABLE, &[1])?;
        if model.low_energy {
            manager.request(command::LOW_ENERGY, &[1])?;
            manager.request(command::CONNECTABLE, &[1])?;
            manager.request(LOW_ENERGY_ONLY, &[0])?;
            manager.request(command::SECURE_CONNECTIONS, &[1])?;
            manager.request(APPEARANCE, &model.kind.to_le_bytes())?;
            if model.private {
                manager.request(PRIVACY, &[&[1], &[0x5a; 16][..]].concat())?;
            }
        } else {
            let simple = model.ability != Ability::OnlyPin;
            manager.request(command::SIMPLE_PAIRING, &[u8::from(simple)])?;
            manager.request(command::CLASS, &[5, model.kind as u8])?;
            manager.request(command::CONNECTABLE, &[1])?;
        }
        manager.request(command::POWERED, &[1])?;
        let mut listeners = Vec::new();
        if model.low_energy {
            listeners.push(sys::listen(own, Place::Attributes)?);
        } else {
            manager.request(DISCOVERABLE, &[1, 0, 0])?;
            for port in [1, 17, 19] {
                listeners.push(sys::listen(own, Place::Port(port))?);
            }
        }
        let mut device = Self {
            model,
            own,
            manager,
            listeners,
            questions: Vec::new(),
            control: None,
            reports: None,
            phone: None,
            asks: None,
            table: table(model),
            sends: false,
            calls: None,
        };
        if model.low_energy {
            device.advertise()?;
        }
        Ok(device)
    }

    fn say(&self, what: &str) {
        println!("{}: {what}", self.model.name);
    }

    fn advertise(&mut self) -> io::Result<()> {
        // Can be connected and found, with its appearance and name.
        let mut contents = vec![1, 0x63, 0, 0, 0, 0, 0, 0, 0, 4, 0];
        contents.extend([3, 3, 0x12, 0x18]);
        self.manager.request(ADVERTISE, &contents).map(|_| ())
    }

    pub fn work(&mut self) -> io::Result<()> {
        for event in self.manager.events()? {
            self.happened(event)?;
        }
        for at in 0..self.listeners.len() {
            while let Some((socket, bytes)) = sys::accept(&self.listeners[at])? {
                let kind = self.own.kind;
                self.phone = Some(Address { bytes, kind });
                match at {
                    0 => self.questions.push(socket),
                    1 => self.control = Some(socket),
                    _ => {
                        self.reports = Some(socket);
                        self.say("connected");
                    }
                }
            }
        }
        self.call_on();
        let mut buffer = [0; 1024];
        for at in (0..self.questions.len()).rev() {
            loop {
                match rustix::io::read(&self.questions[at], &mut buffer) {
                    Ok(got) if got > 0 => {
                        let answer = if self.model.low_energy {
                            self.attributes(&buffer[..got])
                        } else {
                            Some(self.describe(&buffer[..got]))
                        };
                        if let Some(answer) = answer {
                            let _ = rustix::io::write(&self.questions[at], &answer);
                        }
                    }
                    Err(rustix::io::Errno::AGAIN) => break,
                    _ => {
                        self.questions.remove(at);
                        self.sends = false;
                        break;
                    }
                }
            }
        }
        for (socket, name) in [(&self.control, "control"), (&self.reports, "reports")] {
            if let Some(socket) = socket {
                while let Ok(got) = rustix::io::read(socket, &mut buffer)
                    && got > 0
                {
                    self.say(&format!("got {:02x?} on {name}", &buffer[..got]));
                    // A request to change something wants to hear that it was done.
                    if buffer[0] >> 4 == 5 {
                        let _ = rustix::io::write(socket, &[0]);
                    }
                }
            }
        }
        Ok(())
    }

    fn happened(&mut self, event: Event) -> io::Result<()> {
        match event {
            Event::WantsConfirmation { address, number } => {
                if let Some(number) = number {
                    self.say(&format!("shows {number:06}"));
                }
                self.manager.send(command::CONFIRM, &address.written())?;
            }
            Event::WantsPasskey(address) => {
                self.asks = Some((address, false));
                self.say("waits for a code");
            }
            Event::WantsPin { address, .. } => {
                self.asks = Some((address, true));
                self.say("waits for a code");
            }
            Event::Disconnected(..) => {
                self.say("disconnected");
                self.control = None;
                self.reports = None;
                self.calls = None;
                self.sends = false;
            }
            Event::Connected(address, _) => self.phone = Some(address),
            Event::Done {
                result: Err(status),
                command,
                ..
            } => self.say(&format!("command {command:#x}: {status}")),
            _ => {}
        }
        Ok(())
    }

    /// Somebody types a code on it.
    pub fn typed(&mut self, code: &str) -> io::Result<()> {
        let Some((address, pin)) = self.asks.take() else {
            self.say("does not wait for a code");
            return Ok(());
        };
        let who = address.written();
        if pin {
            let mut contents = [&who[..], &[code.len() as u8], code.as_bytes()].concat();
            contents.resize(24, 0);
            self.manager.send(command::PIN, &contents)
        } else {
            let number: u32 = code.parse().unwrap_or_default();
            let contents = [&who[..], &number.to_le_bytes()].concat();
            self.manager.send(command::PASSKEY, &contents)
        }
    }

    pub fn press(&mut self) {
        for report in self.model.reports {
            let sent = if self.model.low_energy {
                let place = self.table.iter().position(|entry| entry.kind == 0x2a4d);
                let handle = (place.unwrap() as u16 + 1).to_le_bytes();
                let packet = [&[0x1b], &handle[..], report].concat();
                let socket = self.questions.first().filter(|_| self.sends);
                socket.map(|socket| rustix::io::write(socket, &packet))
            } else {
                let number: Vec<u8> = self.model.number.into_iter().collect();
                let packet = [&[0xa1], &number[..], report].concat();
                let socket = self.reports.as_ref();
                socket.map(|socket| rustix::io::write(socket, &packet))
            };
            if !matches!(sent, Some(Ok(_))) {
                self.say("cannot send");
            }
        }
    }

    pub fn leave(&mut self) -> io::Result<()> {
        match self.phone {
            Some(phone) => self.manager.send(command::DISCONNECT, &phone.written()),
            None => Ok(()),
        }
    }

    pub fn forget(&mut self) -> io::Result<()> {
        match self.phone {
            Some(phone) => {
                let contents = [&phone.written()[..], &[1]].concat();
                self.manager.send(command::UNPAIR, &contents)
            }
            None => Ok(()),
        }
    }

    /// Out of reach, or back.
    pub fn away(&mut self, away: bool) -> io::Result<()> {
        self.manager
            .request(command::CONNECTABLE, &[u8::from(!away)])?;
        if !away && !self.model.low_energy {
            self.manager.request(DISCOVERABLE, &[1, 0, 0])?;
        }
        Ok(())
    }

    /// Classic: comes back by itself, first for control.
    pub fn call(&mut self) -> io::Result<()> {
        if let Some(phone) = self.phone {
            let socket = sys::connect(self.own, phone, Place::Port(17), true)?;
            self.calls = Some((socket, false, Instant::now()));
        }
        Ok(())
    }

    fn call_on(&mut self) {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
        let Some((socket, second, since)) = self.calls.take() else {
            return;
        };
        let mut fds = [PollFd::new(&socket, PollFlags::OUT)];
        let _ = poll(&mut fds, Some(&Timespec::default()));
        if fds[0].revents().is_empty() {
            if since.elapsed() < Duration::from_secs(15) {
                self.calls = Some((socket, second, since));
            } else {
                self.say("nobody answers its call");
            }
            return;
        }
        if let Err(error) = sys::failure(&socket) {
            return self.say(&format!("its call failed: {error}"));
        }
        if second {
            self.reports = Some(socket);
            return self.say("connected by itself");
        }
        self.control = Some(socket);
        let phone = self.phone.unwrap();
        match sys::connect(self.own, phone, Place::Port(19), true) {
            Ok(socket) => self.calls = Some((socket, true, since)),
            Err(error) => self.say(&format!("its call failed: {error}")),
        }
    }

    /// Answers a question for service discovery, in parts of 40 bytes.
    fn describe(&self, question: &[u8]) -> Vec<u8> {
        let service = [question[8], question[9]];
        let attributes = if service == [0x11, 0x24] {
            let text = [
                &[0x26],
                &(self.model.descriptor.len() as u16).to_be_bytes()[..],
            ]
            .concat();
            let text = [&[8, 0x22], &text[..], self.model.descriptor].concat();
            [
                attribute(0x201, &[9, 1, 0x11]),
                attribute(0x202, &[8, self.model.kind as u8]),
                attribute(0x206, &list(&list(&text))),
            ]
            .concat()
        } else {
            [
                attribute(0x201, &[9, 0x12, 0x34]),
                attribute(0x202, &[9, 0x56, 0x78]),
            ]
            .concat()
        };
        let all = list(&list(&attributes));
        let from = question.last().copied().map_or(0, |last| {
            // The answer's own mark: how many parts there were.
            if question[question.len() - 2] == 1 {
                usize::from(last) * 40
            } else {
                0
            }
        });
        let part = &all[from..all.len().min(from + 40)];
        let mut contents = (part.len() as u16).to_be_bytes().to_vec();
        contents.extend(part);
        if from + 40 < all.len() {
            contents.extend([1, (from / 40 + 1) as u8]);
        } else {
            contents.push(0);
        }
        let length = (contents.len() as u16).to_be_bytes();
        [&[7, question[1], question[2]], &length[..], &contents].concat()
    }

    fn attributes(&mut self, question: &[u8]) -> Option<Vec<u8>> {
        const ROOM: usize = 64;
        let short = |at: usize| u16::from_le_bytes([question[at], question[at + 1]]);
        let refuse = |code| {
            let handle = question.get(1..3).unwrap_or(&[0, 0]);
            Some(vec![1, question[0], handle[0], handle[1], code])
        };
        let table = &self.table;
        let place = |handle: u16| {
            usize::from(handle)
                .checked_sub(1)
                .filter(|at| *at < table.len())
        };
        let range = || usize::from(short(1)).max(1)..=usize::from(short(3)).min(table.len());
        // Where the service ends that begins here.
        let end = |handle: usize| {
            let next = (handle + 1..=table.len()).find(|next| table[next - 1].kind == 0x2800);
            next.map_or(0xffff, |next| next as u16 - 1)
        };
        match question[0] {
            2 => Some(vec![3, ROOM as u8, 0]),
            // The services of one kind.
            6 => {
                let fits = |handle: &usize| {
                    let entry = &table[handle - 1];
                    entry.kind == short(5) && entry.value == question[7..]
                };
                match range().find(fits) {
                    Some(handle) => {
                        let place = [handle as u16, end(handle)].map(u16::to_le_bytes);
                        Some([&[7], &place.concat()[..]].concat())
                    }
                    None => refuse(0x0a),
                }
            }
            // Values of one kind, two at a time.
            8 => {
                let fits = |handle: &usize| table[handle - 1].kind == short(5);
                let found: Vec<_> = range().filter(fits).take(2).collect();
                if found.is_empty() {
                    return refuse(0x0a);
                }
                let mut answer = vec![9, 2 + table[found[0] - 1].value.len() as u8];
                for handle in found {
                    answer.extend((handle as u16).to_le_bytes());
                    answer.extend(&table[handle - 1].value);
                }
                Some(answer)
            }
            4 => {
                let mut answer = vec![5, 1];
                for handle in range().take(4) {
                    answer.extend((handle as u16).to_le_bytes());
                    answer.extend(table[handle - 1].kind.to_le_bytes());
                }
                if answer.len() == 2 {
                    refuse(0x0a)
                } else {
                    Some(answer)
                }
            }
            0x0a | 0x0c => {
                let Some(at) = place(short(1)) else {
                    return refuse(1);
                };
                let from = if question[0] == 0x0c {
                    usize::from(short(3))
                } else {
                    0
                };
                let value = table[at].value.get(from..).unwrap_or_default();
                let value = &value[..value.len().min(ROOM - 1)];
                Some([&[question[0] + 1], value].concat())
            }
            0x12 | 0x52 => {
                let handle = short(1);
                let at = place(handle)?;
                let kind = table[at].kind;
                if kind == 0x2902 {
                    self.sends = question[3] == 1;
                    if self.sends {
                        self.say("connected");
                    }
                } else {
                    self.say(&format!("got {:02x?} for {kind:04x}", &question[3..]));
                    self.table[at].value = question[3..].to_vec();
                }
                (question[0] == 0x12).then(|| vec![0x13])
            }
            _ => refuse(6),
        }
    }
}

fn table(model: &Model) -> Vec<Attribute> {
    let mut table = Vec::new();
    let mut add = |kind: u16, value: &[u8]| {
        table.push(Attribute {
            kind,
            value: value.to_vec(),
        });
        table.len() as u16
    };
    let value =
        |add: &mut dyn FnMut(u16, &[u8]) -> u16, last: u16, how: u8, kind: u16, value: &[u8]| {
            let ([a, b], [c, d]) = ((last + 2).to_le_bytes(), kind.to_le_bytes());
            add(0x2803, &[how, a, b, c, d]);
            add(kind, value)
        };
    add(0x2800, &[0x00, 0x18]);
    let last = add(0x2800, &[0x0a, 0x18]);
    value(
        &mut add,
        last,
        2,
        0x2a50,
        &[2, 0x34, 0x12, 0x78, 0x56, 1, 0],
    );
    let last = add(0x2800, &[0x12, 0x18]);
    let last = value(&mut add, last, 2, 0x2a4a, &[0x11, 1, 0, 3]);
    let last = value(&mut add, last, 2, 0x2a4b, model.descriptor);
    value(&mut add, last, 0x12, 0x2a4d, &[0; 3]);
    let number = model.number.unwrap_or(0);
    add(0x2908, &[number, 1]);
    let last = add(0x2902, &[0, 0]);
    if model.ability == Ability::Types {
        value(&mut add, last, 0x0e, 0x2a4d, &[0]);
        add(0x2908, &[number, 2]);
    }
    // Something else after it, which does not belong to it.
    add(0x2800, &[0x0f, 0x18]);
    table
}
