// SPDX-License-Identifier: GPL-3.0-or-later
//! What the program `petrel-bluetooth` does. The interface uses `Bluetooth` instead.

use std::collections::VecDeque;
use std::io::{self, IsTerminal, Write};

use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::Errno;

use crate::mgmt::{self, Manager};
use crate::{
    Answer, Ask, Bluetooth, Command, Connection, Device, Pairing, Power, Source, State, sys,
};

/// What the kernel has, without changing anything.
pub fn status(source: &Source) -> io::Result<()> {
    let index = match source {
        Source::Controller(index) => *index,
        Source::Chip(_) => 0,
    };
    let info = Manager::open(index)?.info()?;
    let on = |bit| if info.current & bit != 0 { "on" } else { "off" };
    let has = |bit| {
        if info.supported & bit != 0 {
            "yes"
        } else {
            "no"
        }
    };
    println!("controller {index} is {}", on(mgmt::POWERED));
    println!("Classic: {}", has(mgmt::CLASSIC));
    println!("Low Energy: {}", has(mgmt::LOW_ENERGY));
    Ok(())
}

/// One line for each device.
fn line(device: &Device, addresses: bool) -> String {
    let mut line = format!("{} {:?}", device.id.0, device.kind);
    if addresses {
        line += &format!(" {}", device.address.text());
    }
    if let Some(bars) = device.bars {
        line += &format!(", {bars} bars");
    }
    if device.paired {
        line += ", paired";
    }
    match device.connection {
        Connection::None => {}
        Connection::Connecting => line += ", connecting",
        Connection::Connected => line += ", connected",
    }
    if let Some(problem) = &device.problem {
        line += &format!(", problem {problem:?}");
    }
    match &device.name {
        Some(name) => line + ": " + name,
        None => line,
    }
}

/// The user sees the numbers here, unlike in logs.
fn question(pairing: &Pairing) -> String {
    let id = pairing.device.0;
    match &pairing.ask {
        None => format!("pairing {id}"),
        Some(Ask::Compare(number)) => format!("pairing {id}: does it show {number}? yes or no"),
        Some(Ask::Passkey) => format!("pairing {id}: code NUMBER that it shows, or no"),
        Some(Ask::Pin) => format!("pairing {id}: code PIN of the device, or no"),
        Some(Ask::Type(code)) => format!("pairing {id}: type {code} on it, then enter"),
    }
}

fn print_changes(before: Option<&State>, now: &State, addresses: bool) {
    if before.is_none_or(|before| before.power != now.power) {
        match &now.power {
            Power::Problem(problem) => println!("problem: {problem}"),
            power => println!("power {power:?}"),
        }
    }
    let scanned = before.is_some_and(|before| before.scanning) && !now.scanning;
    for device in &now.devices {
        let old = before.and_then(|before| before.devices.iter().find(|old| old.id == device.id));
        // The strength changes all the time.
        let same = old.is_some_and(|old| {
            let old = Device {
                bars: device.bars,
                ..old.clone()
            };
            old == *device
        });
        if !same {
            println!("device {}", line(device, addresses));
        }
    }
    if let Some(before) = before {
        let is_there = |id| now.devices.iter().any(|device| device.id == id);
        for old in before.devices.iter().filter(|old| !is_there(old.id)) {
            println!("device {} is gone", old.id.0);
        }
    }
    let pairing = before.and_then(|before| before.pairing.as_ref());
    match &now.pairing {
        Some(now) if pairing != Some(now) => println!("{}", question(now)),
        None if pairing.is_some() => println!("pairing is over"),
        _ => {}
    }
    if scanned {
        println!("scan is over");
    }
}

/// `pair 3`, or `pair Some name`.
fn command(line: &str, state: &State) -> Option<Command> {
    let (word, rest) = line.trim().split_once(' ').unwrap_or((line.trim(), ""));
    let device = || {
        let mut devices = state.devices.iter();
        let fits = |device: &&Device| {
            device.id.0.to_string() == rest || device.name.as_deref() == Some(rest)
        };
        devices.find(fits).map(|device| device.id)
    };
    Some(match word {
        "on" => Command::On(true),
        "off" => Command::On(false),
        "scan" => Command::Scan,
        "pair" => Command::Pair(device()?),
        "yes" => Command::Answer(Answer::Yes),
        "no" => Command::Answer(Answer::No),
        "code" => Command::Answer(Answer::Code(rest.into())),
        "connect" => Command::Connect(device()?),
        "disconnect" => Command::Disconnect(device()?),
        "forget" => Command::Forget(device()?),
        "name" if !rest.is_empty() => Command::Name(rest.into()),
        _ => return None,
    })
}

const COMMANDS: &str = "scan, pair DEVICE, yes, no, code CODE, connect DEVICE, disconnect DEVICE, \
                        forget DEVICE, name NAME, on, off, quit; DEVICE is a number or a name";

/// Takes commands from standard input until `quit` or a signal.
pub fn run(source: Source, addresses: bool) -> io::Result<()> {
    let end = sys::end_signals()?;
    let input = io::stdin();
    if input.is_terminal() {
        println!("{COMMANDS}");
    }
    let bluetooth = Bluetooth::start(source);
    bluetooth.set_on(true);
    let mut last: Option<State> = None;
    let mut waiting = VecDeque::new();
    let mut open = true;
    loop {
        if let Some(state) = bluetooth.state() {
            print_changes(last.as_ref(), &state, addresses);
            io::stdout().flush()?;
            last = Some(state);
        }
        while let Some(end) = waiting.iter().position(|byte| *byte == b'\n') {
            let line: Vec<u8> = waiting.drain(..=end).collect();
            let line = String::from_utf8_lossy(&line);
            let state = last.as_ref();
            match state.and_then(|state| command(&line, state)) {
                Some(command) => bluetooth.send(command),
                None if line.trim() == "quit" => return Ok(()),
                None if line.trim().is_empty() => {}
                None => println!("not understood; {COMMANDS}"),
            }
        }
        let mut fds = vec![
            PollFd::new(&bluetooth, PollFlags::IN),
            PollFd::new(&end, PollFlags::IN),
        ];
        if open {
            fds.push(PollFd::new(&input, PollFlags::IN));
        }
        match poll(&mut fds, None) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
        let ready = |at: usize| fds.get(at).is_some_and(|fd| !fd.revents().is_empty());
        if ready(1) {
            return Ok(());
        }
        if ready(2) {
            let mut buffer = [0; 256];
            // Not through a buffer of the standard library, which `poll` cannot see.
            let got = rustix::io::read(&input, &mut buffer)?;
            open = got != 0;
            waiting.extend(&buffer[..got]);
        }
    }
}

/// Looks for devices once.
pub fn scan(source: Source, addresses: bool) -> io::Result<()> {
    let end = sys::end_signals()?;
    let bluetooth = Bluetooth::start(source);
    bluetooth.set_on(true);
    let mut started = false;
    let mut scanning = false;
    loop {
        if let Some(state) = bluetooth.state() {
            match state.power {
                Power::Problem(problem) => return Err(io::Error::other(problem)),
                Power::On if !started => {
                    bluetooth.scan();
                    started = true;
                }
                Power::On if scanning && !state.scanning => {
                    for device in &state.devices {
                        println!("{}", line(device, addresses));
                    }
                    return Ok(());
                }
                _ => scanning = state.scanning,
            }
        }
        let mut fds = [
            PollFd::new(&bluetooth, PollFlags::IN),
            PollFd::new(&end, PollFlags::IN),
        ];
        match poll(&mut fds, None) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
        if !fds[1].revents().is_empty() {
            return Ok(());
        }
    }
}
