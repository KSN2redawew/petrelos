// SPDX-License-Identifier: GPL-3.0-or-later
//! Pretended controllers that hear each other. They do what the kernel asks of a simple controller.
//! What the controllers do between themselves in reality (radio, and the arithmetic of pairing for
//! Classic) is left out: a number is made up here, and both sides are told.

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::time::{Duration, Instant};

pub type Bytes6 = [u8; 6];

pub enum Port {
    /// The kernel's `/dev/vhci`: each read is one packet.
    Kernel(File),
    /// A serial line, with what has arrived of the next packet.
    Line(File, Vec<u8>),
}

struct Controller {
    port: Port,
    address: Bytes6,
    random: Bytes6,
    name: Vec<u8>,
    class: Vec<u8>,
    said: Vec<u8>,
    /// Bit 0: it can be found. Bit 1: it can be connected.
    open: u8,
    simple_pairing: bool,
    low_energy: bool,
    looking: Option<Instant>,
    asked: Option<(Bytes6, Instant)>,

    advertises: bool,
    advertises_random: bool,
    advertised: Vec<u8>,
    answered: Vec<u8>,
    scans: bool,
    accepts: Vec<(u8, Bytes6)>,
    /// It can know devices behind addresses that change.
    resolves: bool,
    resolving: bool,
    known: Vec<Bytes6>,
    /// The parameters of the command.
    connects: Option<Vec<u8>>,
}

#[derive(Clone, PartialEq)]
enum Reply {
    Yes,
    Number(u32),
    Pin(Vec<u8>),
}

struct Pairing {
    /// The end that wanted it.
    first: usize,
    /// What each can show, and whether it wants to be sure.
    abilities: [Option<(u8, u8)>; 2],
    replies: [Option<Reply>; 2],
    keys: [Option<Vec<u8>>; 2],
    number: u32,
    strong: bool,
}

struct Link {
    ends: [usize; 2],
    handle: u16,
    low_energy: bool,
    accepted: bool,
    pairing: Option<Pairing>,
    long_term_key: Vec<u8>,
}

#[derive(Default)]
pub struct Air {
    controllers: Vec<Controller>,
    links: Vec<Link>,
    last: u16,
    ticked: Option<Instant>,
}

const UNKNOWN_COMMAND: u8 = 0x01;
const NO_KEY: u8 = 0x06;
const NOT_PROVEN: u8 = 0x05;

/// SSP, names in inquiries, Low Energy, extended features.
const FEATURES: [u8; 8] = [0x04, 0, 0, 0x40, 0x40, 0, 0x09, 0x80];

fn random() -> [u8; 16] {
    let mut bytes = [0; 16];
    File::open("/dev/urandom")
        .unwrap()
        .read_exact(&mut bytes)
        .unwrap();
    bytes
}

fn six(bytes: &[u8]) -> Bytes6 {
    bytes[..6].try_into().unwrap()
}

fn handle(bytes: &[u8]) -> u16 {
    u16::from_le_bytes([bytes[0], bytes[1]]) & 0xfff
}

/// How long the first packet of a line is, once that is known.
fn packet_length(bytes: &[u8]) -> Option<usize> {
    Some(match bytes {
        [1, _, _, length, ..] => 4 + usize::from(*length),
        [2, _, _, low, high, ..] => 5 + usize::from(u16::from_le_bytes([*low, *high])),
        _ => return None,
    })
}

impl Air {
    /// A new controller of the kernel, and its number there.
    pub fn add_kernel(&mut self, address: Bytes6) -> u16 {
        let mut options = OpenOptions::new();
        options
            .read(true)
            .write(true)
            .custom_flags(libc::O_NONBLOCK);
        let mut file = options.open("/dev/vhci").unwrap();
        file.write_all(&[0xff, 0]).unwrap();
        let mut answer = [0; 4];
        assert_eq!(file.read(&mut answer).unwrap(), 4);
        self.add(Port::Kernel(file), address);
        u16::from_le_bytes([answer[2], answer[3]])
    }

