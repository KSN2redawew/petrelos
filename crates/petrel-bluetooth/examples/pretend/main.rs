// SPDX-License-Identifier: GPL-3.0-or-later
//! Pretended Bluetooth devices, for `tools/bluetooth-test.sh`.
//!
//! ONLY FOR A VIRTUAL MACHINE: it makes controllers with the kernel's `hci_vhci`. The first one is for
//! the program that is tested. With `chip` it is a pretended chip on a serial line instead,
//! whose name is written to standard output, and the kernel's part of it is made by the program.
//! `files FOLDER` writes the files that such a chip wants.
//!
//! Commands come from standard input: `type NAME CODE`, `press NAME`, `leave NAME`, `call NAME`,
//! `away NAME`, `back NAME`, `forget NAME`, `light NAME`.

#[allow(dead_code)]
#[path = "../../src/address.rs"]
mod address;
mod air;
#[allow(dead_code)]
#[path = "../../src/chip/pretend.rs"]
mod chip;
mod device;
#[allow(dead_code)]
#[path = "../../src/mgmt.rs"]
mod mgmt;
#[allow(dead_code)]
#[path = "../../src/sys.rs"]
mod sys;
mod watch;

use std::fs::File;
use std::io::{self, BufRead};
use std::sync::mpsc::{self, Receiver, Sender, TryRecvError};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use air::{Air, Port};
use chip::{Pretend, Quirks};
use device::{Ability, Device, GAMEPAD, KEYBOARD, MOUSE, Model, NUMBERED_KEYBOARD};

const A_KEY: [&[u8]; 2] = [&[0, 0, 4, 0, 0, 0, 0, 0], &[0; 8]];

const MODELS: &[Model] = &[
    Model {
        name: "Keyboard",
        kind: 0x40,
        low_energy: false,
        private: false,
        ability: Ability::Types,
        descriptor: NUMBERED_KEYBOARD,
        reports: A_KEY,
        number: Some(1),
    },
    Model {
        name: "Mouse",
        kind: 0x80,
        low_energy: false,
        private: false,
        ability: Ability::Nothing,
        descriptor: MOUSE,
        reports: [&[1, 5, 0xfb], &[0; 3]],
        number: None,
    },
    Model {
        name: "Old",
        kind: 0x40,
        low_energy: false,
        private: false,
        ability: Ability::OnlyPin,
        descriptor: KEYBOARD,
        reports: A_KEY,
        number: None,
    },
    Model {
        name: "Gamepad",
        kind: 0x08,
        low_energy: false,
        private: false,
        ability: Ability::ShowsNumber,
        descriptor: GAMEPAD,
        reports: [&[200, 100, 1], &[128, 128, 0]],
        number: None,
    },
    Model {
        name: "LowMouse",
        kind: 0x03c2,
        low_energy: true,
        private: true,
        ability: Ability::Nothing,
        descriptor: MOUSE,
        reports: [&[1, 5, 0xfb], &[0; 3]],
        number: None,
    },
    Model {
        name: "LowKeys",
        kind: 0x03c1,
        low_energy: true,
        private: false,
        ability: Ability::Types,
        descriptor: NUMBERED_KEYBOARD,
        reports: A_KEY,
        number: Some(1),
    },
];

fn write_files(folder: &str) -> io::Result<()> {
    std::fs::write(format!("{folder}/brhbtfw20.tlv"), chip::a_patch(3, 5000))?;
    std::fs::write(format!("{folder}/brhbtnv20.bin"), chip::some_settings())
}

/// Made-up addresses, the last byte first.
fn address(number: usize) -> [u8; 6] {
    [number as u8, 0, 0, 1, 0xaa, 0]
}

/// The address that the chip was given with its settings.
fn given_address(settings: &[u8]) -> [u8; 6] {
    let mut at = 4;
    while let Some(entry) = settings.get(at..at + 12) {
        let short = |at: usize| usize::from(u16::from_le_bytes([entry[at], entry[at + 1]]));
        if short(0) == 2 {
            return settings[at + 12..at + 18].try_into().unwrap();
        }
        at += 12 + short(2);
    }
    panic!("the chip was not given an address");
}

