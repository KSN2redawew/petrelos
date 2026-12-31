// SPDX-License-Identifier: GPL-3.0-or-later
//! The controls that come down from the top.
//!
//! One idea throughout: light is what is on. A tile lights up from the point that was touched, and a
//! level is light up to the finger. Only what works is here.

use petrel_motion::{Spring, rubber_band};
use petrel_render::{Align, Color, Icon, Light, Look, Painter, Rect, rgb};

use crate::{
    ALERT, BOLD, FOAM, HEIGHT, INK, MARGIN, MEDIUM, Request, WIDTH, faded, icons, lerp, part,
};

const LIT: Color = rgb(0xF4F8F6, 0.93);
/// Light on paper, where white would not show.
const SUNNY: Color = rgb(0xF2B872, 1.0);
const DARK: Color = rgb(0x123A47, 0.62);
const BLUR: f32 = 5.0;

const GAP: f32 = 8.0;
const TILE_W: f32 = (WIDTH - MARGIN * 2.0 - GAP * 3.0) / 4.0;
const TILE_H: f32 = 96.0;
const TILES_Y: f32 = 576.0;
const SLIDER_Y: f32 = 492.0;
const SLIDER_H: f32 = 66.0;
pub(crate) const RADIUS: f32 = 26.0;

pub(crate) const DARK_APPS: usize = 0;
pub(crate) const STAY_ON: usize = 1;
pub(crate) const FRAMES: usize = 2;
pub(crate) const SLOW: usize = 3;
const LOCK: usize = 4;
const SCREEN_OFF: usize = 5;
const RESTART: usize = 6;
const POWER_OFF: usize = 7;
/// The first four stay on or off. The others do something once.
const TILES: [(&str, Icon); 8] = [
    ("Dark apps", icons::MOON),
    ("Stay on", icons::EYE),
    ("Frame rate", icons::PULSE),
    ("Slow", icons::HOURGLASS),
    ("Lock", icons::LOCK),
    ("Screen off", icons::SCREEN),
    ("Restart", icons::RESTART),
    ("Power off", icons::POWER),
];
/// How long a tile that needs a second tap waits for it, in seconds.
const PATIENCE: f64 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Toggle(usize),
    Brightness,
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

pub(crate) const TRACK: Rect = Rect::new(MARGIN, SLIDER_Y, WIDTH - MARGIN * 2.0, SLIDER_H);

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
    brightness: Slider,
    /// The tile that waits for a second tap, and for how long.
    asking: Option<(usize, f64)>,
}

impl Controls {
    pub fn new() -> Self {
        let toggles = (0..TILES.len()).map(|i| Toggle {
            on: false,
            light: Spring::new(0.0, 0.34, 0.9),
            press: Spring::new(0.0, 0.16, 1.0),
            from: tile(i).center(),
        });
        Self {
            toggles: toggles.collect(),
            brightness: Slider {
                level: Spring::new(0.6, 0.2, 1.0),
                held: Spring::new(0.0, 0.24, 0.9),
                pull: Spring::new(0.0, 0.3, 0.62),
            },
            asking: None,
        }
    }

    pub fn advance(&mut self, dt: f64) -> bool {
        let mut moving = false;
        if let Some((i, left)) = &mut self.asking {
            *left -= dt;
            moving = true;
            if *left <= 0.0 {
                self.toggles[*i].light.set_target(0.0);
                self.asking = None;
            }
        }
        let toggles = self
            .toggles
            .iter_mut()
            .flat_map(|t| [&mut t.light, &mut t.press]);
        let bright = &mut self.brightness;
        for spring in toggles.chain([&mut bright.level, &mut bright.held, &mut bright.pull]) {
            spring.advance(dt);
            spring.settled(0.001);
            moving |= spring.value() != spring.target() || spring.velocity() != 0.0;
        }
        moving
    }

    pub fn pose(&mut self, name: &str) {
        match name {
            "lighting" => {
                self.set(DARK_APPS, true);
                self.toggles[STAY_ON].light.jump(0.62);
                self.toggles[STAY_ON].from = (tile(1).x + 20.0, tile(1).y + 60.0);
                self.asking = Some((RESTART, PATIENCE));
                self.toggles[RESTART].light.jump(1.0);
            }
            "sliding" => {
                self.brightness.held.jump(1.0);
                self.brightness.level.jump(0.81);
            }
            _ => {}
        }
    }

    pub fn hit(&self, x: f32, y: f32) -> Option<Part> {
        if TRACK.grow(5.0).contains(x, y) {
            return Some(Part::Brightness);
        }
        (0..TILES.len())
            .find(|&i| tile(i).grow(GAP / 2.0).contains(x, y))
            .map(Part::Toggle)
    }

    /// From 0, off, to 1.
    pub fn light(&self, i: usize) -> f32 {
        self.toggles[i].light.value().clamp(0.0, 1.0) as f32
    }

    pub fn is_on(&self, i: usize) -> bool {
        self.toggles[i].on
    }

    /// Without any movement, for the start.
    pub fn set(&mut self, i: usize, on: bool) {
        self.toggles[i].on = on;
        self.toggles[i].light.jump(f64::from(on));
    }

    pub fn set_brightness(&mut self, level: f64) {
        self.brightness.level.jump(level.clamp(0.0, 1.0));
    }

    pub fn brightness(&self) -> f64 {
        self.brightness.level.value().clamp(0.0, 1.0)
    }