    pub fn add(&mut self, port: Port, address: Bytes6) -> usize {
        self.controllers.push(Controller {
            port,
            address,
            random: [0; 6],
            name: vec![0; 248],
            class: vec![0; 3],
            said: vec![0; 240],
            open: 0,
            simple_pairing: false,
            low_energy: false,
            looking: None,
            asked: None,
            advertises: false,
            advertises_random: false,
            advertised: Vec::new(),
            answered: Vec::new(),
            scans: false,
            accepts: Vec::new(),
            resolves: false,
            resolving: false,
            known: Vec::new(),
            connects: None,
        });
        self.controllers.len() - 1
    }

    /// Lets a controller know devices behind addresses that change, as newer ones can.
    pub fn resolve(&mut self, who: usize) {
        self.controllers[who].resolves = true;
    }

    /// Takes one away. Only the last one, because the others are known by their place.
    pub fn remove_last(&mut self) -> Port {
        self.reset(self.controllers.len() - 1);
        self.controllers.pop().unwrap().port
    }

    /// Does everything there is to do now. False if a serial line was closed.
    pub fn work(&mut self) -> bool {
        for who in 0..self.controllers.len() {
            loop {
                let mut buffer = [0; 4096];
                let packet = match &mut self.controllers[who].port {
                    Port::Kernel(file) => match file.read(&mut buffer) {
                        Ok(got) => buffer[..got].to_vec(),
                        Err(_) => break,
                    },
                    Port::Line(file, waiting) => {
                        if let Some(length) = packet_length(waiting).filter(|l| *l <= waiting.len())
                        {
                            waiting.drain(..length).collect()
                        } else {
                            match file.read(&mut buffer) {
                                Ok(got) => waiting.extend(&buffer[..got]),
                                Err(error) if error.raw_os_error() == Some(libc::EIO) => {
                                    return false;
                                }
                                Err(_) => break,
                            }
                            continue;
                        }
                    }
                };
                match packet[..] {
                    [1, low, high, _, ref contents @ ..] => {
                        self.command(who, u16::from_le_bytes([low, high]), contents);
                    }
                    [2, ..] => self.data(who, packet),
                    _ => {}
                }
            }
        }
        if self
            .ticked
            .is_none_or(|ticked| ticked.elapsed() > Duration::from_millis(50))
        {
            self.ticked = Some(Instant::now());
            self.tick();
        }
        true
    }

    fn send(&mut self, to: usize, packet: &[u8]) {
        let (Port::Kernel(file) | Port::Line(file, _)) = &mut self.controllers[to].port;
        let _ = file.write_all(packet);
    }

    fn event(&mut self, to: usize, code: u8, parts: &[&[u8]]) {
        let contents = parts.concat();
        let head = [4, code, contents.len() as u8];
        self.send(to, &[&head[..], &contents].concat());
    }

    /// "It is done", with the answer.
    fn complete(&mut self, to: usize, command: u16, answer: &[u8]) {
        self.event(to, 0x0e, &[&[1], &command.to_le_bytes(), answer]);
    }

    /// "I have begun."
    fn begun(&mut self, to: usize, command: u16, status: u8) {
        self.event(to, 0x0f, &[&[status, 1], &command.to_le_bytes()]);
    }

    fn at(&self, address: Bytes6) -> Option<usize> {
        self.controllers.iter().position(|c| c.address == address)
    }

    fn link(&self, who: usize, handle: u16) -> Option<usize> {
        let fits = |link: &Link| link.handle == handle && link.ends.contains(&who);
        self.links.iter().position(fits)
    }

    /// The Classic link to an address, and which end `who` is.
    fn link_to(&self, who: usize, address: Bytes6) -> Option<(usize, usize)> {
        let other = self.at(address)?;
        let at = self.links.iter().position(|link| {
            !link.low_energy && link.ends.contains(&who) && link.ends.contains(&other)
        })?;
        Some((at, usize::from(self.links[at].ends[1] == who)))
    }

