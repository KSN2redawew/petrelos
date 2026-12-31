// SPDX-License-Identifier: GPL-3.0-or-later
//! PetrelOS options on the kernel command line, all named `petrel.*`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use rustix::time::{ClockId, Timespec, clock_settime};

use crate::log::log;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Params {
    /// `petrel.failsafe=SECONDS`: restart if nobody has connected by then, plus the time
    /// progress.rs adds.
    pub failsafe: Option<Duration>,
    /// `petrel.clock=SECONDS`: how far the phone's own clock is behind. It cannot be set, and counts
    /// from an unknown start.
    pub clock: Option<i64>,
}

impl Params {
    pub fn read() -> Self {
        Self::parse(&std::fs::read_to_string("/proc/cmdline").unwrap_or_default())
    }

    fn parse(cmdline: &str) -> Self {
        let mut params = Self::default();
        for word in cmdline.split_whitespace() {
            if let Some(value) = word.strip_prefix("petrel.failsafe=") {
                let seconds = value.parse().ok().filter(|&seconds| seconds > 0);
                params.failsafe = seconds.map(Duration::from_secs);
            } else if let Some(value) = word.strip_prefix("petrel.clock=") {
                params.clock = value.parse().ok();
            }
        }
        params
    }
}

/// After the clock's driver was loaded.
pub fn set_clock(behind: Option<i64>) {
    let Some(behind) = behind else { return };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |now| now.as_secs() as i64);
    let time = Timespec {
        tv_sec: now.saturating_add(behind),
        tv_nsec: 0,
    };
    match clock_settime(ClockId::Realtime, time) {
        Ok(()) => log!("clock: {now} s by itself, {} s now", time.tv_sec),
        Err(error) => log!("clock: {error}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clock() {
        assert_eq!(Params::parse("petrel.clock=1000 x").clock, Some(1000));
        assert_eq!(Params::parse("petrel.clock=soon").clock, None);
    }

    #[test]
    fn failsafe() {
        let parse = |text| Params::parse(text).failsafe;
        assert_eq!(
            parse("ro petrel.failsafe=90 x=1"),
            Some(Duration::from_secs(90))
        );
        assert_eq!(parse("petrel.failsafe=0"), None);
        assert_eq!(parse("petrel.failsafe=soon"), None);
        assert_eq!(parse("quiet"), None);
    }
}
