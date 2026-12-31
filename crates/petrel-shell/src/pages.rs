// SPDX-License-Identifier: GPL-3.0-or-later
//! What is inside the apps.

use petrel_motion::Spring;
use petrel_render::{Align, Color, Icon, Look, Painter, Rect, rgb};

use crate::calculator::Calculator;
use crate::settings::Settings;
use crate::{BOLD, FOAM, HEAVY, INK, MARGIN, MEDIUM, WIDTH, faded, icons, mix, part, time};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum App {
    Clock,
    Calculator,
    Settings,
}

pub(crate) const APPS: [App; 3] = [App::Clock, App::Calculator, App::Settings];

impl App {
    pub fn name(self) -> &'static str {
        match self {
            Self::Clock => "Clock",
            Self::Calculator => "Calculator",
            Self::Settings => "Settings",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Clock => icons::CLOCK,
            Self::Calculator => icons::CALCULATOR,
            Self::Settings => icons::SETTINGS,
        }
    }

    pub fn color(self) -> Color {
        match self {
            Self::Clock => rgb(0x1B5263, 1.0),
            Self::Calculator => rgb(0xB9654B, 1.0),
            Self::Settings => rgb(0x4B5F8A, 1.0),
        }
    }
}

#[derive(Default)]
struct Stopwatch {
    since: Option<f64>,
    before: f64,
}

impl Stopwatch {
    fn elapsed(&self, now: f64) -> f64 {
        self.before + self.since.map_or(0.0, |since| (now - since).max(0.0))
    }
}

/// "04:07.3", and with hours after the first one.
fn stopped(seconds: f64) -> String {
    let tenths = (seconds * 10.0) as u64;
    let (minutes, rest) = (tenths / 600, tenths % 600);
    let (second, tenth) = (rest / 10, rest % 10);
    if minutes < 60 {
        format!("{minutes:02}:{second:02}.{tenth}")
    } else {
        let (hours, minutes) = (minutes / 60, minutes % 60);
        format!("{hours}:{minutes:02}:{second:02}.{tenth}")
    }
}

const START: char = 's';
const RESET: char = 'r';
const KEYS: [[char; 4]; 5] = [
    ['C', '(', ')', '÷'],
    ['7', '8', '9', '×'],
    ['4', '5', '6', '−'],
    ['1', '2', '3', '+'],
    ['0', '.', '<', '='],
];
const KEY_GAP: f32 = 10.0;
const KEY_W: f32 = (WIDTH - MARGIN * 2.0 - KEY_GAP * 3.0) / 4.0;
const KEY_H: f32 = 80.0;
const KEYS_Y: f32 = 370.0;

fn keys(app: App, settings: &Settings) -> Vec<(char, Rect)> {
    match app {
        App::Clock => {
            let w = (WIDTH - MARGIN * 2.0 - KEY_GAP) / 2.0;
            let button = |i: f32| Rect::new(MARGIN + i * (w + KEY_GAP), 700.0, w, 84.0);
            vec![(RESET, button(0.0)), (START, button(1.0))]
        }
        App::Calculator => (0..20)
            .map(|i| {
                let (column, row) = (i % 4, i / 4);
                let x = MARGIN + column as f32 * (KEY_W + KEY_GAP);
                let y = KEYS_Y + row as f32 * (KEY_H + KEY_GAP);
                (KEYS[row][column], Rect::new(x, y, KEY_W, KEY_H))
            })
            .collect(),
        App::Settings => settings.keys(),
    }
}

pub(crate) struct Pages {
    pub settings: Settings,
    stopwatch: Stopwatch,
    calculator: Calculator,
    /// Names and values, measured on this phone.
    pub readings: Vec<(String, String)>,
    pressed: char,
    press: Spring,
}

impl Pages {
    pub fn new() -> Self {
        Self {
            settings: Settings::new(),
            stopwatch: Stopwatch::default(),
            calculator: Calculator::default(),
            readings: Vec::new(),
            pressed: ' ',
            press: Spring::new(0.0, 0.14, 1.0),
        }
    }