    fn data(&mut self, from: usize, mut packet: Vec<u8>) {
        let number = handle(&packet[1..]);
        self.event(from, 0x13, &[&[1], &number.to_le_bytes(), &[1, 0]]);
        if let Some(at) = self.link(from, number) {
            let ends = self.links[at].ends;
            let to = if ends[0] == from { ends[1] } else { ends[0] };
            // The first part of a message has another mark on the other side.
            if packet[2] & 0x30 == 0 {
                packet[2] |= 0x20;
            }
            self.send(to, &packet);
        }
    }

    fn cut(&mut self, at: usize, by: usize, reason: u8) {
        let link = self.links.remove(at);
        for end in link.ends {
            let reason = if end == by { 0x16 } else { reason };
            self.event(end, 0x05, &[&[0], &link.handle.to_le_bytes(), &[reason]]);
        }
    }

    fn reset(&mut self, who: usize) {
        while let Some(at) = self.links.iter().position(|link| link.ends.contains(&who)) {
            let link = self.links.remove(at);
            let other = link.ends[usize::from(link.ends[0] == who)];
            self.event(other, 0x05, &[&[0], &link.handle.to_le_bytes(), &[0x08]]);
        }
        let controller = &mut self.controllers[who];
        controller.open = 0;
        controller.advertises = false;
        controller.scans = false;
        controller.looking = None;
        controller.asked = None;
        controller.connects = None;
        controller.accepts.clear();
        controller.resolving = false;
        controller.known.clear();
    }

    fn tick(&mut self) {
        for who in 0..self.controllers.len() {
            if let Some(end) = self.controllers[who].looking
                && end < Instant::now()
            {
                self.controllers[who].looking = None;
                self.event(who, 0x01, &[&[0]]);
            }
            if let Some((address, end)) = self.controllers[who].asked
                && end < Instant::now()
            {
                self.controllers[who].asked = None;
                self.event(who, 0x03, &[&[0x04, 0, 0], &address, &[1, 0]]);
            }
            if self.controllers[who].scans || self.controllers[who].connects.is_some() {
                self.listen(who);
            }
        }
    }

    /// Low Energy: hears those that advertise.
    fn listen(&mut self, who: usize) {
        for other in 0..self.controllers.len() {
            let sender = &self.controllers[other];
            if other == who || !sender.advertises {
                continue;
            }
            let mut kind = u8::from(sender.advertises_random);
            let real = if kind == 1 {
                sender.random
            } else {
                sender.address
            };
            let mut address = real;
            // In reality this takes the device's key. Here everybody is known anyway.
            let us = &self.controllers[who];
            if us.resolving && us.known.contains(&sender.address) {
                (kind, address) = (2, sender.address);
            }

            let (said, more) = (sender.advertised.clone(), sender.answered.clone());
            if self.controllers[who].scans {
                for (what, data) in [(0, said), (4, more)] {
                    let head = [2, 1, what, kind];
                    let length = [data.len() as u8];
                    let signal = [-50i8 as u8];
                    self.event(who, 0x3e, &[&head, &address, &length, &data, &signal]);
                }
            }
            let Some(wanted) = &self.controllers[who].connects else {
                continue;
            };
            let fits = if wanted[4] == 1 {
                self.controllers[who].accepts.contains(&(kind & 1, address))
            } else {
                wanted[5] & 1 == kind & 1 && wanted[6..12] == address
            };
            if fits {
                let own_kind = wanted[12] & 1;
                self.controllers[who].connects = None;
                self.controllers[other].advertises = false;
                let us = &self.controllers[who];
                let own = if own_kind == 1 { us.random } else { us.address };
                self.last += 1;
                let handle = self.last.to_le_bytes();
                self.links.push(Link {
                    ends: [who, other],
                    handle: self.last,
                    low_energy: true,
                    accepted: true,
                    pairing: None,
                    long_term_key: Vec::new(),
                });
                let numbers = [0x18, 0, 0, 0, 0x2a, 0, 0];
                if self.controllers[who].resolves {
                    let changing = if real == address { [0; 6] } else { real };
                    let begin = [&[0x0a, 0], &handle[..], &[0, kind], &address].concat();
                    self.event(who, 0x3e, &[&begin, &[0; 6], &changing, &numbers]);
                } else {
                    self.event(
                        who,
                        0x3e,
                        &[&[1, 0], &handle, &[0, kind], &address, &numbers],
                    );
                }
                self.event(
                    other,
                    0x3e,
                    &[&[1, 0], &handle, &[1, own_kind], &own, &numbers],
                );
            }
        }
    }

