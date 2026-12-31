// SPDX-License-Identifier: GPL-3.0-or-later
//! A game: a petrel glides over the swell. Hold to dive down the back of a wave, let go to be thrown
//! into the air by the next one. The night comes from behind, and catches whoever is too slow.

use petrel_render::{Align, Color, Look, Rect, mix, rgb};

use crate::apps::App;
use crate::ui::{Feel, Id, Style, Ui, id};
use crate::{BOLD, HEAVY, HEIGHT, MEDIUM, Phase, WIDTH, faded, lerp, part};

const AIR: Id = id("air");
/// In points and seconds.
const GRAVITY: f32 = 420.0;
const DIVE: f32 = 1750.0;
const SLOWEST: f32 = 130.0;
const FASTEST: f32 = 1150.0;
const STEP: f32 = 1.0 / 240.0;

#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Ready,
    Flying,
    Over,
}

pub(crate) struct Glide {
    state: State,
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    /// It is on the water.
    down: bool,
    diving: bool,
    night: f32,
    time: f32,
    left: f32,
    best: u32,
    beat: f32,
    /// Spray where it touched the water: place, speed and age.
    drops: Vec<[f32; 5]>,
    /// Landed well this many times in a row.
    run: u32,
    praise: f64,
}

/// The height of the water, from above. Waves grow with the distance.
fn water(x: f32) -> f32 {
    let grown = 1.0 + (x / 30_000.0).min(0.6);
    let long = (x * 0.0093).sin() * 62.0;
    let slow = (x * 0.0041 + 1.3).sin() * 30.0;
    560.0 + (long + slow) * grown
}

fn slope(x: f32) -> f32 {
    (water(x + 1.0) - water(x - 1.0)) / 2.0
}

impl Glide {
    pub fn new() -> Self {
        Self {
            state: State::Ready,
            x: 0.0,
            y: water(0.0) - 120.0,
            vx: 260.0,
            vy: 0.0,
            down: false,
            diving: false,
            night: -900.0,
            time: 0.0,
            left: 0.0,
            best: 0,
            beat: 0.0,
            drops: Vec::new(),
            run: 0,
            praise: -9.0,
        }
    }

    fn start(&mut self) {
        let best = self.best;
        *self = Self::new();
        self.best = best;
        self.state = State::Flying;
    }

    fn score(&self) -> u32 {
        (self.x / 20.0) as u32
    }

    /// One small step. Returns how hard it touched the water, if it just did.
    fn step(&mut self) -> Option<f32> {
        let pull = if self.diving { DIVE } else { GRAVITY };
        self.time += STEP;
        self.vy += pull * STEP;
        self.x += self.vx * STEP;
        self.y += self.vy * STEP;
        let surface = water(self.x) - 9.0;
        let mut hit = None;
        if self.y >= surface {
            self.y = surface;
            let steep = slope(self.x);
            let long = 1.0_f32.hypot(steep);
            // Only the speed along the water stays, so a good landing follows the slope.
            let along = (self.vx + self.vy * steep) / long;
            let into = (self.vy - self.vx * steep) / long;
            if !self.down {
                hit = Some(into);
            }
            self.down = true;
            // Pressed into a wave that rises, it ploughs through the water.
            let drag = if self.diving && steep < -0.05 {
                1.1
            } else {
                0.08
            };
            let along = along * (1.0 - drag * STEP);
            self.vx = along / long;
            self.vy = along * steep / long;
        } else if self.y < surface - 3.0 {
            self.down = false;
        }
        self.vx = self.vx.clamp(SLOWEST, FASTEST);
        // The night hurries more and more.
        self.night += (150.0 + self.time * 2.6).min(520.0) * STEP;
        self.night = self.night.max(self.x - 1100.0);
        hit
    }

