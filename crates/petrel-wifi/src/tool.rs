// SPDX-License-Identifier: GPL-3.0-or-later
//! What the program `petrel-wifi` does. The interface uses `Wifi` instead.

use std::io::{self, IsTerminal, Write};
use std::os::fd::AsFd;
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use rustix::event::{PollFd, PollFlags, poll};
use rustix::io::Errno;
use rustix::termios::{LocalModes, OptionalActions, tcgetattr, tcsetattr};

use crate::elements::shown;
use crate::nl80211::{Event, Radio};
use crate::route::{Interface, Routes};
use crate::worker::INTERFACE;
use crate::{Command, Link, Wifi, sys};

fn open() -> io::Result<(Routes, Interface, Radio)> {
    let mut routes = Routes::open()?;
    let interface = routes
        .interface(INTERFACE)
        .ok_or_else(|| io::Error::other(format!("there is no {INTERFACE}")))?;
    let radio = Radio::open(interface.index)?;
    Ok((routes, interface, radio))
}

/// Compares the clock with the internet's, and does not set it.
pub fn time() -> io::Result<()> {
    let (time, server) = crate::time::ask_any()?;
    let here = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(io::Error::other)?;
    let off = here.as_secs_f64() - time.as_secs_f64();
    println!("{} s since 1970, says {server}", time.as_secs());
    println!("this clock is {off:+.3} s off");
    Ok(())
}

/// Prints all access points. Does not disturb a connection.
pub fn scan() -> io::Result<()> {
    let (mut routes, interface, mut radio) = open()?;
    if !interface.up {
        routes.set_up(interface.index, true)?;
    }
    match radio.scan(None) {
        Err(error) if error.raw_os_error() != Some(Errno::BUSY.raw_os_error()) => {
            return Err(error);
        }
        _ => {} // or another one is running
    }
    let end = Instant::now() + Duration::from_secs(15);
    while !radio.events()?.contains(&Event::Scanned) {
        if Instant::now() > end {
            return Err(io::ErrorKind::TimedOut.into());
        }
        thread::sleep(Duration::from_millis(50));
    }
    let mut found = radio.found()?;
    found.sort_by_key(|bss| std::cmp::Reverse(bss.signal));
    for bss in found {
        let [a, b, c, d, e, f] = bss.bssid;
        let name = match &bss.ssid[..] {
            [] => "(hidden)".into(),
            name => shown(name),
        };
        println!(
            "{a:02x}:{b:02x}:{c:02x}:{d:02x}:{e:02x}:{f:02x}  {} MHz  {:.0} dBm  {:?}  {name}",
            bss.megahertz,
            f64::from(bss.signal) / 100.0,
            bss.security,
        );
    }
    Ok(())
}

/// Requests a regulatory domain change using an ISO 3166-1 alpha-2 code (or `00`).
pub fn country(code: &str) -> io::Result<()> {
    let alpha2 = parse_alpha2(code)?;
    let (_, _, mut radio) = open()?;
    radio.set_country(alpha2)?;
    Ok(())
}

fn parse_alpha2(code: &str) -> io::Result<[u8; 2]> {
    let bytes = code.as_bytes();
    if bytes.len() == 2 && bytes.iter().all(u8::is_ascii_alphanumeric) {
        Ok([bytes[0].to_ascii_uppercase(), bytes[1].to_ascii_uppercase()])
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "country code must be two ASCII letters or digits",
        ))
    }
}

pub fn status() -> io::Result<()> {
    let (mut routes, interface, mut radio) = open()?;
    println!("{INTERFACE} is {}", if interface.up { "on" } else { "off" });
    let Some(name) = radio.network() else {
        println!("not connected");
        return Ok(());
    };
    println!("network {}", shown(&name));
    let ours = radio.found()?.into_iter().find(|bss| bss.associated);
    if let Some(signal) = ours.and_then(|bss| radio.signal(bss.bssid)) {
        println!("signal {signal} dBm");
    }
    for (address, prefix) in routes.addresses(interface.index)? {
        println!("address {address}/{prefix}");
    }
    Ok(())
}

/// Stays connected until a signal ends it. Fails if the network cannot be joined at all.
pub fn join(name: String) -> io::Result<()> {
    let password = read_password()?;
    let end = sys::end_signals()?;
    let wifi = Wifi::start();
    wifi.send(Command::On(true));
    wifi.send(Command::Join {
        name,
        password: (!password.is_empty()).then_some(password),
    });
    let mut last = Link::None;
    let mut joined = false;
    loop {
        if let Some(state) = wifi.state()
            && state.link != last
        {
            match &state.link {
                Link::None => {}
                Link::Joining(name) => println!("joining {name}"),
                Link::Joined {
                    name,
                    bars,
                    address,
                } => {
                    joined = true;
                    println!("joined {name}, {bars} bars, address {address}");
                }
                Link::Problem { problem, .. } => {
                    println!("problem: {problem:?}");
                    if !joined {
                        return Err(io::Error::other("not joined"));
                    }
                }
            }
            io::stdout().flush()?;
            last = state.link;
        }
        let mut fds = [
            PollFd::new(&wifi, PollFlags::IN),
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

/// One line from standard input. A terminal does not show it.
fn read_password() -> io::Result<String> {
    let input = io::stdin();
    let before = if input.is_terminal() {
        eprint!("Password (empty for an open network): ");
        let before = tcgetattr(input.as_fd())?;
        let mut hidden = before.clone();
        hidden.local_modes.remove(LocalModes::ECHO);
        tcsetattr(input.as_fd(), OptionalActions::Now, &hidden)?;
        Some(before)
    } else {
        None
    };
    let mut line = String::new();
    let read = input.read_line(&mut line);
    if let Some(before) = before {
        tcsetattr(input.as_fd(), OptionalActions::Now, &before)?;
        eprintln!();
    }
    read?;
    line.truncate(line.trim_end_matches(['\r', '\n']).len());
    Ok(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn country_codes_are_parsed() {
        assert_eq!(parse_alpha2("US").unwrap(), *b"US");
        assert_eq!(parse_alpha2("de").unwrap(), *b"DE");
        assert_eq!(parse_alpha2("00").unwrap(), *b"00");
        assert!(parse_alpha2("").is_err());
        assert!(parse_alpha2("USA").is_err());
        assert!(parse_alpha2("U-").is_err());
    }
}
