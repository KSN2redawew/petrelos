// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns fingers into touches for the shell, or plays a fixed round of gestures.

use std::collections::BTreeMap;

use petrel_input::Finger;
use petrel_shell::{HEIGHT, Phase, Shell, WIDTH};

type Places = BTreeMap<usize, (f32, f32)>;

pub struct Hand {
    play: bool,
    /// When the first round began.
    start: Option<f64>,
    last: Places,
}

/// One gesture: when it starts, how long it takes, from where and to where.
type Gesture = (f64, f64, (f32, f32), (f32, f32));

/// Unlock, open the calculator, close it and open the clock while it still moves, go back to the
/// calculator along the bottom, make cards of both, push them along, open the clock, scroll its cities,
/// close it, pull the controls down, move the brightness there and back, and push the controls away.
const ROUND: [Gesture; 13] = [
    (0.6, 0.16, (200.0, 700.0), (200.0, 420.0)),
    (1.4, 0.05, (153.5, 656.0), (153.5, 656.0)),
    (2.1, 0.12, (200.0, 864.0), (215.0, 640.0)),
    (2.3, 0.05, (64.0, 775.0), (64.0, 775.0)),
    (3.0, 0.16, (120.0, 864.0), (320.0, 860.0)),
    (3.7, 0.50, (200.0, 864.0), (200.0, 690.0)),
    (4.7, 0.20, (300.0, 430.0), (90.0, 430.0)),
    (5.4, 0.05, (200.0, 430.0), (200.0, 430.0)),
    (6.1, 0.15, (200.0, 620.0), (200.0, 420.0)),
    (6.9, 0.12, (200.0, 864.0), (190.0, 640.0)),
    (7.6, 0.25, (300.0, 12.0), (300.0, 330.0)),
    (8.2, 0.40, (240.0, 525.0), (250.0, 525.0)),
    (8.9, 0.16, (200.0, 840.0), (200.0, 560.0)),
];
pub const ROUND_TIME: f64 = 9.7;

impl Hand {
    pub fn new(play: bool) -> Self {
        Self {
            play,
            start: None,
            last: Places::new(),
        }
    }

    /// Tells the shell what changed. True if anything did.
    pub fn guide(
        &mut self,
        shell: &mut Shell,
        fingers: impl Iterator<Item = Finger>,
        now: f64,
    ) -> bool {
        let places: Places = if self.play {
            let start = *self.start.get_or_insert(now);
            played(now - start).into_iter().collect()
        } else {
            fingers
                .map(|finger| (finger.slot, (finger.x * WIDTH, finger.y * HEIGHT)))
                .collect()
        };
        if places == self.last {
            return false;
        }
        for (&slot, &(x, y)) in &self.last {
            if !places.contains_key(&slot) {
                shell.touch(slot, Phase::Up, x, y, now);
            }
        }
        for (&slot, &(x, y)) in &places {
            match self.last.get(&slot) {
                None => {
                    if self.play && slot == 0 {
                        // The lock screen again, as at the start.
                        shell.pose("lock");
                    }
                    shell.touch(slot, Phase::Down, x, y, now);
                }
                Some(&last) if last != (x, y) => shell.touch(slot, Phase::Move, x, y, now),
                _ => {}
            }
        }
        self.last = places;
        true
    }

    /// Forgets all fingers, because the screen was off.
    pub fn forget(&mut self) {
        self.last.clear();
    }
}

fn played(now: f64) -> Option<(usize, (f32, f32))> {
    let time = now % ROUND_TIME;
    ROUND
        .iter()
        .enumerate()
        .find(|(_, (start, length, ..))| (*start..=start + length).contains(&time))
        .map(|(i, &(start, length, from, to))| {
            let t = ((time - start) / length) as f32;
            let between = |a: f32, b: f32| a + (b - a) * t;
            (i, (between(from.0, to.0), between(from.1, to.1)))
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use petrel_render::{Scene, Text};

    const FRAME: f64 = 1.0 / 120.0;

    #[test]
    fn a_round_visits_everything_and_ends_where_it_can_start_again() {
        let (mut shell, mut hand) = (Shell::new(), Hand::new(true));
        let (mut scene, mut text) = (Scene::default(), Text::new());
        let mut seen = Vec::new();
        for frame in 0..(ROUND_TIME / FRAME) as usize {
            let now = frame as f64 * FRAME;
            hand.guide(&mut shell, std::iter::empty(), now);
            shell.set_time(now, Some(1_798_744_500));
            shell.frame(FRAME, &mut scene, &mut text, (1440, 3168));
            let state = shell.showing();
            if seen.last() != Some(&state) {
                seen.push(state);
            }
        }
        let way = "lock home Calculator home Clock Calculator recents Clock home controls home";
        assert_eq!(seen.join(" "), way);
    }

    #[test]
    fn every_finger_counts() {
        let finger = |slot, x| Finger { slot, x, y: 0.5 };
        let (mut shell, mut hand) = (Shell::new(), Hand::new(false));
        assert!(hand.guide(&mut shell, [finger(1, 0.5)].into_iter(), 0.0));
        assert!(hand.guide(
            &mut shell,
            [finger(0, 0.1), finger(1, 0.5)].into_iter(),
            0.1
        ));
        assert!(!hand.guide(
            &mut shell,
            [finger(0, 0.1), finger(1, 0.5)].into_iter(),
            0.2
        ));
        assert!(hand.guide(&mut shell, [finger(0, 0.1)].into_iter(), 0.3));
        assert!(hand.guide(&mut shell, std::iter::empty(), 0.4));
        assert!(!hand.guide(&mut shell, std::iter::empty(), 0.5));
    }
}
