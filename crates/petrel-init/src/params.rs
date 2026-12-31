// SPDX-License-Identifier: GPL-3.0-or-later
//! PetrelOS options on the kernel command line, all named `petrel.*`.

use std::time::Duration;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Params {
    /// `petrel.failsafe=SECONDS`: restart if nobody has connected by then, plus the time
    /// progress.rs adds.
    pub failsafe: Option<Duration>,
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
            }
        }
        params
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
