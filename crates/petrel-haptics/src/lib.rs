// SPDX-License-Identifier: GPL-3.0-or-later
//! Short vibrations as answers to a finger.
//!
//! The kernel's driver may sleep for some milliseconds, so a thread of its own talks to it, and no
//! call here waits. A new vibration replaces the one that is playing.
//!
//! The motor cannot stay on: the thread ends every vibration, the driver has a time limit of its own
//! for `buzz`, and when the program dies the kernel ends what it had started.

mod motor;

use std::io;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use motor::Motor;

/// The longest `buzz`.
pub const LONGEST: Duration = Duration::from_secs(1);

/// Something the motor can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Effect {
    /// One of the waveforms in the phone's device tree. They end by themselves.
    Waveform { id: i16, strength: i16 },
    /// The same strength all the time.
    Constant { time: Duration, strength: i16 },
}

// The waveforms' numbers are Android's. Full strength is 0x7fff.
const TAP: Effect = Effect::Waveform {
    id: 2, // "tick"
    strength: 0x3000,
};
const CLICK: Effect = Effect::Waveform {
    id: 0, // "click"
    strength: 0x3fff,
};
const HEAVY: Effect = Effect::Waveform {
    id: 5, // "heavy click"
    strength: 0x5fff,
};
const BUZZ: i16 = 0x3fff;

/// The motor. Dropping it stops a vibration.
pub struct Haptics {
    /// None only while it is dropped.
    effects: Option<Sender<Effect>>,
    error: Arc<Mutex<Option<io::Error>>>,
    thread: Option<JoinHandle<()>>,
}

impl Haptics {
    /// Fails if there is no motor. Its device appears a moment after its driver was loaded.
    pub fn open() -> io::Result<Self> {
        Self::with(motor::Device::open()?)
    }

    fn with(motor: impl Motor + Send + 'static) -> io::Result<Self> {
        let (effects, received) = mpsc::channel();
        let error = Arc::new(Mutex::new(None));
        let failed = error.clone();
        let thread = thread::Builder::new()
            .name("haptics".into())
            .spawn(move || run(motor, &received, &failed))?;
        Ok(Self {
            effects: Some(effects),
            error,
            thread: Some(thread),
        })
    }

    /// Barely there: a key of a keyboard, a step of a picker.
    pub fn tap(&self) {
        self.play(TAP);
    }

    /// A button.
    pub fn click(&self) {
        self.play(CLICK);
    }

    /// Something was grabbed, or went wrong.
    pub fn heavy(&self) {
        self.play(HEAVY);
    }

    /// For alarms and calls. At most `LONGEST`.
    pub fn buzz(&self, time: Duration) {
        let time = time.min(LONGEST);
        // The driver counts milliseconds.
        if time.as_millis() > 0 {
            let strength = BUZZ;
            self.play(Effect::Constant { time, strength });
        }
    }

