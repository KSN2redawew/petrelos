// SPDX-License-Identifier: GPL-3.0-or-later
//! The lock screen, the home screen, opening an app, and the controls.
//!
//! The state is a few springs. A finger moves them directly, and when it lifts they go on at its speed.
//! Drawing only reads them, so every movement can be caught and turned around at any point.

mod controls;
mod icons;

use petrel_motion::{Spring, VelocityTracker, project, rubber_band};
use petrel_render::{Align, Color, Face, Icon, Look, Painter, Rect, Scene, Text, mix, rgb};

use controls::{Controls, Part};

/// The screen in points. The phone has 1440 x 3168 pixels.
pub const WIDTH: f32 = 396.0;
pub const HEIGHT: f32 = 871.2;
const MARGIN: f32 = 20.0;

const FOAM: Color = rgb(0xF3F8F7, 1.0);
const INK: Color = rgb(0x0A222C, 1.0);
const ALERT: Color = rgb(0xFF7A4D, 1.0);

const REGULAR: Face = Face::new(450, 100);
const MEDIUM: Face = Face::new(560, 100);
const BOLD: Face = Face::new(660, 102);
const HEAVY: Face = Face::new(640, 106);

/// How much speed is kept each millisecond, to tell where a flick is going.
const FLICK: f64 = 0.99;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Down,
    Move,
    Up,
    /// The touch was taken away, so it must not count as a tap or a flick.
    Cancel,
}

fn part(t: f32, from: f32, to: f32) -> f32 {
    ((t - from) / (to - from)).clamp(0.0, 1.0)
}

