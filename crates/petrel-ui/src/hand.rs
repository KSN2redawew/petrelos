// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns fingers into touches for the shell, or plays a fixed round of gestures.

use std::collections::BTreeMap;

use petrel_input::Finger;
use petrel_shell::{HEIGHT, Phase, Shell, WIDTH};

type Places = BTreeMap<usize, (f32, f32)>;

pub struct Hand {
    play: Option<Round>,
    /// When the first round began.
    start: Option<f64>,
    last: Places,
}

/// One gesture: when it starts, how long it takes, from where and to where.
type Gesture = (f64, f64, (f32, f32), (f32, f32));

#[derive(Clone, Copy)]
pub struct Round {
    pub time: f64,
    gestures: &'static [Gesture],
}

/// Unlock, open the calculator, close it and open the clock while it still moves, go back to the
/// calculator along the bottom, make cards of both, push them along, open the clock, scroll its cities,
/// close it, pull the controls down, move the brightness there and back, and push the controls away.
pub const TOUR: Round = Round {
    time: 9.7,
    gestures: &[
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
    ],
};

/// Unlock, and then open and close apps, each one while the one before still moves.
pub const RUSH: Round = Round {
    time: 4.9,
    gestures: &[
        (0.4, 0.10, (200.0, 700.0), (200.0, 420.0)),
        (0.80, 0.04, (64.0, 775.0), (64.0, 775.0)),
        (0.96, 0.08, (200.0, 864.0), (205.0, 640.0)),
        (1.12, 0.04, (153.5, 656.0), (153.5, 656.0)),
        (1.26, 0.08, (180.0, 864.0), (190.0, 620.0)),
        (1.40, 0.04, (242.5, 775.0), (242.5, 775.0)),
        (1.60, 0.06, (220.0, 864.0), (210.0, 640.0)),
        (1.70, 0.04, (332.0, 775.0), (332.0, 775.0)),
        (1.94, 0.08, (200.0, 864.0), (205.0, 640.0)),
        (2.08, 0.04, (64.0, 656.0), (64.0, 656.0)),
        (2.38, 0.06, (200.0, 864.0), (195.0, 600.0)),
        (2.50, 0.04, (242.5, 656.0), (242.5, 656.0)),
        (2.62, 0.08, (160.0, 864.0), (170.0, 640.0)),
        (2.76, 0.04, (153.5, 775.0), (153.5, 775.0)),
        (3.00, 0.06, (200.0, 864.0), (205.0, 640.0)),
        (3.10, 0.04, (64.0, 775.0), (64.0, 775.0)),
        (3.24, 0.08, (200.0, 864.0), (205.0, 640.0)),
        (3.38, 0.04, (64.0, 775.0), (64.0, 775.0)),
        (3.62, 0.08, (200.0, 864.0), (205.0, 640.0)),
        (3.76, 0.04, (332.0, 656.0), (332.0, 656.0)),
        (3.96, 0.08, (200.0, 864.0), (205.0, 640.0)),
    ],
};

impl Hand {
    pub fn new(play: Option<Round>) -> Self {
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
        let places: Places = if let Some(round) = self.play {
            let start = *self.start.get_or_insert(now);
            played(round, now - start).into_iter().collect()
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
                    if self.play.is_some() && slot == 0 {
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

fn played(round: Round, now: f64) -> Option<(usize, (f32, f32))> {
    let time = now % round.time;
    round
        .gestures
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
        let (mut shell, mut hand) = (Shell::new(), Hand::new(Some(TOUR)));
        let (mut scene, mut text) = (Scene::default(), Text::new());
        let mut seen = Vec::new();
        for frame in 0..(TOUR.time / FRAME) as usize {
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
    fn a_rush_opens_every_app_it_taps() {
        let (mut shell, mut hand) = (Shell::new(), Hand::new(Some(RUSH)));
        let (mut scene, mut text) = (Scene::default(), Text::new());
        let mut seen = Vec::new();
        for frame in 0..(RUSH.time / FRAME) as usize {
            let now = frame as f64 * FRAME;
            hand.guide(&mut shell, std::iter::empty(), now);
            shell.set_time(now, Some(1_798_744_500));
            shell.frame(FRAME, &mut scene, &mut text, (1440, 3168));
            let state = shell.showing();
            if seen.last() != Some(&state) {
                seen.push(state);
            }
        }
        let apps = "Clock Calculator Draw Settings Calendar Monitor Notes Clock Clock Glide";
        let way = apps.replace(' ', " home ");
        assert_eq!(seen.join(" "), format!("lock home {way} home"));
    }

    #[test]
    fn every_finger_counts() {
        let finger = |slot, x| Finger { slot, x, y: 0.5 };
        let (mut shell, mut hand) = (Shell::new(), Hand::new(None));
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