    fn advance(&mut self, ui: &mut Ui) {
        self.left += (ui.dt() as f32).min(0.05);
        while self.left >= STEP {
            self.left -= STEP;
            if let Some(hard) = self.step() {
                let speed = self.vx.hypot(self.vy);
                let good = hard < speed * 0.22 && slope(self.x) > 0.05;
                if good {
                    self.run += 1;
                    self.praise = ui.now();
                    let more = 1.0 + 0.05 * self.run.min(4) as f32;
                    self.vx *= more;
                    self.vy *= more;
                    ui.feel(Feel::Tick);
                } else if hard > 260.0 {
                    self.run = 0;
                }
                for i in 0..(hard / 40.0).clamp(3.0, 12.0) as usize {
                    let side = (i as f32 * 2.399).sin();
                    let up = 60.0 + (i as f32 * 1.7).cos().abs() * hard.min(420.0) * 0.5;
                    self.drops
                        .push([self.x, self.y, self.vx * 0.6 + side * 90.0, -up, 0.0]);
                }
            }
            for drop in &mut self.drops {
                drop[0] += drop[2] * STEP;
                drop[1] += drop[3] * STEP;
                drop[3] += 620.0 * STEP;
                drop[4] += STEP;
            }
        }
        self.drops.retain(|drop| drop[4] < 0.7);
        if self.night > self.x {
            self.state = State::Over;
            self.best = self.best.max(self.score());
            ui.feel(Feel::Heavy);
        }
    }

    fn world(&mut self, ui: &mut Ui) {
        // The camera moves back when the bird is fast or high.
        let high = (water(self.x) - self.y).max(0.0);
        let far = 1.0 + part(self.vx, 300.0, FASTEST) * 0.45 + part(high, 150.0, 900.0) * 0.7;
        let zoom = 1.0 / ui.to(id("zoom"), far, 0.9, 1.0);
        let dark = part(self.night, self.x - 1000.0, self.x);
        let dark = ui.to(id("dark"), dark, 0.5, 1.0);
        let shade = |day: u32, night: u32| mix(rgb(day, 1.0), rgb(night, 1.0), dark);
        let sky = [
            shade(0x2F7FA8, 0x060C1C),
            shade(0x74B3C6, 0x12233F),
            shade(0xF4D9A8, 0x3A3550),
        ];
        for i in 0..124 {
            let t = i as f32 / 123.0;
            let color = if t < 0.55 {
                mix(sky[0], sky[1], t / 0.55)
            } else {
                mix(sky[1], sky[2], (t - 0.55) / 0.45)
            };
            let tall = 5.0;
            let band = Rect::new(0.0, i as f32 * tall, WIDTH, tall + 0.3);
            ui.p.shape(band, Look::paint(color, 0.0));
        }
        let sun = Rect::new(286.0, 346.0 + dark * 150.0, 58.0, 58.0);
        ui.p.shape(sun.grow(16.0), Look::paint(rgb(0xFFF0CC, 0.16), 45.0));
        ui.p.shape(sun, Look::paint(rgb(0xFFF0CC, 0.95), 29.0));

        // Two swells in the distance move more slowly.
        for (i, (speed, base, size, day, night)) in [
            (0.10, 505.0, 20.0, 0x7FB6B8, 0x1B2C44),
            (0.24, 545.0, 30.0, 0x4C939E, 0x142539),
        ]
        .into_iter()
        .enumerate()
        {
            let color = shade(day, night);
            let crest =
                |x: f32| base + ((x + self.x * speed) * 0.014 + i as f32 * 2.0).sin() * size;
            columns(ui, crest, color, color);
        }
        let middle = 118.0;
        // The surface keeps its height on the screen while the bird rises above it.
        let floor = 560.0;
        let place = |x: f32, y: f32| {
            (
                (x - self.x) * zoom + middle,
                floor + 40.0 + (y - floor) * zoom,
            )
        };
        let crest = |at: f32| place(0.0, water((at - middle) / zoom + self.x)).1;
        columns(
            ui,
            crest,
            shade(0x14606C, 0x081624),
            shade(0xBFE6DC, 0x4F6E8C),
        );
        for drop in &self.drops {
            let (x, y) = place(drop[0], drop[1]);
            let half = 2.6 * (1.0 - drop[4] / 0.7) + 0.6;
            let r = Rect::new(x - half, y - half, half * 2.0, half * 2.0);
            ui.p.shape(r, Look::paint(rgb(0xE9FAF6, 0.85), half));
        }
        let (x, y) = place(self.x, self.y);
        self.bird(ui, x, y, zoom.max(0.62), shade(0x0A222C, 0xDCE9EE));
        // The edge of the night, when it is close.
        let near = (self.night - self.x) * zoom + middle;
        if near > -260.0 {
            for i in 0..14 {
                let x = near + 60.0 - i as f32 * 22.0;
                let wide = Rect::new(x - WIDTH, 0.0, WIDTH, HEIGHT);
                ui.p.shape(wide, Look::paint(rgb(0x030711, 0.13), 0.0));
            }
        }
    }