    pub fn advance(&mut self, dt: f64) -> bool {
        self.press.advance(dt);
        self.press.settled(0.01);
        self.settings.advance(dt) | (self.press.value() != self.press.target())
    }

    /// Whether the app changes by itself, all the time.
    pub fn runs(&self, app: App) -> bool {
        app == App::Clock && self.stopwatch.since.is_some()
    }

    pub fn hit(&self, app: App, x: f32, y: f32) -> Option<char> {
        let near = |(_, r): &(char, Rect)| r.grow(KEY_GAP / 2.0).contains(x, y);
        keys(app, &self.settings)
            .into_iter()
            .find(near)
            .map(|(key, _)| key)
    }

    pub fn press(&mut self, key: char) {
        self.pressed = key;
        self.press.jump(1.0);
    }

    pub fn let_go(&mut self) {
        self.press.set_target(0.0);
    }

    pub fn tap(&mut self, app: App, key: char, now: f64) {
        match (app, key) {
            (App::Clock, START) => {
                let watch = &mut self.stopwatch;
                match watch.since {
                    Some(_) => {
                        watch.before = watch.elapsed(now);
                        watch.since = None;
                    }
                    None => watch.since = Some(now),
                }
            }
            (App::Clock, _) => self.stopwatch = Stopwatch::default(),
            (App::Calculator, key) => self.calculator.press(key),
            (App::Settings, key) => self.settings.tap(key),
        }
    }

    pub fn draw(&self, p: &mut Painter, app: App, switches: [f32; 3], now: f64, wall: Option<i64>) {
        let ink = if switches[0] > 0.5 { FOAM } else { INK };
        if app != App::Settings {
            p.text(26.0, 122.0, app.name(), 40.0, HEAVY, ink, Align::Left);
        }
        match app {
            App::Clock => self.clock(p, ink, now, wall),
            App::Calculator => self.calculate(p, ink),
            App::Settings => {
                let pressed = (self.pressed, self.press.value() as f32);
                self.settings
                    .draw(p, ink, switches, pressed, &self.readings);
            }
        }
    }

    fn button(
        &self,
        p: &mut Painter,
        key: char,
        r: Rect,
        fill: Color,
        draw: impl Fn(&mut Painter),
    ) {
        let down = if key == self.pressed {
            self.press.value() as f32
        } else {
            0.0
        };
        p.group((0.0, 0.0), 1.0 - down * 0.06, r.center(), 1.0, |p| {
            let fill = mix(fill, rgb(0x2C7F86, 1.0), down * 0.35);
            p.shape(r, Look::paint(fill, 26.0));
            draw(p);
        });
    }

    fn clock(&self, p: &mut Painter, ink: Color, now: f64, wall: Option<i64>) {
        let soft = faded(ink, 0.7);
        match wall {
            Some(wall) => {
                let long = self.settings.long_hours();
                let text = format!("{}:{:02}", time::minute(wall, long), wall.rem_euclid(60));
                digits(p, 26.0, 236.0, &text, 78.0, ink);
                let half = if long { "" } else { time::half(wall) };
                let day = format!("{} {}{half}", time::weekday(wall), time::day(wall));
                p.text(28.0, 272.0, &day, 20.0, MEDIUM, soft, Align::Left);
            }
            None => p.text(
                28.0,
                236.0,
                "The time is not set",
                22.0,
                MEDIUM,
                soft,
                Align::Left,
            ),
        }
        p.text(28.0, 560.0, "Stopwatch", 20.0, MEDIUM, soft, Align::Left);
        let elapsed = self.stopwatch.elapsed(now);
        digits(p, 26.0, 640.0, &stopped(elapsed), 78.0, ink);
        let running = self.stopwatch.since.is_some();
        for (key, r) in keys(App::Clock, &self.settings) {
            let (label, fill, tone) = match (key, running) {
                (RESET, _) => ("Reset", faded(ink, 0.10), ink),
                (_, true) => ("Stop", rgb(0xFF7A4D, 1.0), INK),
                _ => ("Start", rgb(0x2C7F86, 1.0), FOAM),
            };
            self.button(p, key, r, fill, |p| {
                let (x, y) = r.center();
                p.text(x, y + 7.0, label, 20.0, BOLD, tone, Align::Center);
            });
        }
    }

