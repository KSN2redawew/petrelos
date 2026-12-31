// SPDX-License-Identifier: GPL-3.0-or-later
//! Wi-Fi from a command line.

use std::process::ExitCode;

use petrel_wifi::tool;

const HELP: &str = "petrel-wifi scan
petrel-wifi join NAME    reads the password from standard input; stays until it is ended
petrel-wifi status";

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let command = arguments.next();
    let done = match (command.as_deref(), arguments.next(), arguments.next()) {
        (Some("scan"), None, None) => tool::scan(),
        (Some("status"), None, None) => tool::status(),
        (Some("join"), Some(name), None) => tool::join(name),
        _ => {
            eprintln!("{HELP}");
            return ExitCode::from(2);
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("petrel-wifi: {error}");
            ExitCode::FAILURE
        }
    }
}