    fn bird(&mut self, ui: &mut Ui, x: f32, y: f32, size: f32, color: Color) {
        let angle = self.vy.atan2(self.vx);
        let angle = ui.to(id("angle"), angle, 0.12, 1.0);
        let (sin, cos) = angle.sin_cos();
        let at = |a: f32, b: f32| {
            (
                x + (a * cos - b * sin) * size,
                y + (a * sin + b * cos) * size,
            )
        };
        // Wings folded in a dive, wide open in the air, and a few beats when it climbs slowly.
        let open = if self.diving {
            0.12
        } else if self.down {
            0.45
        } else {
            1.0
        };
        let open = ui.to(id("wings"), open, 0.2, 0.7);
        if self.vy < -20.0 && !self.diving {
            self.beat += ui.dt() as f32 * 15.0;
        }
        let beat = self.beat.sin() * 9.0 * open;
        // Each wing is a fan of strokes from the shoulder over the elbow to the tip.
        for (side, tone) in [(3.0, 0.6), (0.0, 1.0)] {
            let tint = mix(rgb(0x5E8894, 1.0), color, tone);
            let elbow = (
                -4.0 + side - (1.0 - open) * 6.0,
                -10.0 * open - beat * 0.5 - 2.0,
            );
            let tip = (
                -25.0 + side * 1.6 - (1.0 - open) * 4.0,
                -15.0 * open - beat * 1.5 - 1.0,
            );
            for k in 0..4 {
                let k = k as f32;
                let root = (6.0 - k * 4.0 + side, -1.5);
                let middle = (elbow.0 + 2.5 - k * 3.2, elbow.1 + k * 1.1);
                let end = (tip.0 + k * 1.2, tip.1 + k * 0.5);
                ui.p.line(at(root.0, root.1), at(middle.0, middle.1), 4.4 * size, tint);
                ui.p.line(
                    at(middle.0, middle.1),
                    at(end.0, end.1),
                    (3.0 - k * 0.5) * size,
                    tint,
                );
            }
        }
        ui.p.line(at(-9.0, 0.0), at(8.0, 0.0), 9.0 * size, color);
        ui.p.line(at(-9.0, 0.0), at(-19.0, 1.5), 4.5 * size, color);
        ui.p.line(at(11.0, -1.0), at(11.5, -1.0), 7.5 * size, color);
        ui.p.line(at(14.0, 0.0), at(18.0, 1.6), 2.4 * size, rgb(0xE8A24C, 1.0));
    }
}

/// Fills everything below a line that changes from left to right.
fn columns(ui: &mut Ui, crest: impl Fn(f32) -> f32, fill: Color, edge: Color) {
    const WIDE: f32 = 4.0;
    let count = (WIDTH / WIDE) as usize + 1;
    for i in 0..count {
        let x = i as f32 * WIDE;
        let (a, b) = (crest(x), crest(x + WIDE));
        let top = a.max(b);
        let r = Rect::new(x, top, WIDE + 0.4, (HEIGHT - top).max(0.0));
        ui.p.shape(r, Look::paint(fill, 0.0));
        ui.p.line((x, a + 2.0), (x + WIDE, b + 2.0), 5.0, fill);
    }
    for i in 0..count {
        let x = i as f32 * WIDE;
        ui.p.line((x, crest(x)), (x + WIDE, crest(x + WIDE)), 2.4, edge);
    }
}