    fn calculate(&self, p: &mut Painter, ink: Color) {
        let right = WIDTH - 28.0;
        // The largest size at which the line still fits.
        let mut line = |text: &str, y: f32, sizes: &[f32], color| {
            let fits = |p: &mut Painter, size: f32| p.width(text, size, BOLD) < WIDTH - 56.0;
            let size = sizes.iter().copied().find(|&size| fits(p, size));
            let size = size.unwrap_or(sizes[sizes.len() - 1]);
            p.text(right, y, text, size, BOLD, color, Align::Right);
        };
        let typed = match self.calculator.typed() {
            "" => "0",
            typed => typed,
        };
        line(typed, 262.0, &[64.0, 48.0, 36.0, 27.0, 20.0, 13.0], ink);
        if let Some(result) = self.calculator.result() {
            line(&result, 318.0, &[34.0, 26.0], faded(ink, 0.6));
        }
        for (key, r) in keys(App::Calculator, &self.settings) {
            let (fill, tone) = match key {
                '=' => (rgb(0xB9654B, 1.0), FOAM),
                '÷' | '×' | '−' | '+' => (faded(ink, 0.17), ink),
                _ => (faded(ink, 0.08), ink),
            };
            self.button(p, key, r, fill, |p| {
                let (x, y) = r.center();
                if key == '<' {
                    p.icon(x, y, icons::DELETE, 30.0, tone);
                } else {
                    let label = key.encode_utf8(&mut [0; 4]).to_owned();
                    p.text(x, y + 10.0, &label, 30.0, MEDIUM, tone, Align::Center);
                }
            });
        }
    }
}

/// Digits that all take the same room, so that a running clock stands still.
fn digits(p: &mut Painter, x: f32, y: f32, text: &str, size: f32, color: Color) {
    let wide = p.width("0", size, HEAVY).max(p.width("4", size, HEAVY));
    let mut x = x;
    for c in text.chars() {
        let mut buffer = [0; 4];
        let c = c.encode_utf8(&mut buffer);
        let room = if c.as_bytes()[0].is_ascii_digit() {
            wide * 0.97
        } else {
            p.width(c, size, HEAVY)
        };
        p.text(x + room / 2.0, y, c, size, HEAVY, color, Align::Center);
        x += room;
    }
}

/// How much of the page can be seen while its app opens.
pub(crate) fn visible(open: f32) -> f32 {
    crate::ease(part(open, 0.04, 0.34))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stopwatch() {
        let mut pages = Pages::new();
        pages.tap(App::Clock, START, 10.0);
        assert!(pages.runs(App::Clock));
        assert_eq!(stopped(pages.stopwatch.elapsed(77.35)), "01:07.3");
        pages.tap(App::Clock, START, 20.0);
        pages.tap(App::Clock, START, 100.0);
        assert_eq!(stopped(pages.stopwatch.elapsed(101.0)), "00:11.0");
        pages.tap(App::Clock, RESET, 102.0);
        assert!(!pages.runs(App::Clock));
        assert_eq!(stopped(pages.stopwatch.elapsed(500.0)), "00:00.0");
        assert_eq!(stopped(3_723.4), "1:02:03.4");
    }

    #[test]
    fn keys_do_not_overlap_and_leave_the_edge_free() {
        for app in APPS {
            let keys = keys(app, &Settings::new());
            for (i, (_, a)) in keys.iter().enumerate() {
                assert!(a.y + a.h <= crate::HEIGHT - crate::EDGE);
                for (_, b) in &keys[..i] {
                    let apart = a.x >= b.x + b.w
                        || b.x >= a.x + a.w
                        || a.y >= b.y + b.h
                        || b.y >= a.y + a.h;
                    assert!(apart);
                }
            }
        }
    }
}