fn ease(t: f32) -> f32 {
    t * t * (3.0 - 2.0 * t)
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

fn faded(color: Color, opacity: f32) -> Color {
    [color[0], color[1], color[2], color[3] * opacity]
}

struct App {
    name: &'static str,
    icon: Icon,
    color: Color,
    x: f32,
    y: f32,
    badge: Option<&'static str>,
}

const TILE: f32 = 66.0;

fn apps() -> Vec<App> {
    use icons::*;
    let teal = rgb(0x2C7F86, 1.0);
    let deep = rgb(0x1B5263, 1.0);
    let sand = rgb(0xD39A5C, 1.0);
    let clay = rgb(0xB9654B, 1.0);
    let moss = rgb(0x5E8468, 1.0);
    let dusk = rgb(0x4B5F8A, 1.0);
    let grid = [
        ("Photos", PHOTOS, sand),
        ("Music", MUSIC, clay),
        ("Maps", MAP, moss),
        ("Mail", MAIL, dusk),
        ("Calendar", CALENDAR, clay),
        ("Notes", NOTES, sand),
        ("Clock", CLOCK, deep),
        ("Weather", WEATHER, teal),
        ("Settings", SETTINGS, dusk),
    ];
    let dock = [
        ("Phone", PHONE, moss),
        ("Messages", MESSAGE, teal),
        ("Web", WEB, dusk),
        ("Camera", CAMERA, deep),
    ];
    let column = |i: usize| 38.0 + (i % 4) as f32 * 84.7;
    let mut all: Vec<App> = grid
        .into_iter()
        .enumerate()
        .map(|(i, (name, icon, color))| App {
            name,
            icon,
            color,
            x: column(i),
            y: 312.0 + (i / 4) as f32 * 116.0,
            badge: None,
        })
        .collect();
    all.extend(
        dock.into_iter()
            .enumerate()
            .map(|(i, (name, icon, color))| App {
                name,
                icon,
                color,
                x: column(i),
                y: 755.0,
                badge: (name == "Messages").then_some("3"),
            }),
    );
    all
}

const NOTES: [(&str, &str, &str); 3] = [
    ("Ines", "Are we still on for tonight?", "2 min"),
    ("Photos", "14 pictures from today are ready", "1 h"),
    ("Calendar", "The ferry leaves tomorrow at 09:15", "3 h"),
];
const CHATS: [(&str, &str, &str); 6] = [
    ("Ines", "Are we still on for tonight?", "17:40"),
    ("Harbour office", "Your berth is confirmed", "15:12"),
    ("Tomas", "Sent you the pictures", "12:03"),
    ("Mum", "Call me when you are home", "Wed"),
    ("Ferry line", "Boarding opens at 08:45", "Wed"),
    ("Elin", "That song! Send me the name", "Tue"),
];

/// What a finger is doing.
#[derive(Clone, Copy)]
enum Grip {
    Lock { from: f64 },
    Pull { from: f64, part: Option<Part> },
    App { from: f64, dx: f64, dy: f64 },
    Icon(usize),
    Slide { which: usize, from: f64 },
    Home,
}

struct Touch {
    x0: f32,
    y0: f32,
    moved: bool,
    grip: Grip,
    vx: VelocityTracker,
    vy: VelocityTracker,
}

pub struct Shell {
    apps: Vec<App>,
    current: usize,
    /// 0 locked, 1 unlocked.
    lock: Spring,
    /// 0 the icon, 1 the open app.
    open: Spring,
    /// 0 away, 1 the controls are down.
    pull: Spring,
    /// How far the finger has moved an app that is being closed.
    drag_x: Spring,
    drag_y: Spring,
    press: Spring,
    controls: Controls,
    touch: Option<Touch>,
}

impl Default for Shell {
    fn default() -> Self {
        Self::new()
    }
}

impl Shell {
    pub fn new() -> Self {
        Self {
            apps: apps(),
            current: 10,
            lock: Spring::new(0.0, 0.42, 1.0),
            open: Spring::new(0.0, 0.36, 0.88),
            pull: Spring::new(0.0, 0.36, 0.88),
            drag_x: Spring::new(0.0, 0.36, 0.86),
            drag_y: Spring::new(0.0, 0.36, 0.86),
            press: Spring::new(0.0, 0.16, 1.0),
            controls: Controls::new(),
            touch: None,
        }
    }

    /// Moves everything on by `dt` seconds. Returns false once nothing moves any more.
    pub fn advance(&mut self, dt: f64) -> bool {
        let mut moving = self.controls.advance(dt);
        let small = 0.0004;
        for (spring, difference) in [
            (&mut self.lock, small),
            (&mut self.open, small),
            (&mut self.pull, small),
            (&mut self.press, 0.01),
            (&mut self.drag_x, 0.1),
            (&mut self.drag_y, 0.1),
        ] {
            spring.advance(dt);
            moving |= !spring.settled(difference) && spring.velocity() != 0.0
                || spring.value() != spring.target();
        }
        moving
    }

    /// What is in front, or on its way there.
    pub fn showing(&self) -> &'static str {
        if self.pull.target() == 1.0 {
            "controls"
        } else if self.lock.target() == 0.0 {
            "lock"
        } else if self.open.target() == 1.0 {
            "app"
        } else {
            "home"
        }
    }

    /// Goes straight to a state, for screenshots.
    pub fn pose(&mut self, name: &str) -> bool {
        let (lock, open, pull) = match name {
            "lock" => (0.0, 0.0, 0.0),
            "unlocking" => (0.5, 0.0, 0.0),
            "home" => (1.0, 0.0, 0.0),
            "opening" => (1.0, 0.45, 0.0),
            "app" => (1.0, 1.0, 0.0),
            "pulling" => (1.0, 0.0, 0.45),
            "controls" | "joining" | "sliding" => (1.0, 0.0, 1.0),
            "controls-app" => (1.0, 1.0, 1.0),
            _ => return false,
        };
        self.lock.jump(lock);
        self.open.jump(open);
        self.pull.jump(pull);
        self.controls.pose(name);
        true
    }

    pub fn touch(&mut self, phase: Phase, x: f32, y: f32, time: f64) {
        match phase {
            Phase::Down => self.down(x, y, time),
            Phase::Move => self.moved(x, y, time),
            Phase::Up => self.up(time, false),
            Phase::Cancel => self.up(time, true),
        }
    }

    fn down(&mut self, x: f32, y: f32, time: f64) {
        if self.touch.is_some() {
            return;
        }
        let open = self.open.value();
        let grip = if self.pull.target() == 1.0 || self.pull.value() > 0.3 {
            match self.controls.hit(x, y) {
                Some(Part::Slider(which)) if self.pull.value() > 0.8 => {
                    let from = self.controls.grab(which);
                    Grip::Slide { which, from }
                }
                part => {
                    if let Some(Part::Toggle(i)) = part {
                        self.controls.press(i, true);
                    }
                    Grip::Pull {
                        from: self.pull.value(),
                        part,
                    }
                }
            }
        } else if self.lock.target() == 0.0 {
            Grip::Lock {
                from: self.lock.value(),
            }
        } else if y < 60.0 {
            Grip::Pull {
                from: self.pull.value(),
                part: None,
            }
        } else if open > 0.05 && (y > HEIGHT - 70.0 || self.open.target() != open) {
            Grip::App {
                from: open,
                dx: self.drag_x.value(),
                dy: self.drag_y.value(),
            }
        } else if open <= 0.05 {
            let hit = |a: &App| Rect::new(a.x, a.y, TILE, TILE).grow(6.0).contains(x, y);
            match self.apps.iter().position(hit) {
                Some(i) => {
                    if open <= 0.002 {
                        self.current = i;
                    }
                    self.press.set_target(1.0);
                    Grip::Icon(i)
                }
                None => Grip::Home,
            }
        } else {
            return;
        };
        // Catch a moving thing where it is.
        match grip {
            Grip::Lock { from } => self.lock.hold(from),
            Grip::Pull { from, .. } => self.pull.hold(from),
            Grip::App { from, dx, dy } => {
                self.open.hold(from);
                self.drag_x.hold(dx);
                self.drag_y.hold(dy);
            }
            _ => {}
        }
        let (mut vx, mut vy) = (VelocityTracker::new(), VelocityTracker::new());
        vx.add(time, x as f64);
        vy.add(time, y as f64);
        self.touch = Some(Touch {
            x0: x,
            y0: y,
            moved: false,
            grip,
            vx,
            vy,
        });
    }

    fn moved(&mut self, x: f32, y: f32, time: f64) {
        let Some(touch) = &mut self.touch else {
            return;
        };
        touch.vx.add(time, x as f64);
        touch.vy.add(time, y as f64);
        let (mx, my) = ((x - touch.x0) as f64, (y - touch.y0) as f64);
        touch.moved |= mx.hypot(my) > 9.0;
        let past = |v: f64, room: f64| {
            if v > 1.0 {
                1.0 + rubber_band(v - 1.0, room)
            } else if v < 0.0 {
                rubber_band(v, room)
            } else {
                v
            }
        };
        match touch.grip {
            Grip::Lock { from } => self.lock.hold(past(from - my / LOCK_TRAVEL, 0.2)),
            Grip::Pull { from, part } => {
                if let Some(Part::Toggle(i)) = part
                    && touch.moved
                {
                    self.controls.press(i, false);
                }
                self.pull.hold(past(from + my / PULL_TRAVEL, 0.2).max(0.0));
            }
            Grip::App { from, dx, dy } => {
                let v = from + my / 760.0;
                self.open.hold(if v < 0.5 {
                    0.5 - rubber_band(0.5 - v, 0.2)
                } else {
                    v.min(1.0)
                });
                self.drag_x.hold(dx + mx);
                self.drag_y.hold(dy + my.min(0.0) * 0.35);
            }
            Grip::Icon(_) if touch.moved => self.press.set_target(0.0),
            Grip::Home if my > 14.0 && my > mx.abs() => {
                touch.y0 = y;
                touch.grip = Grip::Pull {
                    from: self.pull.value(),
                    part: None,
                };
                self.pull.hold(self.pull.value());
            }
            Grip::Slide { which, from } => self.controls.slide(which, from, mx),
            _ => {}
        }
    }

    fn up(&mut self, time: f64, cancelled: bool) {
        let Some(touch) = self.touch.take() else {
            return;
        };
        let (vx, vy) = if cancelled {
            (0.0, 0.0)
        } else {
            (touch.vx.velocity(time), touch.vy.velocity(time))
        };
        let tapped = !touch.moved && !cancelled;
        // The end nearest to where the finger's speed would carry it.
        let settle = |spring: &mut Spring, velocity: f64| {
            let goes = spring.value() + project(velocity, FLICK) * 1.6;
            spring.release(velocity);
            spring.set_target(if goes > 0.5 { 1.0 } else { 0.0 });
        };
        match touch.grip {
            Grip::Lock { .. } => settle(&mut self.lock, -vy / LOCK_TRAVEL),
            Grip::Pull { from, part } => {
                if let Some(Part::Toggle(i)) = part {
                    self.controls.press(i, false);
                    if tapped {
                        self.controls.toggle(i, touch.x0, touch.y0);
                    }
                }
                if tapped {
                    self.pull.release(0.0);
                    let stay = part.is_some() || from < 0.5;
                    self.pull
                        .set_target(if stay && from > 0.5 { 1.0 } else { 0.0 });
                } else {
                    settle(&mut self.pull, vy / PULL_TRAVEL);
                }
            }
            Grip::App { .. } => {
                let velocity = vy / 760.0;
                let goes = self.open.value() + project(velocity, FLICK) * 2.0;
                self.open.release(velocity);
                self.drag_x.release(vx);
                self.drag_y.release(vy.min(0.0) * 0.35);
                self.drag_x.set_target(0.0);
                self.drag_y.set_target(0.0);
                let close = !tapped && goes < 0.87;
                self.open.set_target(if close { 0.0 } else { 1.0 });
            }
            Grip::Icon(i) => {
                self.press.set_target(0.0);
                if tapped && i == self.current {
                    self.open.set_target(1.0);
                }
            }
            Grip::Slide { which, .. } => self.controls.let_go(which),
            Grip::Home => {}
        }
    }

    pub fn draw(&self, scene: &mut Scene, text: &mut Text, size: (u32, u32)) {
        scene.clear();
        text.begin();
        let density = size.0 as f32 / WIDTH;
        let pull = self.pull.value() as f32;
        let mut world = Painter::world(scene, text, size, density);
        self.world(&mut world);
        if pull > 0.001 {
            let mut over = Painter::over(scene, text, size, density);
            let q = pull.clamp(0.0, 1.0);
            // White pages need more shade than the wallpaper does.
            let shade = lerp(0.40, 0.66, part(self.open.value() as f32, 0.0, 1.0));
            let near = 1.0 - (1.0 - q) * (1.0 - q);
            over.behind(1.0 + q * 0.05, near * 5.2, rgb(0x04161E, near * shade));
            self.controls.draw(&mut over, pull);
            self.status(&mut over);
        } else {
            self.status(&mut world);
        }
    }

    fn world(&self, p: &mut Painter) {
        let lock = self.lock.value() as f32;
        let open = self.open.value() as f32;
        let pull = (self.pull.value() as f32).clamp(0.0, 1.0);
        let a = open.clamp(0.0, 1.0);
        let l = lock.clamp(0.0, 1.0);
        p.behind(
            1.10 - l * 0.08 + a * 0.05,
            0.0,
            rgb(0x04121A, l * 0.14 + a * 0.30),
        );

        // The lock screen leaves upwards, the way the finger goes.
        let gone = part(lock, 0.08, 0.5);
        p.group(
            (0.0, -lock * 200.0),
            1.0 - l * 0.05,
            (WIDTH / 2.0, 500.0),
            1.0 - gone,
            |p| {
                p.text(34.0, 252.0, DATE, 21.0, MEDIUM, FOAM, Align::Left);
                for (i, (who, what, when)) in NOTES.iter().enumerate() {
                    let r = Rect::new(MARGIN, 508.0 + i as f32 * 86.0, WIDTH - 40.0, 78.0);
                    p.shape(r, Look::glass(rgb(0x062029, 0.46), 28.0, 4.5));
                    let right = r.x + r.w - 20.0;
                    p.text(r.x + 20.0, r.y + 33.0, who, 16.0, BOLD, FOAM, Align::Left);
                    p.text(
                        r.x + 20.0,
                        r.y + 56.0,
                        what,
                        16.0,
                        REGULAR,
                        FOAM,
                        Align::Left,
                    );
                    let faint = faded(FOAM, 0.72);
                    p.text(right, r.y + 33.0, when, 14.0, REGULAR, faint, Align::Right);
                }
            },
        );

        // Home follows from below, and moves back when something is in front of it.
        let shown = ease(part(lock, 0.35, 0.95));
        let back = (1.0 - a * 0.08) * (1.0 - pull * 0.04) * (0.94 + 0.06 * shown);
        let rise = (1.0 - shown) * 70.0 - (lock - 1.0).max(0.0) * 120.0;
        let center = (WIDTH / 2.0, HEIGHT / 2.0);
        // It clears away for the controls, so that the two never mix.
        let opacity = shown * (1.0 - part(a, 0.6, 1.0)) * (1.0 - part(pull, 0.0, 0.42));
        p.group((0.0, rise), back, center, opacity, |p| self.home(p, open));
        if open > 0.002 {
            self.app(p, open, back, center);
        }
    }

    fn home(&self, p: &mut Painter, open: f32) {
        p.text(28.0, 132.0, "Thursday", 44.0, HEAVY, FOAM, Align::Left);
        let dinner = "Dinner with Ines at 19:30";
        p.text(29.0, 164.0, dinner, 18.0, MEDIUM, FOAM, Align::Left);
        let weather = "4° and clear until morning";
        let soft = faded(FOAM, 0.8);
        p.text(29.0, 189.0, weather, 18.0, REGULAR, soft, Align::Left);

        let dock = Rect::new(MARGIN, 737.0, WIDTH - 40.0, 102.0);
        p.shape(dock, Look::glass(rgb(0x062029, 0.36), 38.0, 4.5));
        for (i, app) in self.apps.iter().enumerate() {
            if i == self.current && open > 0.002 {
                continue;
            }
            let r = Rect::new(app.x, app.y, TILE, TILE);
            let pressed = if i == self.current {
                self.press.value() as f32
            } else {
                0.0
            };
            p.group((0.0, 0.0), 1.0 - pressed * 0.07, r.center(), 1.0, |p| {
                p.shape(r, Look::paint(app.color, 21.0));
                p.icon(r.center().0, r.center().1, app.icon, 33.0, FOAM);
                if let Some(badge) = app.badge {
                    let dot = Rect::new(r.x + r.w - 17.0, r.y - 5.0, 22.0, 22.0);
                    p.shape(dot, Look::paint(ALERT, 11.0));
                    let x = dot.center().0;
                    p.text(x, dot.y + 15.6, badge, 13.0, BOLD, INK, Align::Center);
                }
            });
            if app.y < 700.0 {
                let x = r.center().0;
                p.text(x, r.y + 86.0, app.name, 13.0, MEDIUM, FOAM, Align::Center);
            }
        }
    }

    /// An open app is its icon, only larger.
    fn app(&self, p: &mut Painter, open: f32, back: f32, center: (f32, f32)) {
        let app = &self.apps[self.current];
        let icon = Rect::new(app.x, app.y, TILE, TILE).scaled(back, center);
        let a = open.clamp(0.0, 1.0);
        let (cx, cy) = icon.center();
        let w = lerp(icon.w, WIDTH, open).max(20.0);
        let h = lerp(icon.h, HEIGHT, open).max(20.0);
        let x = lerp(cx, WIDTH / 2.0, open) + self.drag_x.value() as f32;
        let y = lerp(cy, HEIGHT / 2.0, open) + self.drag_y.value() as f32;
        let frame = Rect::new(x - w / 2.0, y - h / 2.0, w, h);
        let radius = lerp(21.0 * back, 46.0, part(a, 0.0, 0.6)) * (1.0 - part(a, 0.97, 1.0));
        let page = ease(part(a, 0.04, 0.34));
        if a < 1.0 {
            p.shadow(
                frame,
                radius,
                26.0,
                rgb(0x02090D, 0.5 * a * (1.0 - a) * 4.0),
            );
        }
        p.shape(frame, Look::paint(mix(app.color, FOAM, page), radius));
        let face = 1.0 - part(a, 0.02, 0.26);
        p.group((0.0, 0.0), w / TILE, (x, y), face, |p| {
            p.icon(x, y, app.icon, 33.0, FOAM)
        });
        p.clipped(frame, |p| {
            p.group((frame.x, frame.y), w / WIDTH, (0.0, 0.0), page, |p| {
                p.text(26.0, 122.0, app.name, 40.0, HEAVY, INK, Align::Left);
                if app.name != "Messages" {
                    let note = "This app is not here yet";
                    p.text(27.0, 160.0, note, 17.0, REGULAR, INK, Align::Left);
                    return;
                }
                for (i, (who, what, when)) in CHATS.iter().enumerate() {
                    let y = 156.0 + i as f32 * 84.0;
                    let (cx, cy) = (50.0, y + 38.0);
                    let hue = [0x2C7F86, 0x4B5F8A, 0xD39A5C, 0xB9654B, 0x1B5263, 0x5E8468][i];
                    let dot = Rect::new(cx - 24.0, cy - 24.0, 48.0, 48.0);
                    p.shape(dot, Look::paint(rgb(hue, 1.0), 24.0));
                    p.text(cx, cy + 6.5, &who[..1], 19.0, BOLD, FOAM, Align::Center);
                    p.text(90.0, y + 34.0, who, 17.0, BOLD, INK, Align::Left);
                    let tone = faded(INK, if i == 0 { 1.0 } else { 0.68 });
                    let face = if i == 0 { MEDIUM } else { REGULAR };
                    p.text(90.0, y + 57.0, what, 16.0, face, tone, Align::Left);
                    let faint = faded(INK, 0.62);
                    let right = WIDTH - 26.0;
                    p.text(right, y + 34.0, when, 14.0, REGULAR, faint, Align::Right);
                }
            });
        });
    }

    /// The time is one object: large on the lock screen, small in the corner, large again above the
    /// controls.
    fn status(&self, p: &mut Painter) {
        let lock = self.lock.value() as f32;
        let q = (self.pull.value() as f32).max(0.0);
        let l = ease(lock.clamp(0.0, 1.0));
        let c = ease(q.min(1.0));
        let in_app = part(self.open.value() as f32, 0.55, 0.95) * (1.0 - part(q, 0.0, 0.35));
        let color = mix(FOAM, INK, in_app);
        // Sizes change evenly to the eye when they change by the same factor.
        let big = 124.0 * (15.5_f32 / 124.0).powf(l);
        let size = big * (64.0 / big).powf(c);
        let base = lerp(lerp(208.0, 34.0, l) + (lock.min(0.0) * -60.0), 142.0, c);
        let x = lerp(lerp(30.0, 28.0, l), 26.0, c);
        let time = (x, base + (q - 1.0).max(0.0) * 60.0);
        p.group(time, size / 64.0, (0.0, 0.0), 1.0, |p| {
            p.text(0.0, 0.0, TIME, 64.0, HEAVY, color, Align::Left)
        });
        let small = 1.0 - part(q, 0.0, 0.4);
        let right = WIDTH - 28.0;
        p.text(
            right,
            34.0,
            "82%",
            15.5,
            BOLD,
            faded(color, small),
            Align::Right,
        );
        let bar = Rect::new(WIDTH / 2.0 - 68.0, HEIGHT - 15.0, 136.0, 5.0);
        p.shape(bar, Look::paint(faded(color, 0.85 * l), 2.5));
    }
}

