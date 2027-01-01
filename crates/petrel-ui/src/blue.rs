// SPDX-License-Identifier: GPL-3.0-or-later
//! Carries words between the shell and Bluetooth, which do not know each other.

use std::os::fd::{AsFd, BorrowedFd};
use std::path::Path;
use std::time::{Duration, Instant};

use petrel_bluetooth::{self as bluetooth, Answer, DeviceId, chip};
use petrel_shell as shell;
use petrel_shell::{BluetoothCommand, Shell};

#[derive(Default)]
pub struct Blue {
    radio: Option<bluetooth::Bluetooth>,
    /// The shell calls a device by its place in this.
    known: Vec<DeviceId>,
    looked: Option<Instant>,
}

/// The chip can be switched on, and there is the program that it needs.
fn is_there() -> bool {
    let chip = chip::Options::default();
    let files = std::fs::read_dir(&chip.files);
    chip.power.as_deref().is_none_or(Path::exists)
        && chip.port.exists()
        && files.is_ok_and(|mut files| files.next().is_some())
}

impl Blue {
    /// Hands over what is new on both sides. True if the picture changes with it.
    pub fn exchange(&mut self, shell: &mut Shell) -> bool {
        let Some(radio) = &self.radio else {
            // Its drivers load while the interface runs, or never. Until then nobody offers it.
            let wait = Duration::from_secs(1);
            if self.looked.is_none_or(|at| at.elapsed() > wait) {
                self.looked = Some(Instant::now());
                if is_there() {
                    let source = bluetooth::Source::default();
                    self.radio = Some(bluetooth::Bluetooth::start(source));
                }
            }
            return false;
        };
        for command in shell.bluetooth_commands() {
            if let Some(command) = command_for(&self.known, command) {
                radio.send(command);
            }
        }
        let Some(state) = radio.state() else {
            return false;
        };
        for device in &state.devices {
            if !self.known.contains(&device.id) {
                self.known.push(device.id);
            }
        }
        shell.set_bluetooth(translate(&self.known, state))
    }

    /// Readable when there is something to hand over.
    pub fn fd(&self) -> Option<BorrowedFd<'_>> {
        self.radio.as_ref().map(AsFd::as_fd)
    }
}

fn command_for(known: &[DeviceId], command: BluetoothCommand) -> Option<bluetooth::Command> {
    use bluetooth::Command;
    let device = |id: usize| known.get(id).copied();
    Some(match command {
        BluetoothCommand::On(on) => Command::On(on),
        BluetoothCommand::Scan => Command::Scan,
        BluetoothCommand::Pair(id) => Command::Pair(device(id)?),
        BluetoothCommand::Agree(true) => Command::Answer(Answer::Yes),
        BluetoothCommand::Agree(false) => Command::Answer(Answer::No),
        BluetoothCommand::Code(code) => Command::Answer(Answer::Code(code)),
        BluetoothCommand::Connect(id) => Command::Connect(device(id)?),
        BluetoothCommand::Disconnect(id) => Command::Disconnect(device(id)?),
        BluetoothCommand::Forget(id) => Command::Forget(device(id)?),
    })
}

fn problem(problem: bluetooth::Problem) -> String {
    use bluetooth::Problem;
    match problem {
        Problem::NoAnswer => "It does not answer. Is it on and near?",
        Problem::NotPaired => "Pairing did not work",
        Problem::Forgotten => "It forgot this phone. Forget it here too",
        Problem::NotUsable => "It does not work with PetrelOS",
        Problem::Busy => "Another device is being paired",
        Problem::Failed(why) => return why,
    }
    .to_owned()
}

fn translate(known: &[DeviceId], state: bluetooth::State) -> shell::Bluetooth {
    use bluetooth::{Ask, Connection, Kind, Power};
    let place = |id: DeviceId| known.iter().position(|&other| other == id);
    let gadget = |device: bluetooth::Device| {
        Some(shell::Gadget {
            id: place(device.id)?,
            name: device.name,
            kind: match device.kind {
                Kind::Keyboard => shell::GadgetKind::Keyboard,
                Kind::Mouse => shell::GadgetKind::Mouse,
                Kind::Controller => shell::GadgetKind::Controller,
                Kind::OtherInput => shell::GadgetKind::OtherInput,
                Kind::Audio => shell::GadgetKind::Audio,
                Kind::Phone | Kind::Computer | Kind::Watch | Kind::Unknown => {
                    shell::GadgetKind::Other
                }
            },
            paired: device.paired,
            usable: device.usable,
            link: match device.connection {
                Connection::None => shell::GadgetLink::None,
                Connection::Connecting => shell::GadgetLink::Connecting,
                Connection::Connected => shell::GadgetLink::Connected,
            },
            problem: device.problem.map(problem),
        })
    };
    let ask = |ask| match ask {
        Ask::Compare(number) => shell::PairingAsk::Compare(number),
        Ask::Passkey => shell::PairingAsk::Code,
        Ask::Pin => shell::PairingAsk::Pin,
        Ask::Type(number) => shell::PairingAsk::Type(number),
    };
    shell::Bluetooth {
        present: true,
        power: match state.power {
            Power::Off => shell::BluetoothPower::Off,
            Power::Starting => shell::BluetoothPower::Starting,
            Power::On => shell::BluetoothPower::On,
            Power::Problem(why) => shell::BluetoothPower::Problem(why),
        },
        scanning: state.scanning,
        gadgets: state.devices.into_iter().filter_map(gadget).collect(),
        pairing: state
            .pairing
            .and_then(|pairing| Some((place(pairing.device)?, pairing.ask.map(ask)))),
    }
}
