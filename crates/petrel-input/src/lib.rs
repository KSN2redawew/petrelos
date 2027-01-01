// SPDX-License-Identifier: GPL-3.0-or-later
//! Fingers on the touch panel, the phone's own keys, and keyboards and mice from outside, through the kernel's evdev interface.

mod desk;
mod keys;

pub use desk::{Desk, DeskEvent, Stroke};
pub use keys::{Key, KeyEvent, Keys, PowerKey};

use std::io;
use std::os::fd::{AsFd, BorrowedFd};

use evdev::{AbsoluteAxisCode, Device, EventSummary, SynchronizationCode};

/// A finger, in fractions of the panel: 0 to 1 from the left and from the top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Finger {
    pub slot: usize,
    pub x: f32,
    pub y: f32,
}

pub struct Touch {
    device: Device,
    tracker: Tracker,
}

impl Touch {
    pub fn open() -> io::Result<Self> {
        for (_, device) in evdev::enumerate() {
            if !desk::is_outside(&device)
                && let Some(tracker) = Tracker::new(&device)?
            {
                device.set_nonblocking(true)?;
                return Ok(Self { device, tracker });
            }
        }
        Err(io::Error::new(
            io::ErrorKind::NotFound,
            "there is no touch panel",
        ))
    }

    pub fn name(&self) -> &str {
        self.device.name().unwrap_or("unnamed")
    }

    /// Takes in what happened since the last call, without waiting. True if anything did.
    pub fn update(&mut self) -> io::Result<bool> {
        let mut changed = false;
        loop {
            match self.device.fetch_events() {
                Ok(events) => {
                    for event in events {
                        changed |= self.tracker.take(event.destructure());
                    }
                }
                Err(error) if error.kind() == io::ErrorKind::WouldBlock => return Ok(changed),
                Err(error) => return Err(error),
            }
        }
    }

    pub fn fingers(&self) -> impl Iterator<Item = Finger> {
        self.tracker.fingers()
    }
}

/// Readable when `update` has something to take in.
impl AsFd for Touch {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.device.as_fd()
    }
}

#[derive(Debug, Clone, Copy, Default)]
struct Slot {
    down: bool,
    x: i32,
    y: i32,
}

/// The kernel's multi-touch protocol B: events change the current slot, a report ends a frame.
struct Tracker {
    x: (i32, i32),
    y: (i32, i32),
    slot: usize,
    slots: Vec<Slot>,
    /// `slots` at the last report.
    reported: Vec<Slot>,
}

impl Tracker {
    fn new(device: &Device) -> io::Result<Option<Self>> {
        let (mut x, mut y, mut slots) = (None, None, None);
        for (axis, info) in device.get_absinfo()? {
            match axis {
                AbsoluteAxisCode::ABS_MT_POSITION_X => x = Some((info.minimum(), info.maximum())),
                AbsoluteAxisCode::ABS_MT_POSITION_Y => y = Some((info.minimum(), info.maximum())),
                AbsoluteAxisCode::ABS_MT_SLOT => slots = Some(info.maximum()),
                _ => {}
            }
        }
        let (Some(x), Some(y), Some(last)) = (x, y, slots) else {
            return Ok(None);
        };
        Ok(Some(Self::with(
            x,
            y,
            usize::try_from(last).unwrap_or(0) + 1,
        )))
    }

    fn with(x: (i32, i32), y: (i32, i32), slots: usize) -> Self {
        Self {
            x,
            y,
            slot: 0,
            slots: vec![Slot::default(); slots],
            reported: vec![Slot::default(); slots],
        }
    }

