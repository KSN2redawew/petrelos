// SPDX-License-Identifier: GPL-3.0-or-later
//! What the kernel makes of the pretended devices: its input devices.

use std::collections::HashMap;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::OpenOptionsExt;

#[derive(Default)]
pub struct Watch {
    /// By the kernel's name for it, with the name it has given itself.
    open: HashMap<String, (String, File)>,
}

const SIZE: usize = size_of::<libc::input_event>();

impl Watch {
    pub fn work(&mut self, names: &[&str]) {
        let now: Vec<String> = fs::read_dir("/sys/class/input")
            .into_iter()
            .flatten()
            .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
            .filter(|name| name.starts_with("event"))
            .collect();
        self.open.retain(|event, (name, _)| {
            let there = now.contains(event);
            if !there {
                println!("input {name}: gone");
            }
            there
        });
        for event in now {
            if self.open.contains_key(&event) {
                continue;
            }
            let name = fs::read_to_string(format!("/sys/class/input/{event}/device/name"));
            let name = name.unwrap_or_default().trim().to_owned();
            // The kernel adds words like "Mouse" to some.
            let Some(name) = names
                .iter()
                .find(|known| name.split(' ').next() == Some(known))
            else {
                continue;
            };
            let mut options = OpenOptions::new();
            options
                .read(true)
                .write(true)
                .custom_flags(libc::O_NONBLOCK);
            if let Ok(file) = options.open(format!("/dev/input/{event}")) {
                println!("input {name}: here");
                self.open.insert(event, ((*name).to_owned(), file));
            }
        }
        for (name, file) in self.open.values_mut() {
            let mut buffer = [0; SIZE * 16];
            while let Ok(got) = file.read(&mut buffer) {
                for event in buffer[..got].as_chunks::<SIZE>().0 {
                    let short = |at| u16::from_ne_bytes([event[at], event[at + 1]]);
                    let (kind, code) = (short(SIZE - 8), short(SIZE - 6));
                    let value = i32::from_ne_bytes(*event.last_chunk().unwrap());
                    // Keys, movements and positions.
                    if [1, 2, 3].contains(&kind) {
                        println!("input {name}: kind {kind} code {code} value {value}");
                    }
                }
            }
        }
    }

    /// Switches the light for capital letters on, as an interface would.
    pub fn light(&mut self, name: &str) {
        let mut event = [0; SIZE];
        event[SIZE - 8..].copy_from_slice(&[0x11, 0, 1, 0, 1, 0, 0, 0]);
        for (_, file) in self.open.values_mut().filter(|(known, _)| known == name) {
            let _ = file.write_all(&event);
        }
    }
}
