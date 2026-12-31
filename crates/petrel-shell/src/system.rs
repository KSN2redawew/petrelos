// SPDX-License-Identifier: GPL-3.0-or-later
//! What all of the interface shares: the settings, and what goes on in the background.

use petrel_render::{Color, Land, rgb};

/// The colours to choose from for what stands out.
pub(crate) const ACCENTS: [(&str, u32); 6] = [
    ("Sea", 0x2C7F86),
    ("Ember", 0xC8593A),
    ("Moss", 0x55803C),
    ("Dusk", 0x6460B4),
    ("Sand", 0xA87A28),
    ("Berry", 0xB04A72),
];
pub(crate) const LANDS: [(&str, Land); 3] = [
    ("Swells", Land::Swells),
    ("Mountains", Land::Mountains),
    ("Air", Land::Air),
];
/// Hours that show each light best, for wallpapers that do not follow the day.
pub(crate) const LIGHTS: [(&str, f32); 5] = [
    ("Dawn", 6.3),
    ("Morning", 8.7),
    ("Noon", 13.0),
    ("Sunset", 19.0),
    ("Night", 0.6),
];
pub(crate) const RATES: [(&str, u32); 2] = [("60 Hz", 60), ("120 Hz", 120)];
pub(crate) const TIMES: [(&str, u64); 4] = [
    ("30 s", 30),
    ("1 min", 60),
    ("5 min", 300),
    ("30 min", 1800),
];
pub(crate) const PACES: [(&str, f64); 3] = [("Calm", 0.72), ("Normal", 1.0), ("Quick", 1.45)];

/// What the shell asks the phone to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Lock,
    ScreenOff,
    Restart,
    PowerOff,
    /// Measure how smoothly everything moves.
    Measure,
    /// The same, while apps open and close as fast as hands can.
    Rush,
}

/// What the battery's own gauge says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Charge {
    pub percent: u8,
    pub charging: bool,
}

/// Measured on the phone. What it cannot tell is empty.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Health {
    /// How busy each processor core is, from 0 to 1.
    pub cores: Vec<f32>,
    pub graphics: Option<f32>,
    /// Megahertz.
    pub graphics_speed: Option<f32>,
    /// Degrees Celsius.
    pub processor_heat: Option<f32>,
    pub graphics_heat: Option<f32>,
    /// Gigabytes: used, and all there are.
    pub memory: Option<(f32, f32)>,
}

/// Counts down in the background, also while the screen is off.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Timer {
    Off,
    /// Until this time on the clock that never jumps, of this many seconds.
    Runs {
        until: f64,
        whole: f64,
    },
    Paused {
        left: f64,
        whole: f64,
    },
    /// It is over, since this time, and says so until somebody stops it.
    Rings {
        since: f64,
    },
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Stopwatch {
    pub since: Option<f64>,
    pub before: f64,
    /// The time at the end of each lap.
    pub laps: Vec<f64>,
}

impl Stopwatch {
    pub fn elapsed(&self, now: f64) -> f64 {
        self.before + self.since.map_or(0.0, |since| (now - since).max(0.0))
    }

    pub fn toggle(&mut self, now: f64) {
        match self.since {
            Some(_) => {
                self.before = self.elapsed(now);
                self.since = None;
            }
            None => self.since = Some(now),
        }
    }
}

