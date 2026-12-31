// SPDX-License-Identifier: GPL-3.0-or-later
//! The controls that come down from the top.
//!
//! One idea throughout: light is what is on. A tile lights up from the point that was touched, tiles
//! next to each other that are on join into one shape, and a level is light up to the finger.

use petrel_motion::{Spring, rubber_band};
use petrel_render::{Align, Color, Drop, Icon, Light, Look, Painter, Rect, rgb};

use crate::{
    BOLD, DATE, FOAM, HEIGHT, INK, MARGIN, MEDIUM, REGULAR, WIDTH, faded, icons, lerp, part,
};

const LIT: Color = rgb(0xF4F8F6, 0.93);
const DARK: Color = rgb(0x123A47, 0.62);
const BLUR: f32 = 5.0;

const GAP: f32 = 8.0;
const TILE_W: f32 = (WIDTH - MARGIN * 2.0 - GAP * 3.0) / 4.0;
const TILE_H: f32 = 96.0;
const TILES_Y: f32 = 576.0;
const SLIDER_Y: f32 = 402.0;
const SLIDER_H: f32 = 66.0;
const RADIUS: f32 = 26.0;

const TOGGLES: [(&str, Icon, bool); 8] = [
    ("Wi-Fi", icons::WIFI, true),
    ("Bluetooth", icons::BLUETOOTH, true),
    ("Mobile", icons::MOBILE, false),
    ("Location", icons::LOCATION, false),
    ("Quiet", icons::MOON, true),
    ("Torch", icons::TORCH, false),
    ("Rotate", icons::ROTATE, false),
    ("Saver", icons::SAVER, true),
];
const SLIDERS: [(&str, Icon, f64); 2] = [
    ("Brightness", icons::SUN, 0.64),
    ("Volume", icons::SOUND, 0.36),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Toggle(usize),
    Slider(usize),
}

pub(crate) fn tile(i: usize) -> Rect {
    let (column, row) = ((i % 4) as f32, (i / 4) as f32);
    Rect::new(
        MARGIN + column * (TILE_W + GAP),
        TILES_Y + row * (TILE_H + GAP),
        TILE_W,
        TILE_H,
    )
}

fn track(i: usize) -> Rect {
    let y = SLIDER_Y + i as f32 * (SLIDER_H + 10.0);
    Rect::new(MARGIN, y, WIDTH - MARGIN * 2.0, SLIDER_H)
}

struct Toggle {
    on: bool,
    light: Spring,
    press: Spring,
    /// Where the light comes from.
    from: (f32, f32),
}

struct Slider {
    level: Spring,
    held: Spring,
    /// How far the finger pulls past an end.
    pull: Spring,
}

pub(crate) struct Controls {
    toggles: Vec<Toggle>,
    sliders: Vec<Slider>,
}

impl Controls {
    pub fn new() -> Self {
        let toggles = TOGGLES.iter().enumerate().map(|(i, (_, _, on))| Toggle {
            on: *on,
            light: Spring::new(f64::from(*on), 0.40, 0.74),
            press: Spring::new(0.0, 0.16, 1.0),
            from: tile(i).center(),
        });
        let sliders = SLIDERS.iter().map(|(_, _, level)| Slider {
            level: Spring::new(*level, 0.2, 1.0),
            held: Spring::new(0.0, 0.24, 0.9),
            pull: Spring::new(0.0, 0.3, 0.62),
        });
        Self {
            toggles: toggles.collect(),
            sliders: sliders.collect(),
        }
    }

    pub fn advance(&mut self, dt: f64) -> bool {
        let mut moving = false;
        let toggles = self
            .toggles
            .iter_mut()
            .flat_map(|t| [&mut t.light, &mut t.press]);
        let sliders = self
            .sliders
            .iter_mut()
            .flat_map(|s| [&mut s.level, &mut s.held, &mut s.pull]);
        for spring in toggles.chain(sliders) {
            spring.advance(dt);
            spring.settled(0.001);
            moving |= spring.value() != spring.target() || spring.velocity() != 0.0;
        }
        moving
    }

