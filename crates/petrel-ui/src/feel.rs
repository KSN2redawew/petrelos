// SPDX-License-Identifier: GPL-3.0-or-later
//! The motor and the camera's light. Both may be missing, or come later when their drivers are loaded.
//! They are looked for and used on a thread of their own, so that a frame never waits for them.

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use petrel_haptics::Haptics;
use petrel_shell::Feel;
use petrel_torch::Torch;

enum Task {
    Feel(Feel),
    Light(bool),
}

/// What was found.
pub enum Found {
    Motor,
    Light,
    /// Switching failed, and this is how the light is now.
    Lit(bool),
}

pub struct Hardware {
    /// None only while it is dropped.
    tasks: Option<Sender<Task>>,
    found: Receiver<Found>,
    thread: Option<JoinHandle<()>>,
}

impl Hardware {
    pub fn new() -> Self {
        let (tasks, todo) = channel();
        let (tell, found) = channel();
        Self {
            tasks: Some(tasks),
            found,
            thread: Some(thread::spawn(move || work(&todo, &tell))),
        }
    }

    pub fn found(&self) -> impl Iterator<Item = Found> {
        self.found.try_iter()
    }

    pub fn feel(&self, feel: Feel) {
        self.send(Task::Feel(feel));
    }

    pub fn light(&self, on: bool) {
        self.send(Task::Light(on));
    }

    fn send(&self, task: Task) {
        // If the thread is gone, the interface goes on without it.
        if let Some(tasks) = &self.tasks {
            let _ = tasks.send(task);
        }
    }
}

impl Drop for Hardware {
    /// Waits, so that the light is off and the motor stands still afterwards.
    fn drop(&mut self) {
        self.tasks = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

fn work(todo: &Receiver<Task>, tell: &Sender<Found>) {
    let (mut motor, mut light): (Option<Haptics>, Option<Torch>) = (None, None);
    // Drivers may come a little later, but looking for them wakes the phone up.
    let start = Instant::now();
    loop {
        let looks = start.elapsed() < Duration::from_secs(60);
        if motor.is_none() && looks {
            motor = Haptics::open().ok();
            if motor.is_some() && tell.send(Found::Motor).is_err() {
                return;
            }
        }
        if light.is_none() && looks {
            light = Torch::open().ok();
            if light.is_some() && tell.send(Found::Light).is_err() {
                return;
            }
        }
        match todo.recv_timeout(Duration::from_secs(if looks { 5 } else { 3600 })) {
            Ok(Task::Feel(feel)) => {
                if let Some(motor) = &motor {
                    match feel {
                        Feel::Tick => motor.tap(),
                        Feel::Click => motor.click(),
                        Feel::Heavy => motor.heavy(),
                    }
                    if let Some(error) = motor.take_error() {
                        println!("the motor: {error}");
                    }
                }
            }
            Ok(Task::Light(on)) => {
                let Some(light) = &mut light else { continue };
                let tried = light.set(on).or_else(|_| light.set(on));
                if let Err(error) = tried {
                    println!("the light: {error}");
                    if tell.send(Found::Lit(light.is_on())).is_err() {
                        return;
                    }
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}
