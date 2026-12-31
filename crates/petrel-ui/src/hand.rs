// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns fingers into touches for the shell, or plays a fixed round of gestures.

use petrel_input::Finger;
use petrel_shell::{HEIGHT, Phase, Shell, WIDTH};

pub struct Hand {
    play: bool,
    /// The finger that counts. Others are ignored until it lifts.
    slot: Option<usize>,
    last: (f32, f32),
}

/// One gesture: when it starts, how long it takes, from where and to where.
type Gesture = (f64, f64, (f32, f32), (f32, f32));

/// Unlock, open and close Messages, pull the controls down, switch a tile twice, move a level, and
/// push the controls away again.
const ROUND: [Gesture; 8] = [
    (0.6, 0.16, (200.0, 700.0), (200.0, 420.0)),
    (1.6, 0.05, (155.0, 788.0), (155.0, 788.0)),
    (2.6, 0.22, (200.0, 862.0), (230.0, 560.0)),
    (3.6, 0.30, (300.0, 12.0), (300.0, 330.0)),
    (4.6, 0.05, (145.0, 728.0), (145.0, 728.0)),
    (5.3, 0.05, (145.0, 728.0), (145.0, 728.0)),
    (6.0, 0.60, (240.0, 435.0), (340.0, 435.0)),
    (7.1, 0.16, (200.0, 820.0), (200.0, 560.0)),
];
const ROUND_TIME: f64 = 8.0;

impl Hand {
    pub fn new(play: bool) -> Self {
        Self {
            play,
            slot: None,
            last: (0.0, 0.0),
        }
    }

    /// The position of the finger that counts, in points.
    pub fn choose(&self, mut fingers: impl Iterator<Item = Finger>) -> Option<(usize, f32, f32)> {
        let finger = match self.slot {
            Some(slot) => fingers.find(|finger| finger.slot == slot),
            None => fingers.next(),
        }?;
        Some((finger.slot, finger.x * WIDTH, finger.y * HEIGHT))
    }

    /// Tells the shell what changed. True if anything did.
    pub fn guide(
        &mut self,
        shell: &mut Shell,
        finger: Option<(usize, f32, f32)>,
        now: f64,
    ) -> bool {
        let finger = if self.play { played(now) } else { finger };
        match (self.slot, finger) {
            (None, Some((slot, x, y))) => {
                if self.play && slot == 0 {
                    // The lock screen again, as at the start.
                    shell.pose("lock");
                }
                self.slot = Some(slot);
                self.last = (x, y);
                shell.touch(Phase::Down, x, y, now);
            }
            (Some(_), Some((_, x, y))) => {
                if (x, y) == self.last {
                    return false;
                }
                self.last = (x, y);
                shell.touch(Phase::Move, x, y, now);
            }
            (Some(_), None) => {
                self.slot = None;
                shell.touch(Phase::Up, self.last.0, self.last.1, now);
            }
            (None, None) => return false,
        }
        true
    }
}

fn played(now: f64) -> Option<(usize, f32, f32)> {
    let time = now % ROUND_TIME;
    ROUND
        .iter()
        .enumerate()
        .find(|(_, (start, length, ..))| (*start..=start + length).contains(&time))
        .map(|(i, &(start, length, from, to))| {
            let t = ((time - start) / length) as f32;
            let between = |a: f32, b: f32| a + (b - a) * t;
            (i, between(from.0, to.0), between(from.1, to.1))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1.0 / 120.0;

    #[test]
    fn a_round_visits_everything_and_ends_where_it_can_start_again() {
        let (mut shell, mut hand) = (Shell::new(), Hand::new(true));
        let mut seen = Vec::new();
        for frame in 0..(ROUND_TIME / FRAME) as usize {
            let now = frame as f64 * FRAME;
            hand.guide(&mut shell, None, now);
            shell.advance(FRAME);
            let state = shell.showing();
            if seen.last() != Some(&state) {
                seen.push(state);
            }
        }
        assert_eq!(seen, ["lock", "home", "app", "home", "controls", "home"]);
    }

    #[test]
    fn only_the_first_finger_counts() {
        let finger = |slot, x| Finger { slot, x, y: 0.5 };
        let (mut shell, mut hand) = (Shell::new(), Hand::new(false));
        let first = hand.choose([finger(1, 0.5)].into_iter());
        assert!(hand.guide(&mut shell, first, 0.0));
        let both = hand.choose([finger(0, 0.1), finger(1, 0.5)].into_iter());
        assert_eq!(both.unwrap().0, 1);
        assert!(!hand.guide(&mut shell, both, FRAME));
        let other = hand.choose([finger(0, 0.1)].into_iter());
        assert_eq!(other, None);
        assert!(hand.guide(&mut shell, other, 2.0 * FRAME));
    }
}