    pub fn press(&mut self, i: usize, down: bool) {
        self.toggles[i].press.set_target(f64::from(down));
    }

    /// A tap on a tile. What cannot be undone needs a second one.
    pub fn toggle(&mut self, i: usize, x: f32, y: f32) -> Option<Request> {
        let request = match i {
            LOCK => return Some(Request::Lock),
            SCREEN_OFF => return Some(Request::ScreenOff),
            RESTART => Some(Request::Restart),
            POWER_OFF => Some(Request::PowerOff),
            _ => None,
        };
        if let Some((waiting, _)) = self.asking.take() {
            if waiting == i {
                return request;
            }
            self.toggles[waiting].light.set_target(0.0);
        }
        let toggle = &mut self.toggles[i];
        toggle.from = (x, y);
        if request.is_some() {
            self.asking = Some((i, PATIENCE));
            toggle.light.set_target(1.0);
        } else {
            toggle.on = !toggle.on;
            toggle.light.set_target(f64::from(toggle.on));
        }
        None
    }

    pub fn grab(&mut self) -> f64 {
        let slider = &mut self.brightness;
        slider.held.set_target(1.0);
        slider.pull.hold(0.0);
        let level = slider.level.value();
        slider.level.hold(level);
        level
    }

    pub fn slide(&mut self, from: f64, dx: f64) {
        let level = from + dx / f64::from(TRACK.w);
        let slider = &mut self.brightness;
        let within = level.clamp(0.0, 1.0);
        slider.level.set_target(within);
        slider.level.hold(within);
        slider.pull.hold(rubber_band((level - within) * 2.0, 1.0));
    }

    pub fn let_go(&mut self) {
        let slider = &mut self.brightness;
        let level = slider.level.value();
        slider.level.jump(level);
        slider.held.set_target(0.0);
        slider.pull.release(0.0);
        slider.pull.set_target(0.0);
    }

    /// `pull` is how far down the controls are: 0 away, 1 in place, more when pulled further.
    pub fn draw(&self, p: &mut Painter, pull: f32, day: &str) {
        // It all hangs from the finger as one piece, and arrives while the picture behind it blurs.
        let q = pull.clamp(0.0, 1.0);
        let drop = (pull.min(1.0) - 1.0) * 250.0 + (pull - 1.0).max(0.0) * 130.0;
        let opacity = part(pull, 0.22, 0.70);
        let scale = lerp(0.93, 1.0, q);
        p.group((0.0, drop), scale, (WIDTH / 2.0, HEIGHT), opacity, |p| {
            // The time arrives in its place first.
            p.group((0.0, 0.0), 1.0, (0.0, 0.0), part(pull, 0.72, 1.0), |p| {
                p.text(28.0, 176.0, day, 19.0, MEDIUM, FOAM, Align::Left)
            });
            self.level(p, TRACK, Look::glass(DARK, RADIUS, BLUR), FOAM);
            self.tiles(p);
        });
    }

    /// The brightness slider, also for the settings. `ink` writes where there is no light.
    pub fn level(&self, p: &mut Painter, base: Rect, look: Look, ink: Color) {
        let slider = &self.brightness;
        let (name, icon) = ("Brightness", icons::SUN);
        let held = slider.held.value() as f32;
        let pull = slider.pull.value() as f32;
        let level = slider.level.value() as f32;
        // It grows a little under the finger. Pulled past an end, it stretches that way and thins.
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
            color: if look.glass.is_some() { LIT } else { SUNNY },
        };
        p.shape(r, look.lit(light));
        // The writing changes colour exactly at the edge of the light.
        let middle = base.center().1;
        let whole = r.grow(4.0);
        let lit = Rect::new(whole.x, whole.y, edge - whole.x, whole.h);
        let unlit = Rect::new(edge, whole.y, whole.x + whole.w - edge, whole.h);
        for (area, color) in [(lit, INK), (unlit, ink)] {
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
        for (i, toggle) in self.toggles.iter().enumerate() {
            let (name, icon) = TILES[i];
            let asking = self.asking.is_some_and(|(waiting, _)| waiting == i);
            let name = if asking { "Tap again" } else { name };
            let base = tile(i);
            let size = 1.0 - toggle.press.value() as f32 * 0.05;
            let r = base.scaled(size, base.center());
            p.shape(r, Look::glass(DARK, RADIUS, BLUR));
            // The light starts at the finger and fills the tile, never more than that.
            let t = (toggle.light.value() as f32).clamp(0.0, 1.0);
            let lit = r.scaled(t, toggle.from);
            if t > 0.01 {
                // Restarting and switching off glow in the colour of a warning, also while it fades.
                let color = if i >= RESTART { ALERT } else { LIT };
                let radius = lerp(40.0, RADIUS, t).min(lit.w / 2.0);
                p.shape(lit, Look::paint(color, radius));
            }
            // Dark where the light has reached, bright where it has not.
            let mut write = |area: Rect, color| {
                p.clipped(area, |p| {
                    p.group((0.0, 0.0), size, base.center(), 1.0, |p| {
                        let x = base.center().0;
                        p.icon(x, base.y + 39.0, icon, 29.0, color);
                        p.text(x, base.y + 75.0, name, 13.0, MEDIUM, color, Align::Center);
                    });
                });
            };
            if t < 0.97 {
                write(r, FOAM);
            }
            if t > 0.02 {
                write(if t < 0.97 { lit } else { r }, INK);
            }
        }
    }
}