    pub fn pose(&mut self, name: &str) {
        if name == "joining" {
            self.toggles[5].light.jump(0.62);
            self.toggles[5].from = (tile(5).x + 20.0, tile(5).y + 60.0);
        }
        if name == "sliding" {
            self.sliders[0].held.jump(1.0);
            self.sliders[0].level.jump(0.81);
        }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        let toggle = (0..self.toggles.len()).find(|&i| tile(i).grow(GAP / 2.0).contains(x, y));
        let slider = (0..self.sliders.len()).find(|&i| track(i).grow(5.0).contains(x, y));
        toggle.map(Part::Toggle).or(slider.map(Part::Slider))
    }

    #[cfg(test)]
    pub fn is_on(&self, i: usize) -> bool {
        self.toggles[i].on
    }

    pub fn press(&mut self, i: usize, down: bool) {
        self.toggles[i].press.set_target(f64::from(down));
    }

    pub fn toggle(&mut self, i: usize, x: f32, y: f32) {
        let toggle = &mut self.toggles[i];
        toggle.on = !toggle.on;
        toggle.light.set_target(f64::from(toggle.on));
        toggle.from = (x, y);
    }

    pub fn grab(&mut self, i: usize) -> f64 {
        let slider = &mut self.sliders[i];
        slider.held.set_target(1.0);
        slider.pull.hold(0.0);
        let level = slider.level.value();
        slider.level.hold(level);
        level
    }

    pub fn slide(&mut self, i: usize, from: f64, dx: f64) {
        let level = from + dx / track(i).w as f64;
        let slider = &mut self.sliders[i];
        let within = level.clamp(0.0, 1.0);
        slider.level.set_target(within);
        slider.level.hold(within);
        slider.pull.hold(rubber_band((level - within) * 2.0, 1.0));
    }

    pub fn let_go(&mut self, i: usize) {
        let slider = &mut self.sliders[i];
        let level = slider.level.value();
        slider.level.jump(level);
        slider.held.set_target(0.0);
        slider.pull.release(0.0);
        slider.pull.set_target(0.0);
    }

    /// `pull` is how far down the controls are: 0 away, 1 in place, more when pulled further.
    pub fn draw(&self, p: &mut Painter, pull: f32) {
        // It all hangs from the finger as one piece, and arrives while the picture behind it blurs.
        let q = pull.clamp(0.0, 1.0);
        let drop = (pull.min(1.0) - 1.0) * 250.0 + (pull - 1.0).max(0.0) * 130.0;
        let opacity = part(pull, 0.22, 0.70);
        let scale = lerp(0.93, 1.0, q);
        p.group((0.0, drop), scale, (WIDTH / 2.0, HEIGHT), opacity, |p| {
            // The time arrives in its place first.
            p.group((0.0, 0.0), 1.0, (0.0, 0.0), part(pull, 0.72, 1.0), |p| {
                self.day(p)
            });
            self.playing(p);
            for i in 0..self.sliders.len() {
                self.level(p, i);
            }
            self.tiles(p);
        });
    }

    fn day(&self, p: &mut Painter) {
        p.text(28.0, 176.0, DATE, 19.0, MEDIUM, FOAM, Align::Left);
        let battery = "82%, about 9 hours left";
        let soft = faded(FOAM, 0.76);
        p.text(28.0, 201.0, battery, 17.0, REGULAR, soft, Align::Left);
    }

    fn playing(&self, p: &mut Painter) {
        let cover = Rect::new(28.0, 298.0, 68.0, 68.0);
        let sun = Light::Around {
            x: cover.x + 46.0,
            y: cover.y + 24.0,
            reach: 15.0,
            color: rgb(0xFFD9A0, 1.0),
        };
        p.shape(cover, Look::paint(rgb(0x9C4F3E, 1.0), 18.0).lit(sun));
        p.text(
            112.0,
            327.0,
            "Night crossing",
            18.0,
            BOLD,
            FOAM,
            Align::Left,
        );
        let soft = faded(FOAM, 0.76);
        p.text(112.0, 350.0, "Elin Marsh", 16.0, REGULAR, soft, Align::Left);
        p.icon(306.0, 332.0, icons::PAUSE, 30.0, FOAM);
        p.icon(352.0, 332.0, icons::NEXT, 30.0, FOAM);
    }

