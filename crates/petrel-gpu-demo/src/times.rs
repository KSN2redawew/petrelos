// SPDX-License-Identifier: GPL-3.0-or-later
//! What happened to the frames.

use std::time::Duration;

/// Durations, to say something about all of them.
pub struct Durations(Vec<Duration>);

impl Durations {
    /// Room for `count`, so that measuring does not allocate memory while frames are drawn.
    pub fn new(count: usize) -> Self {
        Self(Vec::with_capacity(count))
    }

    pub fn add(&mut self, time: Duration) {
        self.0.push(time);
    }

    pub fn summary(&mut self) -> String {
        self.0.sort_unstable();
        let Some(&worst) = self.0.last() else {
            return "not measured".to_owned();
        };
        let at = |percent: usize| ms(self.0[(self.0.len() * percent / 100).min(self.0.len() - 1)]);
        let (median, most) = (at(50), at(99));
        format!(
            "{median:.2} ms (median), {most:.2} ms (99%), {:.2} ms (worst)",
            ms(worst)
        )
    }
}

fn ms(time: Duration) -> f64 {
    time.as_secs_f64() * 1000.0
}

/// When frames reached the screen.
pub struct Frames {
    period: Duration,
    first: Option<Duration>,
    last: Option<Duration>,
    pub shown: u32,
    missed: u32,
    longest: Duration,
}

impl Frames {
    pub fn new(hertz: u32) -> Self {
        Self {
            period: Duration::from_secs(1) / hertz.max(1),
            first: None,
            last: None,
            shown: 0,
            missed: 0,
            longest: Duration::ZERO,
        }
    }

    pub fn add(&mut self, at: Duration) {
        self.shown += 1;
        if let Some(last) = self.last {
            let gap = at.saturating_sub(last);
            self.longest = self.longest.max(gap);
            // A gap of two periods means one refresh without a new frame.
            let periods = gap.as_secs_f64() / self.period.as_secs_f64();
            self.missed += (periods.round() as u32).saturating_sub(1);
        }
        self.first.get_or_insert(at);
        self.last = Some(at);
    }

    pub fn summary(&self) -> String {
        let time = self.last.zip(self.first).map(|(last, first)| last - first);
        let time = time.filter(|time| !time.is_zero()).unwrap_or(self.period);
        format!(
            "{} frames shown, {:.1} per second, {} missed ({:.2}%), longest gap {:.1} ms, a refresh is {:.2} ms",
            self.shown,
            f64::from(self.shown.saturating_sub(1)) / time.as_secs_f64(),
            self.missed,
            f64::from(self.missed) * 100.0 / f64::from((self.shown + self.missed).max(1)),
            ms(self.longest),
            ms(self.period),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn counts_missed_frames() {
        let mut frames = Frames::new(100);
        for at in [1000, 1010, 1021, 1050, 1060] {
            frames.add(Duration::from_millis(at));
        }
        assert_eq!((frames.shown, frames.missed), (5, 2));
        assert_eq!(frames.longest, Duration::from_millis(29));
    }

    #[test]
    fn median_and_percentile() {
        let mut times = Durations::new(100);
        assert_eq!(times.summary(), "not measured");
        for ms in (0..100).rev() {
            times.add(Duration::from_millis(ms));
        }
        let expected = "50.00 ms (median), 99.00 ms (99%), 99.00 ms (worst)";
        assert_eq!(times.summary(), expected);
    }
}
