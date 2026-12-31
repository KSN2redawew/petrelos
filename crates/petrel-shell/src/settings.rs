// SPDX-License-Identifier: GPL-3.0-or-later
//! The settings app. Everything in it takes effect at once.

use petrel_motion::Spring;
use petrel_render::{Align, Color, Look, Painter, Rect, mix, rgb};

use crate::{BOLD, FOAM, HEAVY, INK, MARGIN, MEDIUM, REGULAR, WIDTH, faded, icons};

pub(crate) const SLIDER: Rect = Rect::new(MARGIN, 148.0, WIDTH - MARGIN * 2.0, 66.0);
const TOP: f32 = 230.0;
const ROW: f32 = 60.0;
const TEAL: Color = rgb(0x2C7F86, 1.0);

const RATES: [(char, u32, &str); 2] = [('6', 60, "60 Hz"), ('1', 120, "120 Hz")];
const TIMES: [(char, u64, &str); 3] = [('a', 30, "30 s"), ('b', 60, "1 min"), ('c', 300, "5 min")];
pub(crate) const DARK: char = 'd';
pub(crate) const FRAMES: char = 'f';
pub(crate) const SLOW: char = 'w';
const HOURS: char = 'h';
const EARLIER: char = '-';
const LATER: char = '+';
const ABOUT: char = 'i';
const BACK: char = 'x';

pub(crate) struct Settings {
    pub hertz: u32,
    /// The screen goes off when nobody touched it for this many seconds.
    pub timeout: u64,
    /// Local time, in minutes from UTC.
    pub zone: i64,
    /// 1 for 18:05, 0 for 6:05.
    hours: Spring,
    pub about: bool,
}

fn row(i: usize) -> Rect {
    Rect::new(MARGIN, TOP + i as f32 * ROW, WIDTH - MARGIN * 2.0, ROW)
}

/// Buttons at the right end of a row, from the left: number `i` of `count`.
fn button(line: usize, i: usize, count: usize, w: f32) -> Rect {
    let r = row(line);
    let left = r.x + r.w - (count - i) as f32 * (w + 6.0) + 6.0;
    Rect::new(left, r.y + 9.0, w, ROW - 18.0)
}

impl Settings {
    pub fn new() -> Self {
        Self {
            hertz: 120,
            timeout: 60,
            zone: 0,
            hours: Spring::new(1.0, 0.3, 0.9),
            about: false,
        }
    }

    pub fn long_hours(&self) -> bool {
        self.hours.target() == 1.0
    }

    pub fn advance(&mut self, dt: f64) -> bool {
        self.hours.advance(dt);
        self.hours.settled(0.001);
        self.hours.value() != self.hours.target()
    }

    pub fn keys(&self) -> Vec<(char, Rect)> {
        if self.about {
            return vec![(BACK, Rect::new(8.0, 76.0, 250.0, 64.0))];
        }
        let mut keys: Vec<_> = RATES
            .iter()
            .enumerate()
            .map(|(i, &(key, ..))| (key, button(0, i, RATES.len(), 70.0)))
            .collect();
        let times = TIMES.iter().enumerate();
        keys.extend(times.map(|(i, &(key, ..))| (key, button(1, i, TIMES.len(), 60.0))));
        for (i, key) in [DARK, HOURS, FRAMES, SLOW].into_iter().enumerate() {
            keys.push((key, row(2 + i)));
        }
        keys.push((EARLIER, button(6, 0, 2, 54.0)));
        keys.push((LATER, button(6, 1, 2, 54.0)));
        keys.push((ABOUT, row(7)));
        keys
    }

    /// The switches that the controls have too are not handled here.
    pub fn tap(&mut self, key: char) {
        for (own, hertz, _) in RATES {
            if own == key {
                self.hertz = hertz;
            }
        }
        for (own, seconds, _) in TIMES {
            if own == key {
                self.timeout = seconds;
            }
        }
        match key {
            HOURS => self.hours.set_target(1.0 - self.hours.target()),
            // Some countries are half an hour apart.
            EARLIER => self.zone = (self.zone - 30).max(-12 * 60),
            LATER => self.zone = (self.zone + 30).min(14 * 60),
            ABOUT => self.about = true,
            BACK => self.about = false,
            _ => {}
        }
    }