/// Starts the chip over and over, whenever its line was closed.
fn chip_line(chip: &Arc<Pretend>, ready: &Sender<File>, closed: &Receiver<File>, first: File) {
    let mut line = first;
    loop {
        chip.power(true);
        chip.serve(&mut line, true);
        println!("chip: started");
        // The chip waits for each byte, the air does not.
        rustix::io::ioctl_fionbio(&line, true).unwrap();
        ready.send(line).unwrap();
        line = closed.recv().unwrap();
        rustix::io::ioctl_fionbio(&line, false).unwrap();
        println!("chip: closed");
        chip.power(false);
    }
}

fn main() -> io::Result<()> {
    let mut arguments = std::env::args().skip(1);
    let with_chip = match arguments.next().as_deref() {
        Some("chip") => true,
        Some("files") => return write_files(&arguments.next().unwrap_or_default()),
        _ => false,
    };
    let mut air = Air::default();
    if !with_chip {
        air.add_kernel(address(0));
        air.resolve(0);
    }
    let indexes: Vec<u16> = (1..=MODELS.len())
        .map(|n| air.add_kernel(address(n)))
        .collect();

    // The devices wait for the kernel, which waits for the controllers.
    let (tell, told) = mpsc::channel::<(String, String, String)>();
    let light = Arc::new(Mutex::new(Vec::new()));
    let lights = light.clone();
    thread::spawn(move || {
        let mut devices = Vec::new();
        for (at, (model, index)) in MODELS.iter().zip(indexes).enumerate() {
            devices.push(Device::new(model, index, address(at + 1)).unwrap());
        }
        println!("ready");
        loop {
            for device in &mut devices {
                if let Err(error) = device.work() {
                    println!("{}: {error}", device.model.name);
                }
            }
            match told.try_recv() {
                Ok((word, name, code)) => {
                    let Some(device) = devices.iter_mut().find(|d| d.model.name == name) else {
                        println!("no device {name}");
                        continue;
                    };
                    let done = match &word[..] {
                        "type" => device.typed(&code),
                        "press" => {
                            device.press();
                            Ok(())
                        }
                        "leave" => device.leave(),
                        "call" => device.call(),
                        "away" => device.away(true),
                        "back" => device.away(false),
                        "forget" => device.forget(),
                        "light" => {
                            lights.lock().unwrap().push(name);
                            Ok(())
                        }
                        _ => Err(io::Error::other("not understood")),
                    };
                    if let Err(error) = done {
                        println!("{word}: {error}");
                    }
                }
                Err(TryRecvError::Empty) => thread::sleep(Duration::from_millis(5)),
                Err(TryRecvError::Disconnected) => std::process::exit(0),
            }
        }
    });
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            let mut words = line.split(' ').map(str::to_owned);
            let mut next = || words.next().unwrap_or_default();
            let _ = tell.send((next(), next(), next()));
        }
    });
    thread::spawn(move || {
        let mut watch = watch::Watch::default();
        let names: Vec<_> = MODELS.iter().map(|model| model.name).collect();
        loop {
            watch.work(&names);
            for name in light.lock().unwrap().drain(..) {
                watch.light(&name);
            }
            thread::sleep(Duration::from_millis(20));
        }
    });

    let (ready, started) = mpsc::channel();
    let (close, closed) = mpsc::channel();
    let mut chip = None;
    if with_chip {
        let (pretend, port, line) = Pretend::new(Quirks::default());
        println!("port {}", port.display());
        chip = Some(pretend.clone());
        thread::spawn(move || chip_line(&pretend, &ready, &closed, line));
    }
    loop {
        if let Ok(line) = started.try_recv()
            && let Some(chip) = &chip
        {
            let who = air.add(
                Port::Line(line, Vec::new()),
                given_address(&chip.seen().settings),
            );
            air.resolve(who);
        }
        if !air.work()
            && let Port::Line(line, _) = air.remove_last()
        {
            let _ = close.send(line);
        }
        thread::sleep(Duration::from_millis(1));
    }
}