    fn level(&self, p: &mut Painter, i: usize) {
        let slider = &self.sliders[i];
        let (name, icon, _) = SLIDERS[i];
        let held = slider.held.value() as f32;
        let pull = slider.pull.value() as f32;
        let level = slider.level.value() as f32;
        // It grows a little under the finger. Pulled past an end, it stretches that way and thins.
        let base = track(i);
        let tall = base.h + held * 6.0 - pull.abs() * 8.0;
        let (left, right) = (pull.min(0.0) * 14.0, pull.max(0.0) * 14.0);
        let r = Rect::new(
            base.x + left,
            base.center().1 - tall / 2.0,
            base.w - left + right,
            tall,
        );
        let edge = r.x + r.w * level;
        let light = Light::UpTo {
            x: edge,
            color: LIT,
        };
        p.shape(r, Look::glass(DARK, RADIUS, BLUR).lit(light));
        // The writing changes colour exactly at the edge of the light.
        let middle = base.center().1;
        let whole = r.grow(4.0);
        let lit = Rect::new(whole.x, whole.y, edge - whole.x, whole.h);
        let unlit = Rect::new(edge, whole.y, whole.x + whole.w - edge, whole.h);
        for (area, color) in [(lit, INK), (unlit, FOAM)] {
            if area.w <= 0.0 {
                continue;
            }
            p.clipped(area, |p| {
                p.icon(base.x + 34.0, middle, icon, 28.0, color);
                p.text(
                    base.x + 62.0,
                    middle + 5.6,
                    name,
                    16.0,
                    MEDIUM,
                    color,
                    Align::Left,
                );
                let percent = format!("{:.0}%", level * 100.0);
                let tone = faded(color, held.clamp(0.0, 1.0));
                let right = base.x + base.w - 22.0;
                p.text(
                    right,
                    middle + 5.6,
                    &percent,
                    16.0,
                    BOLD,
                    tone,
                    Align::Right,
                );
            });
        }
    }

    fn tiles(&self, p: &mut Painter) {
        let shrink = |i: usize| 1.0 - self.toggles[i].press.value() as f32 * 0.05;
        for i in 0..self.toggles.len() {
            let r = tile(i);
            let r = r.scaled(shrink(i), r.center());
            p.shape(r, Look::glass(DARK, RADIUS, BLUR));
        }
        let lights: Vec<Rect> = self
            .toggles
            .iter()
            .enumerate()
            .map(|(i, toggle)| {
                let t = toggle.light.value() as f32;
                let r = tile(i).scaled(shrink(i), tile(i).center());
                // The light starts at the finger, fills the tile, and swells a little past it.
                if t < 1.0 {
                    r.scaled(t.max(0.0), toggle.from)
                } else {
                    r.grow((t - 1.0) * 22.0)
                }
            })
            .collect();
        let drops: Vec<Drop> = lights
            .iter()
            .map(|rect| Drop {
                rect: *rect,
                radius: lerp(40.0, RADIUS, (rect.w / TILE_W).min(1.0)),
            })
            .collect();
        p.fused(&drops, 46.0, LIT, Some(BLUR));
        for (i, toggle) in self.toggles.iter().enumerate() {
            let (name, icon, _) = TOGGLES[i];
            let r = tile(i);
            let x = r.center().0;
            // Dark where the light has reached, bright where it has not.
            let mut write = |area: Rect, color| {
                p.clipped(area, |p| {
                    p.group((0.0, 0.0), shrink(i), r.center(), 1.0, |p| {
                        p.icon(x, r.y + 39.0, icon, 29.0, color);
                        p.text(x, r.y + 75.0, name, 13.5, MEDIUM, color, Align::Center);
                    });
                });
            };
            let light = lights[i];
            let full = light.w >= r.w * 0.97;
            if !full {
                write(r, FOAM);
            }
            if toggle.light.value() > 0.02 {
                write(if full { r } else { light }, INK);
            }
        }
    }
}