    /// Classic: tells a controller who is there.
    fn look(&mut self, who: usize) {
        for other in 0..self.controllers.len() {
            let found = &self.controllers[other];
            if other != who && found.open & 1 != 0 {
                let (address, class, said) =
                    (found.address, found.class.clone(), found.said.clone());
                let signal = [0, 0, -40i8 as u8];
                self.event(
                    who,
                    0x2f,
                    &[&[1], &address, &[1, 0], &class, &signal, &said],
                );
            }
        }
    }

    #[allow(clippy::too_many_lines)]
    fn command(&mut self, who: usize, command: u16, p: &[u8]) {
        let us = &mut self.controllers[who];
        let address = us.address;
        match command {
            0x0c03 => self.reset(who),
            0x0c13 => us.name = p.to_vec(),
            0x0c24 => us.class = p.to_vec(),
            0x0c52 => us.said = p[1..].to_vec(),
            0x0c1a => us.open = p[0],
            0x0c56 => us.simple_pairing = p[0] == 1,
            0x0c6d => us.low_energy = p[0] == 1,
            0x0402 => us.looking = None,
            0x2005 => us.random = six(p),
            0x2006 => us.advertises_random = p[5] & 1 == 1,
            0x2008 => us.advertised = p[1..=usize::from(p[0])].to_vec(),
            0x2009 => us.answered = p[1..=usize::from(p[0])].to_vec(),
            0x200a => us.advertises = p[0] == 1,
            0x200c => us.scans = p[0] == 1,
            0x2010 => us.accepts.clear(),
            0x2011 => us.accepts.push((p[0], six(&p[1..]))),
            0x2012 => us.accepts.retain(|entry| *entry != (p[0], six(&p[1..]))),
            0x2027 => us.known.push(six(&p[1..])),
            0x2028 => us.known.retain(|known| *known != six(&p[1..])),
            0x2029 => us.known.clear(),
            0x202d => us.resolving = p[0] == 1,
            // Nothing to do for these.
            0x202e | 0x204e | 0x0c01 | 0x0c05 | 0x0c16 | 0x0c18 | 0x0c1c | 0x0c1e | 0x0c45
            | 0x0c47 | 0x0c3a | 0x2001 | 0x200b | 0x0c33 | 0x0c31 | 0x080f => {}

            0x1001 => return self.complete(who, command, &[0, 9, 0, 0, 9, 0xff, 0xff, 0, 0]),
            0x1002 => {
                let mut commands = [0; 65];
                commands[1] = 0x20; // disconnect
                commands[1 + 20] = 0x10; // the size of a key
                // The sizes of the lists of devices, and emptying them.
                commands[1 + 26] = 0xc0;
                commands[1 + 34] = 0x60;
                return self.complete(who, command, &commands);
            }
            0x1003 => return self.complete(who, command, &[&[0], &FEATURES[..]].concat()),
            0x1004 => {
                let features = self.features(who, p[0]);
                return self.complete(who, command, &[&[0, p[0], 1], &features[..]].concat());
            }
            0x1005 => return self.complete(who, command, &[0, 0xfd, 3, 0, 8, 0, 0, 0]),
            0x1009 => return self.complete(who, command, &[&[0], &address[..]].concat()),
            0x0c14 => {
                let name = us.name.clone();
                return self.complete(who, command, &[&[0], &name[..]].concat());
            }
            0x0c23 => {
                let class = us.class.clone();
                return self.complete(who, command, &[&[0], &class[..]].concat());
            }
            0x0c25 => return self.complete(who, command, &[0, 0x60, 0]),
            0x0c38 => return self.complete(who, command, &[0, 1]),
            0x0c39 => return self.complete(who, command, &[0, 1, 0x33, 0x8b, 0x9e]),
            0x0c58 | 0x2007 => return self.complete(who, command, &[0, 0]),
            0x1408 => return self.complete(who, command, &[0, p[0], p[1], 16]),
            0x2002 => return self.complete(who, command, &[0, 0, 0, 0]),
            0x2003 => {
                let resolves = if us.resolves { 0x40 } else { 0 };
                return self.complete(who, command, &[0, resolves, 0, 0, 0, 0, 0, 0, 0]);
            }
            0x201c => return self.complete(who, command, &[0; 9]),
            0x200f | 0x202a => return self.complete(who, command, &[0, 8]),

            0x0401 => {
                us.looking = Some(Instant::now() + Duration::from_millis(1500));
                self.begun(who, command, 0);
                return self.look(who);
            }
            0x0405 => {
                self.begun(who, command, 0);
                return self.call(who, six(p));
            }
            0x0409 | 0x040a => return self.called(who, command, p),
            0x0406 => {
                let at = self.link(who, handle(p));
                self.begun(who, command, if at.is_some() { 0 } else { 2 });
                return at.map_or((), |at| self.cut(at, who, p[2]));
            }
            0x0419 => {
                self.begun(who, command, 0);
                let name = self
                    .at(six(p))
                    .map(|other| self.controllers[other].name.clone());
                let status = [if name.is_some() { 0 } else { 4 }];
                let name = name.unwrap_or_else(|| vec![0; 248]);
                return self.event(who, 0x07, &[&status, &p[..6], &name]);
            }
            0x041b | 0x041c | 0x041d | 0x2016 => return self.about_other(who, command, p),
            0x0411 => return self.prove(who, handle(p)),
            0x0413 => {
                self.begun(who, command, 0);
                if let Some(at) = self.link(who, handle(p)) {
                    self.encrypted(at);
                }
                return;
            }
            0x040b..=0x040e | 0x042b..=0x042f | 0x0434 => return self.reply(who, command, p),

            0x200d => {
                us.connects = Some(p.to_vec());
                return self.begun(who, command, 0);
            }
            0x200e => {
                let was = us.connects.take().is_some();
                self.complete(who, command, &[if was { 0 } else { 0x0c }]);
                if was {
                    if self.controllers[who].resolves {
                        self.event(who, 0x3e, &[&[0x0a, 2], &[0; 29]]);
                    } else {
                        self.event(who, 0x3e, &[&[1, 2], &[0; 17]]);
                    }
                }
                return;
            }
            0x2013 => {
                self.begun(who, command, 0);
                let numbers = [p[4], p[5], p[6], p[7], p[8], p[9]];
                if let Some(at) = self.link(who, handle(p)) {
                    for end in self.links[at].ends {
                        self.event(end, 0x3e, &[&[3, 0], &p[..2], &numbers]);
                    }
                }
                return;
            }
            0x2019 => {
                self.begun(who, command, 0);
                if let Some(at) = self.link(who, handle(p)) {
                    self.links[at].long_term_key = p[12..28].to_vec();
                    let other = self.links[at].ends[1];
                    self.event(other, 0x3e, &[&[5], &p[..12]]);
                }
                return;
            }
            0x201a | 0x201b => {
                self.complete(who, command, &[0, p[0], p[1]]);
                if let Some(at) = self.link(who, handle(p)) {
                    if command == 0x201a && self.links[at].long_term_key == p[2..18] {
                        self.encrypted(at);
                    } else {
                        let starter = self.links[at].ends[0];
                        self.event(starter, 0x08, &[&[NO_KEY], &p[..2], &[0]]);
                    }
                }
                return;
            }
            _ => {
                println!("air: command {command:#06x} is not known");
                return self.complete(who, command, &[UNKNOWN_COMMAND]);
            }
        }
        self.complete(who, command, &[0]);
    }