    /// The newest problem since the last call. A vibration that fails is not repeated.
    pub fn take_error(&self) -> Option<io::Error> {
        self.error
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn play(&self, effect: Effect) {
        if let Some(effects) = &self.effects {
            // Without a listener the motor is gone, and `take_error` has the reason.
            let _ = effects.send(effect);
        }
    }
}

impl Drop for Haptics {
    fn drop(&mut self) {
        self.effects = None; // ends the thread's loop
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Plays what arrives until the sender is gone. The motor is dropped at the end, which closes its
/// device: then the kernel stops it, even if `stop` failed.
fn run(mut motor: impl Motor, effects: &Receiver<Effect>, error: &Mutex<Option<io::Error>>) {
    let report = |problem| *error.lock().unwrap_or_else(PoisonError::into_inner) = Some(problem);
    let mut next = effects.recv().ok();
    while let Some(mut effect) = next {
        // Only the newest one counts: vibrations must not queue up behind the finger.
        while let Ok(newer) = effects.try_recv() {
            effect = newer;
        }
        let started = motor.start(effect);
        next = match &started {
            // Without a sender it ends early too.
            Ok(time) => effects.recv_timeout(*time).ok(),
            Err(_) => None,
        };
        if let Err(problem) = started {
            report(problem);
        }
        // After a failed start too: it may have got half way.
        if let Err(problem) = motor.stop() {
            return report(problem);
        }
        if next.is_none() {
            next = effects.recv().ok();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Instant;

    use super::*;

    #[derive(Debug, PartialEq)]
    enum Did {
        Start(Effect),
        Stop,
        Closed,
    }

    struct Fake {
        did: Sender<Did>,
        time: Duration,
        /// Which calls fail.
        start_fails: bool,
        stop_fails: bool,
    }

    impl Motor for Fake {
        fn start(&mut self, effect: Effect) -> io::Result<Duration> {
            let _ = self.did.send(Did::Start(effect));
            if self.start_fails {
                return Err(io::Error::other("start"));
            }
            Ok(self.time)
        }

        fn stop(&mut self) -> io::Result<()> {
            let _ = self.did.send(Did::Stop);
            if self.stop_fails {
                return Err(io::Error::other("stop"));
            }
            Ok(())
        }
    }

    impl Drop for Fake {
        fn drop(&mut self) {
            let _ = self.did.send(Did::Closed);
        }
    }

    fn fake(time: Duration, start_fails: bool, stop_fails: bool) -> (Haptics, Receiver<Did>) {
        let (did, seen) = mpsc::channel();
        let motor = Fake {
            did,
            time,
            start_fails,
            stop_fails,
        };
        (Haptics::with(motor).unwrap(), seen)
    }

    const SOON: Duration = Duration::from_secs(5);
    const FOREVER: Duration = Duration::from_secs(3600);

    #[test]
    fn stops_after_the_time() {
        let (haptics, seen) = fake(Duration::from_millis(5), false, false);
        haptics.click();
        assert_eq!(seen.recv_timeout(SOON).unwrap(), Did::Start(CLICK));
        assert_eq!(seen.recv_timeout(SOON).unwrap(), Did::Stop);
        haptics.heavy();
        assert_eq!(seen.recv_timeout(SOON).unwrap(), Did::Start(HEAVY));
        assert_eq!(seen.recv_timeout(SOON).unwrap(), Did::Stop);
        assert!(haptics.take_error().is_none());
    }

    #[test]
    fn a_new_one_replaces_the_old_one() {
        let (haptics, seen) = fake(FOREVER, false, false);
        haptics.click();
        assert_eq!(seen.recv_timeout(SOON).unwrap(), Did::Start(CLICK));
        haptics.tap();
        assert_eq!(seen.recv_timeout(SOON).unwrap(), Did::Stop);
        assert_eq!(seen.recv_timeout(SOON).unwrap(), Did::Start(TAP));
    }

    #[test]
    fn dropping_it_stops_the_motor_at_once() {
        let (haptics, seen) = fake(FOREVER, false, false);
        haptics.buzz(FOREVER);
        let longest = Effect::Constant {
            time: LONGEST,
            strength: BUZZ,
        };
        assert_eq!(seen.recv_timeout(SOON).unwrap(), Did::Start(longest));
        let start = Instant::now();
        drop(haptics);
        assert!(start.elapsed() < SOON);
        assert_eq!(seen.iter().collect::<Vec<_>>(), [Did::Stop, Did::Closed]);
    }

    #[test]
    fn a_failed_start_is_reported_and_stopped() {
        let (haptics, seen) = fake(FOREVER, true, false);
        haptics.tap();
        assert_eq!(seen.recv_timeout(SOON).unwrap(), Did::Start(TAP));
        assert_eq!(seen.recv_timeout(SOON).unwrap(), Did::Stop);
        assert!(haptics.take_error().is_some());
        haptics.click();
        assert_eq!(seen.recv_timeout(SOON).unwrap(), Did::Start(CLICK));
    }

    #[test]
    fn closes_the_device_if_it_does_not_stop() {
        let (haptics, seen) = fake(Duration::ZERO, false, true);
        haptics.tap();
        let did: Vec<_> = seen.iter().collect();
        assert_eq!(did, [Did::Start(TAP), Did::Stop, Did::Closed]);
        assert!(haptics.take_error().is_some());
        haptics.tap(); // nobody listens any more
    }

    #[test]
    fn no_time_is_no_vibration() {
        let (haptics, seen) = fake(FOREVER, false, false);
        haptics.buzz(Duration::from_micros(999));
        drop(haptics);
        assert_eq!(seen.iter().collect::<Vec<_>>(), [Did::Closed]);
    }
}
