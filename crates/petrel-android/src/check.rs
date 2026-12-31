// SPDX-License-Identifier: GPL-3.0-or-later
//! `petrel-android-check` locks itself in as it does with Android apps, and says what it can still
//! do. That should be nothing. Its only argument is an empty folder.

use std::path::PathBuf;

fn main() {
    petrel_android::run_if_asked();
    let Some(empty) = std::env::args_os().nth(1).map(PathBuf::from) else {
        eprintln!("petrel-android-check EMPTY_FOLDER");
        std::process::exit(2);
    };
    match petrel_android::try_to_escape(&empty) {
        Ok(escapes) if escapes.is_empty() => println!("locked: nothing works"),
        Ok(escapes) => {
            println!("NOT LOCKED: it {}", escapes.join(", "));
            std::process::exit(1);
        }
        Err(why) => {
            println!("it cannot be locked: {why}");
            std::process::exit(1);
        }
    }
}