    fn features(&self, who: usize, page: u8) -> [u8; 8] {
        let us = &self.controllers[who];
        match page {
            0 => FEATURES,
            1 => {
                let host = u8::from(us.simple_pairing) | u8::from(us.low_energy) << 1;
                [host, 0, 0, 0, 0, 0, 0, 0]
            }
            _ => [0; 8],
        }
    }

    fn about_other(&mut self, who: usize, command: u16, p: &[u8]) {
        let Some(at) = self.link(who, handle(p)) else {
            return self.begun(who, command, 2);
        };
        self.begun(who, command, 0);
        let ends = self.links[at].ends;
        let other = if ends[0] == who { ends[1] } else { ends[0] };
        let link = &p[..2];
        match command {
            0x041b => self.event(who, 0x0b, &[&[0], link, &FEATURES]),
            0x041c => {
                let features = self.features(other, p[2]);
                self.event(who, 0x23, &[&[0], link, &[p[2], 1], &features]);
            }
            0x041d => self.event(who, 0x0c, &[&[0], link, &[9, 0xff, 0xff, 0, 0]]),
            _ => self.event(who, 0x3e, &[&[4, 0], link, &[0; 8]]),
        }
    }

    fn call(&mut self, who: usize, to: Bytes6) {
        let open = |other: &usize| self.controllers[*other].open & 2 != 0;
        let Some(other) = self.at(to).filter(open) else {
            // Nobody answers.
            self.controllers[who].asked = Some((to, Instant::now() + Duration::from_secs(1)));
            return;
        };
        self.last += 1;
        self.links.push(Link {
            ends: [who, other],
            handle: self.last,
            low_energy: false,
            accepted: false,
            pairing: None,
            long_term_key: Vec::new(),
        });
        let (address, class) = (
            self.controllers[who].address,
            self.controllers[who].class.clone(),
        );
        self.event(other, 0x04, &[&address, &class, &[1]]);
    }