    /// Returns whether this event completed a report.
    fn take(&mut self, event: EventSummary) -> bool {
        match event {
            EventSummary::AbsoluteAxis(_, AbsoluteAxisCode::ABS_MT_SLOT, slot) => {
                self.slot = usize::try_from(slot).unwrap_or(usize::MAX);
            }
            EventSummary::AbsoluteAxis(_, axis, value) => {
                let Some(slot) = self.slots.get_mut(self.slot) else {
                    return false;
                };
                // Only a finger on the panel has a position. One that was there before the device
                // was opened gets no new tracking ID.
                match axis {
                    AbsoluteAxisCode::ABS_MT_TRACKING_ID => slot.down = value >= 0,
                    AbsoluteAxisCode::ABS_MT_POSITION_X => (slot.x, slot.down) = (value, true),
                    AbsoluteAxisCode::ABS_MT_POSITION_Y => (slot.y, slot.down) = (value, true),
                    _ => {}
                }
            }
            EventSummary::Synchronization(_, SynchronizationCode::SYN_REPORT, _) => {
                self.reported.clone_from(&self.slots);
                return true;
            }
            _ => {}
        }
        false
    }

    fn fingers(&self) -> impl Iterator<Item = Finger> {
        let fraction = |value: i32, (low, high): (i32, i32)| {
            let range = (high - low).max(1);
            ((value - low) as f32 / range as f32).clamp(0.0, 1.0)
        };
        let slots = self.reported.iter().enumerate();
        slots
            .filter(|(_, slot)| slot.down)
            .map(move |(index, slot)| Finger {
                slot: index,
                x: fraction(slot.x, self.x),
                y: fraction(slot.y, self.y),
            })
    }
}

#[cfg(test)]
mod tests {
    use evdev::{AbsoluteAxisEvent, SynchronizationEvent};

    use super::*;

    fn send(tracker: &mut Tracker, axis: AbsoluteAxisCode, value: i32) {
        let event = AbsoluteAxisEvent::new(axis, value);
        assert!(!tracker.take(EventSummary::AbsoluteAxis(event, axis, value)));
    }

    fn report(tracker: &mut Tracker) {
        let code = SynchronizationCode::SYN_REPORT;
        let event = SynchronizationEvent::new(code, 0);
        assert!(tracker.take(EventSummary::Synchronization(event, code, 0)));
    }

    #[test]
    fn sees_a_finger_that_was_already_down() {
        let mut tracker = Tracker::with((0, 100), (0, 200), 2);
        send(&mut tracker, AbsoluteAxisCode::ABS_MT_POSITION_X, 50);
        report(&mut tracker);
        assert_eq!(tracker.fingers().count(), 1);
        send(&mut tracker, AbsoluteAxisCode::ABS_MT_TRACKING_ID, -1);
        report(&mut tracker);
        assert_eq!(tracker.fingers().count(), 0);
    }

    #[test]
    fn follows_two_fingers() {
        let mut tracker = Tracker::with((0, 100), (0, 200), 2);
        send(&mut tracker, AbsoluteAxisCode::ABS_MT_TRACKING_ID, 7);
        send(&mut tracker, AbsoluteAxisCode::ABS_MT_POSITION_X, 50);
        send(&mut tracker, AbsoluteAxisCode::ABS_MT_POSITION_Y, 50);
        assert_eq!(tracker.fingers().count(), 0, "not before the report");
        send(&mut tracker, AbsoluteAxisCode::ABS_MT_SLOT, 1);
        send(&mut tracker, AbsoluteAxisCode::ABS_MT_TRACKING_ID, 8);
        send(&mut tracker, AbsoluteAxisCode::ABS_MT_POSITION_X, 100);
        report(&mut tracker);
        let finger = |slot, x, y| Finger { slot, x, y };
        let fingers: Vec<_> = tracker.fingers().collect();
        assert_eq!(fingers, [finger(0, 0.5, 0.25), finger(1, 1.0, 0.0)]);

        send(&mut tracker, AbsoluteAxisCode::ABS_MT_SLOT, 0);
        send(&mut tracker, AbsoluteAxisCode::ABS_MT_TRACKING_ID, -1);
        // A slot the panel did not announce must not end the program.
        send(&mut tracker, AbsoluteAxisCode::ABS_MT_SLOT, 9);
        send(&mut tracker, AbsoluteAxisCode::ABS_MT_POSITION_X, 1);
        report(&mut tracker);
        let fingers: Vec<_> = tracker.fingers().collect();
        assert_eq!(fingers, [finger(1, 1.0, 0.0)]);
    }
}
