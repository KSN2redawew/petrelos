// SPDX-License-Identifier: GPL-3.0-or-later
//! Bluetooth from a command line.

use std::io;
use std::process::ExitCode;

use petrel_bluetooth::{Source, chip, tool};

const HELP: &str = "petrel-bluetooth [OPTIONS] scan      looks for devices once
petrel-bluetooth [OPTIONS] run       takes commands from standard input
petrel-bluetooth [OPTIONS] status    what the kernel has, without starting anything

  --addresses          also print the addresses of devices
  --controller NUMBER  use a controller of the kernel instead of the phone's chip
  --power PATH         the chip's power, or \"none\" (default /dev/btpower)
  --port PATH          the chip's serial port (default /dev/ttyHS0)
  --files PATH         the folder with its firmware (default /run/dev/bt)
  --slow               do not make the serial port faster";

fn main() -> ExitCode {
    let mut options = chip::Options::default();
    let mut controller = None;
    let mut addresses = false;
    let mut command = None;
    let mut arguments = std::env::args().skip(1);
    while let Some(argument) = arguments.next() {
        let mut value = || arguments.next();
        let understood = match &argument[..] {
            "--addresses" => {
                addresses = true;
                true
            }
            "--slow" => {
                options.speed = chip::Speed::Start;
                true
            }
            "--controller" => {
                controller = value().and_then(|value| value.parse().ok());
                controller.is_some()
            }
            "--power" => match value() {
                Some(path) => {
                    options.power = (path != "none").then(|| path.into());
                    true
                }
                None => false,
            },
            "--port" => value().map(|path| options.port = path.into()).is_some(),
            "--files" => value().map(|path| options.files = path.into()).is_some(),
            _ => !argument.starts_with('-') && command.replace(argument.clone()).is_none(),
        };
        if !understood {
            command = None;
            break;
        }
    }
    let source = controller.map_or(Source::Chip(options), Source::Controller);
    let done: io::Result<()> = match command.as_deref() {
        Some("scan") => tool::scan(source, addresses),
        Some("run") => tool::run(source, addresses),
        Some("status") => tool::status(&source),
        _ => {
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("petrel-bluetooth: {error}");
            ExitCode::FAILURE
        }
    }
}
