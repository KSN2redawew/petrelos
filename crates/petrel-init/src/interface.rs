// SPDX-License-Identifier: GPL-3.0-or-later
//! What the interface tells PID 1, by two files.

use std::fs;
use std::path::Path;
use std::time::{Duration, Instant, SystemTime};

/// The program that writes them.
pub const PROGRAM: &str = "petrel-ui";

/// Written once a second while the interface works.
const ALIVE: &str = "/run/petrel/alive";
/// Exists since a finger touched the screen: somebody sees what is on it.
const USED: &str = "/run/petrel/used";

pub fn prepare() {
    if let Err(error) = fs::create_dir_all("/run/petrel") {
        crate::log::log!("interface: {error}");
    }
}

pub fn is_alive() -> bool {
    let written = fs::metadata(ALIVE).and_then(|file| file.modified());
    // The clock may have been set back since: that counts as just now.
    written.is_ok_and(|at| at.elapsed().unwrap_or_default() < Duration::from_secs(4))
}

/// The GPU and the screen are given 5 seconds to answer, and that can happen a few times in a row.
const PATIENCE: Duration = Duration::from_secs(20);

/// Notices when the interface goes silent. Goes by when a sign was seen, not by the clock, which can
/// be set in between.
pub struct Watch {
    sign: Option<SystemTime>,
    seen: Instant,
}

impl Watch {
    pub fn new() -> Self {
        Self {
            sign: None,
            seen: Instant::now(),
        }
    }

    /// True once when the signs stop. Before the first one there is nothing to miss.
    pub fn is_silent(&mut self) -> bool {
        let sign = fs::metadata(ALIVE).and_then(|file| file.modified()).ok();
        self.look(sign, Instant::now())
    }

    fn look(&mut self, sign: Option<SystemTime>, now: Instant) -> bool {
        if sign != self.sign {
            (self.sign, self.seen) = (sign, now);
            return false;
        }
        let silent = sign.is_some() && now.duration_since(self.seen) >= PATIENCE;
        if silent {
            // The next one needs as long to come up.
            self.seen = now;
        }
        silent
    }
}

pub fn is_used() -> bool {
    Path::new(USED).exists()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_silence() {
        let (start, sign) = (Instant::now(), SystemTime::now());
        let after = |seconds| start + Duration::from_secs(seconds);
        let mut watch = Watch::new();
        assert!(!watch.look(None, after(100)), "it never spoke");
        assert!(!watch.look(Some(sign), after(101)));
        assert!(!watch.look(Some(sign), after(120)));
        // The clock was set back.
        let earlier = sign - Duration::from_secs(1000);
        assert!(!watch.look(Some(earlier), after(121)));
        assert!(!watch.look(Some(earlier), after(140)));
        assert!(watch.look(Some(earlier), after(141)));
        assert!(!watch.look(Some(earlier), after(142)), "only once");
    }
}