const TIME: &str = "17:42";
const DATE: &str = "Thursday 31 December";
const LOCK_TRAVEL: f64 = 430.0;
const PULL_TRAVEL: f64 = 420.0;

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1.0 / 120.0;

    fn run(shell: &mut Shell) -> usize {
        (0..1200)
            .position(|_| !shell.advance(FRAME))
            .expect("it comes to rest")
    }

    /// Moves a finger in a straight line at an even speed.
    fn swipe(shell: &mut Shell, from: (f32, f32), to: (f32, f32), seconds: f64) {
        let steps = (seconds / FRAME) as i32;
        shell.touch(Phase::Down, from.0, from.1, 0.0);
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let (x, y) = (lerp(from.0, to.0, t), lerp(from.1, to.1, t));
            shell.touch(Phase::Move, x, y, i as f64 * FRAME);
            shell.advance(FRAME);
        }
        shell.touch(Phase::Up, to.0, to.1, steps as f64 * FRAME);
    }

    #[test]
    fn a_flick_unlocks_and_a_short_drag_does_not() {
        let mut shell = Shell::new();
        swipe(&mut shell, (200.0, 700.0), (200.0, 640.0), 0.6);
        run(&mut shell);
        assert_eq!(shell.lock.value(), 0.0);
        swipe(&mut shell, (200.0, 700.0), (200.0, 600.0), 0.07);
        run(&mut shell);
        assert_eq!(shell.lock.value(), 1.0);
    }

    #[test]
    fn an_app_can_be_caught_while_it_opens() {
        let mut shell = Shell::new();
        shell.pose("home");
        let (x, y) = (shell.apps[10].x + 30.0, shell.apps[10].y + 30.0);
        shell.touch(Phase::Down, x, y, 0.0);
        shell.touch(Phase::Up, x, y, 0.05);
        for _ in 0..10 {
            shell.advance(FRAME);
        }
        let before = shell.open.value();
        assert!(before > 0.1 && before < 0.95, "{before}");
        shell.touch(Phase::Down, 200.0, 500.0, 1.0);
        shell.advance(FRAME);
        assert_eq!(shell.open.value(), before);
        for i in 1..12 {
            let time = 1.0 + i as f64 * FRAME;
            shell.touch(Phase::Move, 200.0, 500.0 - i as f32 * 14.0, time);
        }
        shell.touch(Phase::Up, 200.0, 346.0, 1.0 + 11.0 * FRAME);
        run(&mut shell);
        assert_eq!(shell.open.value(), 0.0);
    }

    #[test]
    fn controls_open_toggle_and_close() {
        let mut shell = Shell::new();
        shell.pose("home");
        swipe(&mut shell, (300.0, 20.0), (300.0, 330.0), 0.25);
        run(&mut shell);
        assert_eq!(shell.pull.value(), 1.0);
        let (x, y) = controls::tile(5).center();
        let was = shell.controls.is_on(5);
        shell.touch(Phase::Down, x, y, 0.0);
        shell.touch(Phase::Up, x, y, 0.05);
        run(&mut shell);
        assert_ne!(shell.controls.is_on(5), was);
        assert_eq!(shell.pull.value(), 1.0);
        swipe(&mut shell, (200.0, 800.0), (200.0, 600.0), 0.1);
        run(&mut shell);
        assert_eq!(shell.pull.value(), 0.0);
    }

    #[test]
    fn a_cancelled_touch_is_not_a_tap() {
        let mut shell = Shell::new();
        shell.pose("home");
        let (x, y) = (shell.apps[0].x + 30.0, shell.apps[0].y + 30.0);
        shell.touch(Phase::Down, x, y, 0.0);
        shell.touch(Phase::Cancel, x, y, 0.05);
        run(&mut shell);
        assert_eq!(shell.open.value(), 0.0);
    }

    #[test]
    fn nothing_moves_at_rest() {
        let mut shell = Shell::new();
        assert!(!shell.advance(FRAME));
        shell.pose("controls");
        assert!(!shell.advance(FRAME));
    }

    #[test]
    fn every_pose_draws() {
        let (mut scene, mut text) = (Scene::default(), Text::new());
        for pose in ["lock", "unlocking", "home", "opening", "app", "controls"] {
            let mut shell = Shell::new();
            assert!(shell.pose(pose));
            shell.draw(&mut scene, &mut text, (1440, 3168));
            assert!(!scene.is_empty());
        }
    }
}