impl App for Glide {
    fn closed(&mut self) {
        let best = self.best;
        *self = Self {
            best,
            ..Self::new()
        };
    }

    fn show(&mut self, ui: &mut Ui) {
        for s in ui.drag(AIR, Rect::new(0.0, 60.0, WIDTH, HEIGHT - 100.0)) {
            match s.phase {
                Phase::Down => self.diving = self.state == State::Flying,
                Phase::Up | Phase::Cancel => self.diving = false,
                Phase::Move => {}
            }
        }
        // It waits while something is in front of it.
        if self.state == State::Flying && !ui.deaf {
            self.advance(ui);
            ui.keep_moving();
        }
        self.world(ui);
        let foam = rgb(0xF3F8F7, 1.0);
        let flying = f32::from(u8::from(self.state == State::Flying));
        let shown = ui.to(id("score"), flying, 0.4, 1.0);
        ui.group((0.0, 0.0), 1.0, (0.0, 0.0), shown, |ui| {
            let text = format!("{} m", self.score());
            ui.p.text(WIDTH / 2.0, 112.0, &text, 40.0, HEAVY, foam, Align::Center);
            let since = (ui.now() - self.praise) as f32;
            if since < 0.9 && self.run > 0 {
                let words = ["Good", "Smooth", "Great", "Wonderful"];
                let word = words[(self.run as usize - 1).min(3)];
                let color = faded(foam, 1.0 - part(since, 0.5, 0.9));
                let y = 150.0 - since * 14.0;
                ui.p.text(WIDTH / 2.0, y, word, 20.0, BOLD, color, Align::Center);
            }
        });
        let rest = 1.0 - shown;
        ui.group((0.0, (1.0 - rest) * -40.0), 1.0, (0.0, 0.0), rest, |ui| {
            let over = self.state == State::Over;
            let title = if over {
                format!("{} m", self.score())
            } else {
                "Glide".to_owned()
            };
            ui.p.text(WIDTH / 2.0, 188.0, &title, 58.0, HEAVY, foam, Align::Center);
            let text = match (over, self.best) {
                (true, best) if best > self.score() => {
                    format!("The night caught you. Best: {best} m")
                }
                (true, _) => "Your best so far".to_owned(),
                _ => "Hold to dive down a wave, let go to fly".to_owned(),
            };
            ui.p.text(WIDTH / 2.0, 224.0, &text, 16.0, MEDIUM, foam, Align::Center);
        });
        if self.state != State::Flying {
            let r = Rect::new(WIDTH / 2.0 - 92.0, lerp(276.0, 262.0, rest), 184.0, 64.0);
            let label = if self.state == State::Over {
                "Again"
            } else {
                "Fly"
            };
            if ui.button(id("fly"), r, label, Style::Accent) {
                self.start();
                ui.keep_moving();
            }
        }
    }

    fn pose(&mut self, name: &str) {
        if name == "flying" {
            self.start();
            for i in 0..1500 {
                self.diving = slope(self.x) > 0.0 && i > 200;
                self.step();
            }
            self.diving = false;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fly(dives: impl Fn(&Glide) -> bool) -> f32 {
        let mut game = Glide::new();
        game.start();
        while game.night < game.x && game.time < 240.0 {
            game.diving = dives(&game);
            game.step();
            assert!(game.y <= water(game.x) && game.y.is_finite());
        }
        game.x
    }

    #[test]
    fn diving_down_the_waves_is_worth_it() {
        let lazy = fly(|_| false);
        let stubborn = fly(|_| true);
        let good = fly(|game| slope(game.x + game.vx * 0.1) > 0.02);
        println!("never {lazy}, always {stubborn}, well {good}");
        assert!(good > lazy * 1.5 && good > stubborn * 1.5);
    }
}
