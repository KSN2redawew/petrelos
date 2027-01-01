// SPDX-License-Identifier: GPL-3.0-or-later
//! Wi-Fi from a command line.

use std::process::ExitCode;

use petrel_wifi::tool;

const HELP: &str = "petrel-wifi scan
petrel-wifi join NAME    reads the password from standard input; stays until it is ended
petrel-wifi status
petrel-wifi country CODE requests a regulatory domain (e.g. US, DE, 00)
petrel-wifi time         compares the clock with the internet's";

fn main() -> ExitCode {
    let mut arguments = std::env::args().skip(1);
    let command = arguments.next();
    let done = match (command.as_deref(), arguments.next(), arguments.next()) {
        (Some("scan"), None, None) => tool::scan(),
        (Some("status"), None, None) => tool::status(),
        (Some("country"), Some(code), None) => tool::country(&code),
        (Some("time"), None, None) => tool::time(),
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
