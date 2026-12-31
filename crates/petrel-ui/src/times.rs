// SPDX-License-Identifier: GPL-3.0-or-later
//! Frame times, counted only while something moves.

use std::time::Duration;

pub struct Times {
    period: f64,
    shown: usize,
    missed: usize,
    longest: f64,
    cpu: Vec<f32>,
    gpu: Vec<f32>,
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
        }
    }

    /// A picture was shown, this many seconds after the one before in the same movement.
    pub fn shown(&mut self, passed: f64) {
        self.shown += 1;
        self.missed += ((passed / self.period).round() as usize).saturating_sub(1);
        self.longest = self.longest.max(passed);
    }

    /// The CPU's time for a picture, and the GPU's for an earlier one, in milliseconds.
    pub fn drawn(&mut self, cpu: Duration, gpu: Option<f32>) {
        self.cpu.push(cpu.as_secs_f32() * 1000.0);
        self.gpu.extend(gpu);
    }

    pub fn summary(&self) -> String {
        let all = self.shown + self.missed;
        let part = 100.0 * self.missed as f64 / all.max(1) as f64;
        format!(
            "{} frames while moving, {} missed ({part:.2}%), longest {:.1} ms\nCPU: {}\nGPU: {}",
            self.shown,
            self.missed,
            self.longest * 1000.0,
            spread(&self.cpu),
            spread(&self.gpu)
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
}