    /// `switches` are dark apps, frame rate and slow animations: from 0, off, to 1.
    pub fn draw(
        &self,
        p: &mut Painter,
        ink: Color,
        switches: [f32; 3],
        pressed: (char, f32),
        readings: &[(String, String)],
    ) {
        let soft = faded(ink, 0.65);
        if self.about {
            p.icon(34.0, 108.0, icons::BACK, 28.0, ink);
            p.text(58.0, 122.0, "This phone", 40.0, HEAVY, ink, Align::Left);
            for (i, (name, value)) in readings.iter().enumerate() {
                let y = 186.0 + i as f32 * 52.0;
                p.text(28.0, y, name, 18.0, REGULAR, soft, Align::Left);
                p.text(WIDTH - 28.0, y, value, 18.0, BOLD, ink, Align::Right);
                let line = Rect::new(28.0, y + 19.0, WIDTH - 56.0, 1.0);
                p.shape(line, Look::paint(faded(ink, 0.12), 0.0));
            }
            return;
        }
        p.text(26.0, 122.0, "Settings", 40.0, HEAVY, ink, Align::Left);
        let names = [
            "Refresh rate",
            "Screen off after",
            "Dark apps",
            "24-hour clock",
            "Show frame rate",
            "Slow animations",
        ];
        for (i, name) in names.into_iter().enumerate() {
            let y = row(i).center().1 + 6.0;
            p.text(28.0, y, name, 17.0, MEDIUM, ink, Align::Left);
        }
        let zone = zone(self.zone);
        let y = row(6).center().1 + 6.0;
        p.text(28.0, y, "Time zone", 17.0, MEDIUM, ink, Align::Left);
        let left = button(6, 0, 2, 54.0).x - 14.0;
        p.text(left, y, &zone, 17.0, BOLD, soft, Align::Right);
        let y = row(7).center().1 + 6.0;
        p.text(28.0, y, "About this phone", 17.0, MEDIUM, ink, Align::Left);
        p.icon(WIDTH - 36.0, y - 6.0, icons::FORWARD, 24.0, soft);

        let [dark, frames, slow] = switches;
        for (key, r) in self.keys() {
            let down = if key == pressed.0 { pressed.1 } else { 0.0 };
            let on = match key {
                DARK => dark,
                HOURS => self.hours.value() as f32,
                FRAMES => frames,
                SLOW => slow,
                ABOUT => continue,
                _ => {
                    let rate = RATES.iter().find(|rate| rate.0 == key);
                    let time = TIMES.iter().find(|time| time.0 == key);
                    let (label, chosen) = match (rate, time) {
                        (Some(rate), _) => (rate.2, rate.1 == self.hertz),
                        (_, Some(time)) => (time.2, time.1 == self.timeout),
                        _ if key == EARLIER => ("−", false),
                        _ => ("+", false),
                    };
                    let (fill, tone) = if chosen {
                        (TEAL, FOAM)
                    } else {
                        (faded(ink, 0.09 + down * 0.12), ink)
                    };
                    p.group((0.0, 0.0), 1.0 - down * 0.06, r.center(), 1.0, |p| {
                        p.shape(r, Look::paint(fill, 16.0));
                        let (x, y) = r.center();
                        p.text(x, y + 5.5, label, 15.5, BOLD, tone, Align::Center);
                    });
                    continue;
                }
            };
            let track = Rect::new(r.x + r.w - 58.0, r.center().1 - 16.0, 58.0, 32.0);
            let off = faded(ink, 0.18);
            p.shape(track, Look::paint(mix(off, TEAL, on.clamp(0.0, 1.0)), 16.0));
            // The knob stretches a little under the finger.
            let wide = 24.0 + down * 6.0;
            let x = track.x + 4.0 + on * (track.w - 8.0 - wide);
            let knob = Rect::new(x, track.y + 4.0, wide, 24.0);
            p.shape(knob, Look::paint(FOAM, 12.0));
        }
        let note = "Settings are kept until PetrelOS restarts";
        p.text(28.0, 748.0, note, 14.5, REGULAR, soft, Align::Left);
    }
}

fn zone(minutes: i64) -> String {
    let sign = if minutes < 0 { '−' } else { '+' };
    let (hours, rest) = (minutes.abs() / 60, minutes.abs() % 60);
    match (hours, rest) {
        (0, 0) => "UTC".to_owned(),
        (_, 0) => format!("UTC{sign}{hours}"),
        _ => format!("UTC{sign}{hours}:{rest:02}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices() {
        let mut settings = Settings::new();
        for key in ['6', 'c', HOURS, LATER, LATER, LATER] {
            settings.tap(key);
        }
        assert_eq!((settings.hertz, settings.timeout), (60, 300));
        assert!(!settings.long_hours());
        assert_eq!(zone(settings.zone), "UTC+1:30");
        assert_eq!(zone(-210), "UTC−3:30");
        settings.tap(ABOUT);
        assert_eq!(settings.keys().len(), 1);
        settings.tap(BACK);
        assert!(!settings.about);
    }
}