pub(crate) struct System {
    pub brightness: f64,
    pub dark: bool,
    pub stay_on: bool,
    pub frames: bool,
    pub slow: bool,
    /// Shows where the fingers are.
    pub touches: bool,
    pub hertz: u32,
    /// The screen goes off when nobody touched it for this many seconds.
    pub timeout: u64,
    /// Local time, in minutes from UTC.
    pub zone: i64,
    /// 18:05 instead of 6:05.
    pub long_hours: bool,
    pub accent: usize,
    pub land: usize,
    /// One of `LIGHTS`, or `None` to follow the time of day.
    pub light: Option<usize>,
    pub pace: usize,
    pub vibrate: bool,
    /// Whether there is a motor that works.
    pub can_vibrate: bool,
    /// Whether the camera's light works, and whether it is on.
    pub can_light: bool,
    /// Whether smoothness can be measured, and what came out the last time.
    pub can_measure: bool,
    pub measurement: String,
    pub rush: String,
    pub torch: bool,
    pub passcode: Option<String>,
    pub timer: Timer,
    pub stopwatch: Stopwatch,
    /// Seconds since 1970 in local time, if that is known.
    pub wall: Option<i64>,
    /// Names and values for the page about this phone.
    pub readings: Vec<(String, String)>,
    pub health: Health,
    /// How many times it was measured.
    pub measured: u64,
    /// Something shows them.
    pub wants_readings: bool,
    pub wants_health: bool,
    /// Empty as long as nothing measures it. Then no battery is shown.
    pub charge: Option<Charge>,
    pub requests: Vec<Request>,
}

impl System {
    pub fn new() -> Self {
        Self {
            brightness: 0.6,
            dark: false,
            stay_on: false,
            frames: false,
            slow: false,
            touches: false,
            hertz: 120,
            timeout: 60,
            zone: 0,
            long_hours: true,
            accent: 0,
            land: 0,
            light: None,
            pace: 1,
            vibrate: true,
            can_vibrate: false,
            can_light: false,
            can_measure: false,
            measurement: String::new(),
            rush: String::new(),
            torch: false,
            passcode: None,
            timer: Timer::Off,
            stopwatch: Stopwatch::default(),
            wall: None,
            readings: Vec::new(),
            health: Health::default(),
            measured: 0,
            wants_readings: false,
            wants_health: false,
            charge: None,
            requests: Vec::new(),
        }
    }

    pub fn accent(&self) -> Color {
        rgb(ACCENTS[self.accent].1, 1.0)
    }

    /// UTC, if the time is known.
    pub fn utc(&self) -> Option<i64> {
        self.wall.map(|wall| wall - self.zone * 60)
    }

    /// How fast animations go.
    pub fn pace(&self) -> f64 {
        PACES[self.pace].1 * if self.slow { 0.2 } else { 1.0 }
    }

    /// The hour whose light the wallpaper shows, in steps of a few minutes.
    pub fn hour(&self) -> f32 {
        match (self.light, self.wall) {
            (Some(light), _) => LIGHTS[light].1,
            (None, Some(wall)) => (wall.rem_euclid(86_400) / 240) as f32 / 15.0,
            (None, None) => 19.0,
        }
    }

    /// True if the timer just ended.
    pub fn check_timer(&mut self, now: f64) -> bool {
        match self.timer {
            Timer::Runs { until, .. } if now >= until => {
                self.timer = Timer::Rings { since: now };
                true
            }
            _ => false,
        }
    }

    /// What is left of the timer in seconds, if it is on.
    pub fn timer_left(&self, now: f64) -> Option<f64> {
        match self.timer {
            Timer::Runs { until, .. } => Some((until - now).max(0.0)),
            Timer::Paused { left, .. } => Some(left),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopwatch() {
        let mut watch = Stopwatch::default();
        watch.toggle(10.0);
        assert_eq!(watch.elapsed(77.5), 67.5);
        watch.toggle(20.0);
        watch.toggle(100.0);
        assert_eq!(watch.elapsed(101.0), 11.0);
    }

    #[test]
    fn a_timer_ends_once() {
        let mut system = System::new();
        system.timer = Timer::Runs {
            until: 60.0,
            whole: 60.0,
        };
        assert_eq!(system.timer_left(45.0), Some(15.0));
        assert!(!system.check_timer(59.9));
        assert!(system.check_timer(60.0));
        assert!(!system.check_timer(61.0));
        assert_eq!(system.timer, Timer::Rings { since: 60.0 });
    }
}