    fn called(&mut self, who: usize, command: u16, p: &[u8]) {
        let link = self
            .link_to(who, six(p))
            .filter(|(at, _)| !self.links[*at].accepted);
        self.begun(who, command, if link.is_some() { 0 } else { 2 });
        let Some((at, _)) = link else {
            return;
        };
        let (ends, handle) = (self.links[at].ends, self.links[at].handle.to_le_bytes());
        let addresses = ends.map(|end| self.controllers[end].address);
        if command == 0x0409 {
            self.links[at].accepted = true;
            self.event(ends[0], 0x03, &[&[0], &handle, &addresses[1], &[1, 0]]);
            self.event(ends[1], 0x03, &[&[0], &handle, &addresses[0], &[1, 0]]);
        } else {
            self.links.remove(at);
            self.event(ends[0], 0x03, &[&[p[6], 0, 0], &addresses[1], &[1, 0]]);
            self.event(ends[1], 0x03, &[&[p[6], 0, 0], &addresses[0], &[1, 0]]);
        }
    }

    fn encrypted(&mut self, at: usize) {
        let handle = self.links[at].handle.to_le_bytes();
        for end in self.links[at].ends {
            self.event(end, 0x08, &[&[0], &handle, &[1]]);
        }
    }

    /// One side wants the other to prove who it is.
    fn prove(&mut self, who: usize, number: u16) {
        let Some(at) = self.link(who, number) else {
            return self.begun(who, 0x0411, 2);
        };
        self.begun(who, 0x0411, 0);
        let first = usize::from(self.links[at].ends[1] == who);
        self.links[at].pairing = Some(Pairing {
            first,
            abilities: [None; 2],
            replies: [None, None],
            keys: [None, None],
            number: u32::from_le_bytes(random()[..4].try_into().unwrap()) % 1_000_000,
            strong: false,
        });
        self.ask(at, first, 0x17);
    }

    /// Asks one end something about the other.
    fn ask(&mut self, at: usize, end: usize, code: u8) {
        let ends = self.links[at].ends;
        let address = self.controllers[ends[1 - end]].address;
        self.event(ends[end], code, &[&address]);
    }

