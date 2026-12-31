// SPDX-License-Identifier: GPL-3.0-or-later
//! PetrelOS PID 1.
//!
//! The main thread only watches the power key, reaps children and enforces the failsafe timer.
//! Everything that can hang, loading drivers above all, runs on other threads.

#[cfg(feature = "dev")]
mod dev;
mod devices;
#[cfg(feature = "dev")]
mod gpu;
mod log;
mod modules;
mod mounts;
mod params;
mod power;
mod progress;
mod usb;

use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crate::log::log;
use crate::params::Params;
use crate::progress::Stage;

/// Set once somebody uses the development channel: the failsafe then no longer applies.
static ATTENDED: AtomicBool = AtomicBool::new(false);

fn main() {
    if std::process::id() != 1 {
        eprintln!("petrel-init only runs as PID 1");
        std::process::exit(1);
    }
    std::panic::set_hook(Box::new(|info| log!("panic: {info}")));

    let mounted = mounts::mount_early();
    log::open();
    log::keep_everything();
    log!("PetrelOS {} starting", env!("CARGO_PKG_VERSION"));
    if let Err(error) = mounted {
        log!("mounts: {error}");
    }
    let params = Params::read();
    // Before any driver is loaded, and again after every step that can add devices.
    devices::update();
    let follower = thread::Builder::new().name("devices".into()).spawn(|| {
        if let Err(error) = devices::follow() {
            log!("devices: {error}");
        }
    });
    if let Err(error) = follower {
        log!("cannot start the devices thread: {error}");
    }

    let started = thread::Builder::new()
        .name("bring-up".into())
        .spawn(bring_up);
    if let Err(error) = started {
        log!("cannot start the bring-up thread: {error}");
    }
    watch(&params);
}

fn bring_up() {
    devices::stand_in_for_fuses();
    modules::load_all();
    devices::update();
    #[cfg(feature = "dev")]
    match usb::start() {
        Ok(gadget) => {
            thread::spawn(dev::serve);
            gadget.wait_for_pc();
        }
        Err(error) => return log!("usb: {error}"),
    }
    progress::reached(Stage::Ready);
}

/// PID 1's own loop. It must never block on anything but its short sleep.
fn watch(params: &Params) -> ! {
    let start = Instant::now();
    let mut key = power::PowerKey::default();
    let mut last_scan = None;
    loop {
        power::reap_children();
        if key.missing()
            && last_scan.is_none_or(|at: Instant| at.elapsed() > Duration::from_secs(1))
        {
            key.find();
            last_scan = Some(Instant::now());
        }
        if key.held_for(Duration::from_millis(1200)) {
            log!("power key held: restarting");
            power::restart();
        }
        if let Some(limit) = params.failsafe
            && start.elapsed() > progress::failsafe_delay(limit)
            && !ATTENDED.load(Ordering::Relaxed)
        {
            log!(
                "failsafe: nobody connected in {} s, restarting",
                start.elapsed().as_secs()
            );
            power::restart();
        }
        thread::sleep(Duration::from_millis(20));
    }
}
