// SPDX-License-Identifier: GPL-3.0-or-later
//! Frame times, counted only while something moves.

use std::time::{Duration, Instant};

use petrel_render::SLOTS;

/// So many frames are remembered one by one.
const MOST: usize = 40_000;

pub struct Times {
    period: f64,
    shown: usize,
    missed: usize,
    longest: f64,
    cpu: Vec<f32>,
    gpu: Vec<f32>,
    /// Pictures drawn so far.
    drawn: usize,
    /// Late pictures whose GPU time is not known yet, by number.
    late: Vec<usize>,
    /// The GPU's times for late pictures.
    late_gpu: Vec<f32>,
    /// When the last movement was seen.
    moved: Option<Instant>,
    /// Shown and missed frames until the last call of `second`.
    before: (usize, usize),
}

impl Times {
    pub fn new(hertz: u32) -> Self {
        Self {
            period: 1.0 / f64::from(hertz),
            shown: 0,
            missed: 0,
            longest: 0.0,
            cpu: Vec::new(),
            gpu: Vec::new(),
            drawn: 0,
            late: Vec::new(),
            late_gpu: Vec::new(),
            moved: None,
            before: (0, 0),
        }
    }

    /// How many frames came too late, for people.
    pub fn result(&self) -> String {
        let all = self.shown + self.missed;
        let part = 100.0 * self.missed as f64 / all.max(1) as f64;
        format!("{part:.2}% late of {all}")
    }

    /// The last second in a few words, if anything moved in it.
    pub fn second(&mut self) -> Option<String> {
        let (shown, missed) = (self.shown - self.before.0, self.missed - self.before.1);
        self.before = (self.shown, self.missed);
        // The text itself needs a frame. That alone is no movement.
        (shown > 5).then(|| {
            let gpu = self.gpu.last().copied().unwrap_or(0.0);
            format!("{shown} shown, {missed} late, {gpu:.1} ms")
        })
    }

    pub fn set_rate(&mut self, hertz: u32) {
        self.period = 1.0 / f64::from(hertz);
    }

    /// A picture was shown, this many seconds after the one before in the same movement.
    pub fn shown(&mut self, passed: f64) {
        self.shown += 1;
        self.moved = Some(Instant::now());
        let missed = ((passed / self.period).round() as usize).saturating_sub(1);
        self.missed += missed;
        if missed > 0 {
            self.late.push(self.drawn);
        }
        self.longest = self.longest.max(passed);
    }

    /// The CPU's time for a picture, and the GPU's for the one `SLOTS` before it, in milliseconds.
    pub fn drawn(&mut self, cpu: Duration, gpu: Option<f32>) {
        self.drawn += 1;
        let earlier = self.drawn.saturating_sub(SLOTS);
        if self.late.first().is_some_and(|&late| late <= earlier) && self.late.remove(0) == earlier
        {
            if self.late_gpu.len() >= MOST {
                self.late_gpu.drain(..MOST / 2);
            }
            self.late_gpu.extend(gpu);
        }
        for (times, new) in [
            (&mut self.cpu, Some(cpu.as_secs_f32() * 1000.0)),
            (&mut self.gpu, gpu),
        ] {
            if times.len() >= MOST {
                times.drain(..MOST / 2);
            }
            times.extend(new);
        }
    }

    /// Since when nothing moves. A single picture, as for the clock, is no movement.
    pub fn rest(&self) -> Option<Duration> {
        Some(self.moved?.elapsed())
    }

    pub fn summary(&self) -> String {
        let all = self.shown + self.missed;
        let part = 100.0 * self.missed as f64 / all.max(1) as f64;
        format!(
            "{} frames while moving, {} missed ({part:.2}%), longest {:.1} ms\nCPU: {}\nGPU: {}\n\
             GPU, late frames: {}",
            self.shown,
            self.missed,
            self.longest * 1000.0,
            spread(&self.cpu),
            spread(&self.gpu),
            spread(&self.late_gpu)
        )
    }
}

fn spread(times: &[f32]) -> String {
    if times.is_empty() {
        return "not measured".to_owned();
    }
    let mut sorted = times.to_vec();
    sorted.sort_by(f32::total_cmp);
    let at = |part: f32| sorted[((sorted.len() - 1) as f32 * part) as usize];
    format!(
        "median {:.2} ms, 99% {:.2} ms, longest {:.2} ms",
        at(0.5),
        at(0.99),
        at(1.0)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_missed_frames() {
        let mut times = Times::new(120);
        for passed in [1.0, 1.1, 2.0, 3.9, 0.9] {
            times.shown(passed / 120.0);
        }
        assert_eq!((times.shown, times.missed), (5, 4));
        assert!(times.summary().contains("44.44%"), "{}", times.summary());
    }

    #[test]
    fn knows_what_late_pictures_cost() {
        let mut times = Times::new(120);
        for number in 0..20 {
            // What comes back belongs to an earlier picture.
            let gpu = (number >= SLOTS).then(|| (number - SLOTS) as f32);
            times.drawn(Duration::ZERO, gpu);
            times.shown(if number == 7 || number == 9 { 2.0 } else { 1.0 } / 120.0);
        }
        assert_eq!(times.late_gpu, [7.0, 9.0]);
        assert!(times.late.is_empty());
    }
}