    fn reply(&mut self, who: usize, command: u16, p: &[u8]) {
        self.complete(who, command, &[&[0], &p[..6]].concat());
        let Some((at, end)) = self.link_to(who, six(p)) else {
            return;
        };
        let ends = self.links[at].ends;
        let simple = ends.iter().all(|end| self.controllers[*end].simple_pairing);
        let address = self.controllers[who].address;
        let Some(pairing) = &mut self.links[at].pairing else {
            return;
        };
        let first = pairing.first;
        match command {
            0x040b => {
                pairing.keys[end] = Some(p[6..22].to_vec());
                if end == first {
                    self.ask(at, 1 - end, 0x17);
                } else {
                    let same = pairing.keys[0] == pairing.keys[1];
                    self.proven(at, if same { 0 } else { NOT_PROVEN });
                }
            }
            0x040c if end != first => self.proven(at, NO_KEY),
            0x040c => self.ask(at, end, if simple { 0x31 } else { 0x16 }),
            0x040d => {
                pairing.replies[end] = Some(Reply::Pin(p[7..][..usize::from(p[6])].to_vec()));
                if end == first {
                    self.ask(at, 1 - end, 0x16);
                } else {
                    let same = pairing.replies[0] == pairing.replies[1];
                    self.paired(at, same);
                }
            }
            0x042b => {
                pairing.abilities[end] = Some((p[6], p[8]));
                let other = ends[1 - end];
                self.event(other, 0x32, &[&address, &p[6..9]]);
                if end == first {
                    self.ask(at, 1 - end, 0x31);
                } else {
                    self.compare(at);
                }
            }
            0x042c => self.replied(at, end, Reply::Yes),
            0x042e => {
                let number = u32::from_le_bytes(p[6..10].try_into().unwrap());
                self.replied(at, end, Reply::Number(number));
            }
            _ => self.paired(at, false),
        }
    }

    /// Both have said what they can do.
    fn compare(&mut self, at: usize) {
        const TYPES_ONLY: u8 = 2;
        const NOTHING: u8 = 3;
        let ends = self.links[at].ends;
        let pairing = self.links[at].pairing.as_mut().unwrap();
        let abilities = pairing.abilities.map(Option::unwrap);
        let sure = abilities.iter().any(|(_, wants)| wants & 1 != 0);
        let can = abilities.map(|(can, _)| can);
        pairing.strong = sure && !can.contains(&NOTHING);
        let number = pairing.number;
        if sure && !can.contains(&NOTHING) && can.contains(&TYPES_ONLY) {
            for end in 0..2 {
                if can[end] == TYPES_ONLY {
                    self.ask(at, end, 0x34);
                } else {
                    // Who shows the number has nothing to answer.
                    self.links[at].pairing.as_mut().unwrap().replies[end] =
                        Some(Reply::Number(number));
                    let address = self.controllers[ends[1 - end]].address;
                    self.event(ends[end], 0x3b, &[&address, &number.to_le_bytes()]);
                }
            }
        } else {
            for end in 0..2 {
                let address = self.controllers[ends[1 - end]].address;
                self.event(ends[end], 0x33, &[&address, &number.to_le_bytes()]);
            }
        }
    }

    fn replied(&mut self, at: usize, end: usize, reply: Reply) {
        let pairing = self.links[at].pairing.as_mut().unwrap();
        pairing.replies[end] = Some(reply);
        if let [Some(a), Some(b)] = &pairing.replies {
            let same = a == b;
            self.paired(at, same);
        }
    }

    fn paired(&mut self, at: usize, same: bool) {
        let ends = self.links[at].ends;
        let pairing = self.links[at].pairing.as_ref().unwrap();
        let simple = pairing.abilities[pairing.first].is_some();
        let kind = match (simple, pairing.strong) {
            (false, _) => 0,
            (true, false) => 4,
            (true, true) => 5,
        };
        let key = random();
        let status = if same { 0 } else { NOT_PROVEN };
        for end in 0..2 {
            let address = self.controllers[ends[1 - end]].address;
            if simple {
                self.event(ends[end], 0x36, &[&[status], &address]);
            }
            if same {
                self.event(ends[end], 0x18, &[&address, &key, &[kind]]);
            }
        }
        self.proven(at, status);
    }

    fn proven(&mut self, at: usize, status: u8) {
        let link = &mut self.links[at];
        if let Some(pairing) = link.pairing.take() {
            let (to, handle) = (link.ends[pairing.first], link.handle.to_le_bytes());
            self.event(to, 0x06, &[&[status], &handle]);
        }
    }
}
