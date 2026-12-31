// SPDX-License-Identifier: GPL-3.0-or-later
//! The lock screen, the home screen, opening an app, and the controls.
//!
//! The state is a few springs. A finger moves them directly, and when it lifts they go on at its speed.
//! Drawing only reads them, so every movement can be caught and turned around at any point.

mod calculator;
mod controls;
mod icons;
mod pages;
mod settings;
mod time;

use petrel_motion::{Spring, VelocityTracker, project, rubber_band};
use petrel_render::{Align, Color, Face, Look, Painter, Rect, Scene, Text, mix, rgb};

use controls::{Controls, Part};
use pages::{APPS, App, Pages};

/// The screen in points. The phone has 1440 x 3168 pixels.
pub const WIDTH: f32 = 396.0;
pub const HEIGHT: f32 = 871.2;
const MARGIN: f32 = 20.0;
/// How far from the bottom edge a finger takes hold of the open app.
const EDGE: f32 = 40.0;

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

const TILE: f32 = 66.0;
const DOCK: Rect = Rect::new(MARGIN, 716.0, WIDTH - MARGIN * 2.0, 122.0);

/// Where an app's icon is.
fn place(i: usize) -> Rect {
    let step = DOCK.w / APPS.len() as f32;
    let x = DOCK.x + step * (i as f32 + 0.5) - TILE / 2.0;
    Rect::new(x, DOCK.y + 14.0, TILE, TILE)
}

/// From one open app to the one beside it.
const STEP: f64 = WIDTH as f64 + 20.0;

/// What the shell asks the phone to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    Lock,
    ScreenOff,
    Restart,
    PowerOff,
}

/// Which way a finger moves an open app: not known yet, up to close it, or sideways to the next.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Way {
    Open,
    Up,
    Side,
}

/// What a finger is doing.
#[derive(Clone, Copy)]
enum Grip {
    Lock {
        from: f64,
    },
    Pull {
        from: f64,
        part: Option<Part>,
    },
    App {
        from: f64,
        dx: f64,
        dy: f64,
        way: Way,
    },
    Icon(usize),
    Page(char),
    Slide {
        from: f64,
    },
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

/// An app on the screen.
struct Window {
    /// 0 the icon, 1 the open app.
    open: Spring,
    /// How far it is from its place.
    x: Spring,
    y: Spring,
}

impl Window {
    /// How much of the screen it covers.
    fn covers(&self) -> f32 {
        let aside = (self.x.value() / STEP).abs().min(1.0) as f32;
        (self.open.value() as f32).clamp(0.0, 1.0) * (1.0 - aside)
    }
}

pub struct Shell {
    /// One for each app. All of them can move at the same time.
    windows: Vec<Window>,
    /// The app that was opened last. It may be closing.
    front: usize,
    /// The apps that were opened, the newest last.
    row: Vec<usize>,
    pages: Pages,
    /// 0 locked, 1 unlocked.
    lock: Spring,
    /// 0 away, 1 the controls are down.
    pull: Spring,
    pressed: usize,
    press: Spring,
    controls: Controls,
    touch: Option<Touch>,
    requests: Vec<Request>,
    /// Seconds on a clock that never jumps, and in local time since 1970 if that is known.
    now: f64,
    wall: Option<i64>,
    /// What the frame rate tile shows in the corner.
    frames: String,
}

impl Default for Shell {
    fn default() -> Self {
        Self::new()
    }
}

impl Shell {
    pub fn new() -> Self {
        let window = |_| Window {
            open: Spring::new(0.0, 0.36, 0.88),
            x: Spring::new(0.0, 0.36, 0.92),
            y: Spring::new(0.0, 0.36, 0.86),
        };
        Self {
            windows: (0..APPS.len()).map(window).collect(),
            front: 0,
            row: Vec::new(),
            pages: Pages::new(),
            lock: Spring::new(0.0, 0.42, 1.0),
            pull: Spring::new(0.0, 0.36, 0.88),
            pressed: 0,
            press: Spring::new(0.0, 0.16, 1.0),
            controls: Controls::new(),
            touch: None,
            requests: Vec::new(),
            now: 0.0,
            wall: None,
            frames: String::new(),
        }
    }

    /// Tells the time: seconds on a clock that never jumps, and since 1970 in UTC if that is known.
    /// True if the picture changes with it.
    pub fn set_time(&mut self, now: f64, utc: Option<i64>) -> bool {
        let wall = utc.map(|utc| utc + self.pages.settings.zone * 60);
        let before = self.wall;
        self.now = now;
        self.wall = wall;
        let minute = |time: Option<i64>| time.map(|time| time.div_euclid(60));
        before != wall && (minute(before) != minute(wall) || self.shows(App::Clock))
    }

    /// Names and values for the page about this phone. True if the picture changes with them.
    pub fn set_readings(&mut self, readings: Vec<(String, String)>) -> bool {
        let changed = self.pages.readings != readings && self.shows(App::Settings);
        self.pages.readings = readings;
        changed
    }

    /// Local time, in minutes from UTC.
    pub fn set_zone(&mut self, minutes: i64) {
        self.pages.settings.zone = minutes;
    }

    /// How many pictures a second the screen shall show.
    pub fn refresh_rate(&self) -> u32 {
        self.pages.settings.hertz
    }

    pub fn set_refresh_rate(&mut self, hertz: u32) {
        self.pages.settings.hertz = hertz;
    }

    /// Whether anybody would see new readings.
    pub fn wants_readings(&self) -> bool {
        self.shows(App::Settings) && self.pages.settings.about
    }

    /// The frame rate for the corner, if it is switched on. True if the picture changes with it.
    pub fn set_frames(&mut self, text: &str) -> bool {
        let text = if self.controls.is_on(controls::FRAMES) {
            text
        } else {
            ""
        };
        let changed = self.frames != text;
        text.clone_into(&mut self.frames);
        changed
    }

    /// From 0 to 1, as the slider shows it.
    pub fn brightness(&self) -> f64 {
        self.controls.brightness()
    }

    pub fn set_brightness(&mut self, level: f64) {
        self.controls.set_brightness(level);
    }

    /// After how many seconds without a touch the screen shall go off, if at all.
    pub fn timeout(&self) -> Option<u64> {
        let stays_on = self.controls.is_on(controls::STAY_ON);
        (!stays_on).then_some(self.pages.settings.timeout)
    }

    /// What was asked for since the last call.
    pub fn requests(&mut self) -> Vec<Request> {
        std::mem::take(&mut self.requests)
    }

    /// Locks at once, for when the screen goes off. Open apps stay open behind it.
    pub fn lock(&mut self) {
        self.touch = None;
        self.lock.jump(0.0);
        self.pull.jump(0.0);
        self.press.jump(0.0);
        for (i, window) in self.windows.iter_mut().enumerate() {
            let open = i == self.front && window.open.target() == 1.0;
            window.open.jump(f64::from(open));
            window.x.jump(0.0);
            window.y.jump(0.0);
        }
    }

    fn shows(&self, app: App) -> bool {
        let open = self.windows[self.front].open.value() > 0.0;
        open && APPS[self.front] == app && self.lock.value() > 0.0
    }

    /// How much apps cover of the screen. Two side by side count together.
    fn covered(&self) -> f32 {
        let all: f32 = self.windows.iter().map(Window::covers).sum();
        all.min(1.0)
    }

    /// Whether the app in front is open and stays open.
    fn opened(&self) -> bool {
        self.windows[self.front].open.target() == 1.0
    }

    fn open(&mut self, i: usize) {
        self.front = i;
        self.row.retain(|&app| app != i);
        self.row.push(i);
        let window = &mut self.windows[i];
        window.open.release(window.open.velocity());
        window.open.set_target(1.0);
        window.x.set_target(0.0);
        window.y.set_target(0.0);
    }

    /// The app this many places from the front one: -1 is the one used before.
    fn beside(&self, places: isize) -> Option<usize> {
        let at = self.row.iter().position(|&app| app == self.front)?;
        self.row.get(at.checked_add_signed(places)?).copied()
    }

    /// Moves everything on by `dt` seconds. Returns false once nothing moves any more.
    pub fn advance(&mut self, dt: f64) -> bool {
        let slow = self.controls.is_on(controls::SLOW);
        let dt = if slow { dt * 0.2 } else { dt };
        let mut moving = self.controls.advance(dt) | self.pages.advance(dt);
        let small = 0.0004;
        let windows = self.windows.iter_mut().flat_map(|window| {
            [
                (&mut window.open, small),
                (&mut window.x, 0.1),
                (&mut window.y, 0.1),
            ]
        });
        let own = [
            (&mut self.lock, small),
            (&mut self.pull, small),
            (&mut self.press, 0.01),
        ];
        for (spring, difference) in own.into_iter().chain(windows) {
            spring.advance(dt);
            moving |= !spring.settled(difference) && spring.velocity() != 0.0
                || spring.value() != spring.target();
        }
        for window in &mut self.windows {
            // Swiped away to the side: it waits behind its icon.
            if window.x.target() != 0.0 && window.x.value() == window.x.target() {
                window.open.jump(0.0);
                window.x.jump(0.0);
                window.y.jump(0.0);
            }
        }
        moving || self.pages.runs(APPS[self.front]) && self.shows(APPS[self.front])
    }

    /// What is in front, or on its way there.
    pub fn showing(&self) -> &'static str {
        if self.pull.target() == 1.0 {
            "controls"
        } else if self.lock.target() == 0.0 {
            "lock"
        } else if self.opened() {
            APPS[self.front].name()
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
            "clock" | "calculator" | "settings" | "about" | "beside" => (1.0, 1.0, 0.0),
            "pulling" => (1.0, 0.0, 0.45),
            "controls" | "lighting" | "sliding" => (1.0, 0.0, 1.0),
            _ => return false,
        };
        for window in &mut self.windows {
            window.open.jump(0.0);
            window.x.jump(0.0);
            window.y.jump(0.0);
        }
        self.front = match name {
            "clock" => 0,
            "settings" | "about" => 2,
            _ => 1,
        };
        self.pages.settings.about = name == "about";
        self.lock.jump(lock);
        self.windows[self.front].open.jump(open);
        if name == "beside" {
            self.windows[1].x.jump(150.0);
            self.windows[0].open.jump(1.0);
            self.windows[0].x.jump(150.0 - STEP);
        }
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
        let window = &self.windows[self.front];
        let grip = if self.pull.target() == 1.0 || self.pull.value() > 0.3 {
            match self.controls.hit(x, y) {
                Some(Part::Brightness) if self.pull.value() > 0.8 => Grip::Slide {
                    from: self.controls.grab(),
                },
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
        } else if self.opened() {
            // Only the bottom edge moves an app. Everywhere else the finger is the app's, also while
            // it is still opening.
            if y > HEIGHT - EDGE {
                Grip::App {
                    from: window.open.value(),
                    dx: window.x.value(),
                    dy: window.y.value(),
                    way: Way::Open,
                }
            } else {
                let app = APPS[self.front];
                let ready = window.open.value() > 0.9;
                let slider = app == App::Settings && !self.pages.settings.about;
                match self.pages.hit(app, x, y) {
                    _ if ready && slider && settings::SLIDER.contains(x, y) => Grip::Slide {
                        from: self.controls.grab(),
                    },
                    Some(key) if ready => {
                        self.pages.press(key);
                        Grip::Page(key)
                    }
                    _ => return,
                }
            }
        } else {
            // An app that is still closing does not stand in the way.
            match (0..APPS.len()).find(|&i| place(i).grow(10.0).contains(x, y)) {
                Some(i) => {
                    self.pressed = i;
                    self.press.set_target(1.0);
                    Grip::Icon(i)
                }
                None => Grip::Home,
            }
        };
        // Catch a moving thing where it is.
        match grip {
            Grip::Lock { from } => self.lock.hold(from),
            Grip::Pull { from, .. } => self.pull.hold(from),
            Grip::App { from, dx, dy, .. } => {
                let window = &mut self.windows[self.front];
                window.open.hold(from);
                window.x.hold(dx);
                window.y.hold(dy);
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
            Grip::App { from, dx, dy, way } => {
                let way = match way {
                    Way::Open if touch.moved && mx.abs() > my.abs() => Way::Side,
                    Way::Open if touch.moved => Way::Up,
                    way => way,
                };
                touch.grip = Grip::App { from, dx, dy, way };
                if way == Way::Side {
                    let mut x = dx + mx;
                    if self.beside(if x > 0.0 { -1 } else { 1 }).is_none() {
                        x = rubber_band(x / 200.0, 0.4) * 200.0;
                    }
                    self.windows[self.front].x.hold(x);
                    for side in [-1, 1] {
                        if let Some(i) = self.beside(side) {
                            let window = &mut self.windows[i];
                            window.open.jump(1.0);
                            window.y.jump(0.0);
                            window.x.hold(x + side as f64 * STEP);
                        }
                    }
                } else {
                    let window = &mut self.windows[self.front];
                    let v = from + my / 760.0;
                    window.open.hold(if v < 0.5 {
                        0.5 - rubber_band(0.5 - v, 0.2)
                    } else {
                        v.min(1.0)
                    });
                    window.x.hold(dx + mx);
                    window.y.hold(dy + my.min(0.0) * 0.35);
                }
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
            Grip::Page(_) if touch.moved => self.pages.let_go(),
            Grip::Slide { from } => self.controls.slide(from, mx),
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
                        match self.controls.toggle(i, touch.x0, touch.y0) {
                            Some(Request::Lock) => {
                                self.lock.set_target(0.0);
                                self.pull.release(0.0);
                                self.pull.set_target(0.0);
                                return;
                            }
                            request => self.requests.extend(request),
                        }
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
            Grip::App { way: Way::Side, .. } => {
                let goes = self.windows[self.front].x.value() + project(vx, FLICK);
                let chosen = if goes > STEP * 0.4 {
                    -1
                } else if goes < -STEP * 0.4 {
                    1
                } else {
                    0
                };
                let chosen = if self.beside(chosen).is_some() {
                    chosen
                } else {
                    0
                };
                // They all go on as one piece.
                for side in [-1, 0, 1] {
                    if let Some(i) = self.beside(side) {
                        self.windows[i].x.release(vx);
                        self.windows[i].x.set_target((side - chosen) as f64 * STEP);
                    }
                }
                self.windows[self.front].open.release(0.0);
                self.windows[self.front].open.set_target(1.0);
                self.windows[self.front].y.release(0.0);
                self.windows[self.front].y.set_target(0.0);
                self.front = self.beside(chosen).unwrap_or(self.front);
            }
            Grip::App { .. } => {
                let velocity = vy / 760.0;
                let window = &mut self.windows[self.front];
                let goes = window.open.value() + project(velocity, FLICK) * 2.0;
                window.open.release(velocity);
                window.x.release(vx);
                window.y.release(vy.min(0.0) * 0.35);
                window.x.set_target(0.0);
                window.y.set_target(0.0);
                let close = !tapped && goes < 0.87;
                window.open.set_target(if close { 0.0 } else { 1.0 });
            }
            Grip::Icon(i) => {
                self.press.set_target(0.0);
                if tapped {
                    self.open(i);
                }
            }
            Grip::Page(key) => {
                self.pages.let_go();
                if tapped {
                    let app = APPS[self.front];
                    let shared = match key {
                        settings::DARK => Some(controls::DARK_APPS),
                        settings::FRAMES => Some(controls::FRAMES),
                        settings::SLOW => Some(controls::SLOW),
                        _ => None,
                    };
                    match shared.filter(|_| app == App::Settings) {
                        Some(i) => {
                            let (x, y) = controls::tile(i).center();
                            self.controls.toggle(i, x, y);
                        }
                        None => self.pages.tap(app, key, time),
                    }
                }
            }
            Grip::Slide { .. } => self.controls.let_go(),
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
            let shade = lerp(0.40, 0.66, self.windows[self.front].covers());
            let near = 1.0 - (1.0 - q) * (1.0 - q);
            over.behind(1.0 + q * 0.05, near * 5.2, rgb(0x04161E, near * shade));
            self.controls.draw(&mut over, pull, &self.day());
            self.status(&mut over);
        } else {
            self.status(&mut world);
        }
    }

    fn world(&self, p: &mut Painter) {
        let lock = self.lock.value() as f32;
        let pull = (self.pull.value() as f32).clamp(0.0, 1.0);
        let l = lock.clamp(0.0, 1.0);
        let shown = ease(part(lock, 0.35, 0.95));
        let a = self.covered() * shown;
        p.behind(
            1.10 - l * 0.08 + a * 0.05,
            0.0,
            rgb(0x04121A, l * 0.14 + a * 0.30),
        );

        // The lock screen leaves upwards, the way the finger goes.
        let gone = part(lock, 0.08, 0.5);
        let from = (WIDTH / 2.0, 500.0);
        p.group(
            (0.0, -lock * 200.0),
            1.0 - l * 0.05,
            from,
            1.0 - gone,
            |p| {
                p.text(34.0, 252.0, &self.day(), 21.0, MEDIUM, FOAM, Align::Left);
                let soft = faded(FOAM, 0.75);
                let hint = "Swipe up to unlock";
                p.text(
                    WIDTH / 2.0,
                    HEIGHT - 44.0,
                    hint,
                    16.0,
                    MEDIUM,
                    soft,
                    Align::Center,
                );
            },
        );

        // Home follows from below, and moves back when something is in front of it.
        let back = (1.0 - a * 0.08) * (1.0 - pull * 0.04) * (0.94 + 0.06 * shown);
        let rise = (1.0 - shown) * 70.0 - (lock - 1.0).max(0.0) * 120.0;
        let center = (WIDTH / 2.0, HEIGHT / 2.0);
        // It clears away for the controls, so that the two never mix.
        let opacity = shown * (1.0 - part(a, 0.6, 1.0)) * (1.0 - part(pull, 0.0, 0.42));
        p.group((0.0, rise), back, center, opacity, |p| self.home(p));
        p.group((0.0, rise), 1.0, center, shown, |p| {
            let others = (0..APPS.len()).filter(|&i| i != self.front);
            for i in others.chain([self.front]) {
                if self.windows[i].open.value() > 0.002 {
                    self.app(p, i, back, center);
                }
            }
        });
    }

    fn day(&self) -> String {
        match self.wall {
            Some(wall) => format!("{} {}", time::weekday(wall), time::day(wall)),
            None => "The time is not set".to_owned(),
        }
    }

    fn home(&self, p: &mut Painter) {
        if let Some(wall) = self.wall {
            let weekday = time::weekday(wall);
            p.text(28.0, 132.0, weekday, 44.0, HEAVY, FOAM, Align::Left);
            let day = time::day(wall);
            p.text(29.0, 166.0, &day, 20.0, MEDIUM, FOAM, Align::Left);
        }
        p.shape(DOCK, Look::glass(rgb(0x062029, 0.36), 38.0, 4.5));
        for (i, app) in APPS.iter().enumerate() {
            let r = place(i);
            let x = r.center().0;
            let name = r.y + TILE + 22.0;
            p.text(x, name, app.name(), 13.0, MEDIUM, FOAM, Align::Center);
            if self.windows[i].open.value() > 0.002 {
                continue; // the icon is the app now
            }
            let pressed = if i == self.pressed {
                self.press.value() as f32
            } else {
                0.0
            };
            p.group((0.0, 0.0), 1.0 - pressed * 0.07, r.center(), 1.0, |p| {
                p.shape(r, Look::paint(app.color(), 21.0));
                p.icon(r.center().0, r.center().1, app.icon(), 33.0, FOAM);
            });
        }
    }

    fn dark(&self) -> bool {
        self.controls.is_on(controls::DARK_APPS)
    }

    /// An open app is its icon, only larger.
    fn app(&self, p: &mut Painter, i: usize, back: f32, center: (f32, f32)) {
        let app = APPS[i];
        let window = &self.windows[i];
        let open = window.open.value() as f32;
        let icon = place(i).scaled(back, center);
        let a = open.clamp(0.0, 1.0);
        let (cx, cy) = icon.center();
        let w = lerp(icon.w, WIDTH, open).max(20.0);
        let h = lerp(icon.h, HEIGHT, open).max(20.0);
        let x = lerp(cx, WIDTH / 2.0, open) + window.x.value() as f32;
        let y = lerp(cy, HEIGHT / 2.0, open) + window.y.value() as f32;
        let frame = Rect::new(x - w / 2.0, y - h / 2.0, w, h);
        if frame.x >= WIDTH || frame.x + frame.w <= 0.0 {
            return;
        }
        // Square corners only when it fills the screen.
        let aside = part(window.x.value().abs() as f32, 0.0, 30.0);
        let radius =
            lerp(21.0 * back, 46.0, part(a, 0.0, 0.6)) * (1.0 - part(a, 0.97, 1.0) * (1.0 - aside));
        let page = pages::visible(a);
        if a < 1.0 {
            let dark = rgb(0x02090D, 0.5 * a * (1.0 - a) * 4.0);
            p.shadow(frame, radius, 26.0, dark);
        }
        let paper = if self.dark() { NIGHT } else { FOAM };
        p.shape(frame, Look::paint(mix(app.color(), paper, page), radius));
        let face = 1.0 - part(a, 0.02, 0.26);
        p.group((0.0, 0.0), w / TILE, (x, y), face, |p| {
            p.icon(x, y, app.icon(), 33.0, FOAM)
        });
        p.clipped(frame, |p| {
            p.group((frame.x, frame.y), w / WIDTH, (0.0, 0.0), page, |p| {
                let switches = [controls::DARK_APPS, controls::FRAMES, controls::SLOW]
                    .map(|i| self.controls.light(i));
                self.pages.draw(p, app, switches, self.now, self.wall);
                if app == App::Settings && !self.pages.settings.about {
                    let ink = if self.dark() { FOAM } else { INK };
                    let look = Look::paint(faded(ink, 0.09), controls::RADIUS);
                    self.controls.level(p, settings::SLIDER, look, ink);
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
        let a = self.covered() * l;
        let in_app = part(a, 0.55, 0.95) * (1.0 - part(q, 0.0, 0.35));
        let ink = if self.dark() { FOAM } else { INK };
        let color = mix(FOAM, ink, in_app);
        // Sizes change evenly to the eye when they change by the same factor.
        let big = 124.0 * (15.5_f32 / 124.0).powf(l);
        let size = big * (64.0 / big).powf(c);
        let base = lerp(lerp(208.0, 34.0, l) + (lock.min(0.0) * -60.0), 142.0, c);
        let x = lerp(lerp(30.0, 28.0, l), 26.0, c);
        let at = (x, base + (q - 1.0).max(0.0) * 60.0);
        if let Some(wall) = self.wall {
            p.group(at, size / 64.0, (0.0, 0.0), 1.0, |p| {
                let text = time::minute(wall, self.pages.settings.long_hours());
                p.text(0.0, 0.0, &text, 64.0, HEAVY, color, Align::Left)
            });
        }
        if !self.frames.is_empty() {
            let right = WIDTH - 28.0;
            p.text(right, 34.0, &self.frames, 14.0, BOLD, color, Align::Right);
        }
        let bar = Rect::new(WIDTH / 2.0 - 68.0, HEIGHT - 15.0, 136.0, 5.0);
        p.shape(bar, Look::paint(faded(color, 0.85 * l), 2.5));
    }
}

const NIGHT: Color = rgb(0x0E2029, 1.0);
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

    fn tap(shell: &mut Shell, (x, y): (f32, f32)) {
        shell.touch(Phase::Down, x, y, 0.0);
        shell.touch(Phase::Up, x, y, 0.05);
    }

    fn some(shell: &mut Shell, frames: usize) {
        for _ in 0..frames {
            shell.advance(FRAME);
        }
    }

    const BOTTOM: f32 = HEIGHT - 8.0;

    #[test]
    fn an_opening_app_can_be_caught_at_the_bottom_edge() {
        let mut shell = Shell::new();
        shell.pose("home");
        tap(&mut shell, place(1).center());
        some(&mut shell, 10);
        let before = shell.windows[1].open.value();
        assert!(before > 0.1 && before < 0.95, "{before}");
        shell.touch(Phase::Down, 200.0, BOTTOM, 1.0);
        shell.advance(FRAME);
        assert_eq!(shell.windows[1].open.value(), before);
        shell.touch(Phase::Up, 200.0, BOTTOM, 1.02);
        run(&mut shell);
        swipe(&mut shell, (200.0, BOTTOM), (200.0, BOTTOM - 200.0), 0.1);
        run(&mut shell);
        assert_eq!(shell.showing(), "home");
        assert_eq!(shell.windows[1].open.value(), 0.0);
    }

    #[test]
    fn only_the_bottom_edge_closes_an_app() {
        for frames in [0, 5, 20, 60, 400] {
            let mut shell = Shell::new();
            shell.pose("home");
            tap(&mut shell, place(2).center());
            some(&mut shell, frames);
            swipe(&mut shell, (200.0, 700.0), (200.0, 300.0), 0.1);
            run(&mut shell);
            assert_eq!(shell.showing(), "Settings", "after {frames} frames");
            assert_eq!(shell.windows[2].open.value(), 1.0);
        }
    }

    #[test]
    fn another_app_opens_while_one_still_closes() {
        let mut shell = Shell::new();
        shell.pose("calculator");
        swipe(&mut shell, (200.0, BOTTOM), (200.0, BOTTOM - 200.0), 0.1);
        some(&mut shell, 4);
        assert!(shell.windows[1].open.value() > 0.1);
        tap(&mut shell, place(0).center());
        some(&mut shell, 3);
        assert!(shell.windows[1].open.value() > 0.0 && shell.windows[0].open.value() > 0.0);
        run(&mut shell);
        assert_eq!(shell.showing(), "Clock");
        assert_eq!(shell.windows[1].open.value(), 0.0);
        // And the one that closes can be opened again.
        swipe(&mut shell, (200.0, BOTTOM), (200.0, BOTTOM - 200.0), 0.1);
        some(&mut shell, 4);
        tap(&mut shell, place(0).center());
        run(&mut shell);
        assert_eq!(shell.windows[0].open.value(), 1.0);
    }

    #[test]
    fn a_swipe_along_the_bottom_switches_apps() {
        let mut shell = Shell::new();
        shell.pose("home");
        for i in [0, 1] {
            tap(&mut shell, place(i).center());
            run(&mut shell);
            if i == 0 {
                swipe(&mut shell, (200.0, BOTTOM), (200.0, BOTTOM - 200.0), 0.1);
                run(&mut shell);
            }
        }
        swipe(&mut shell, (120.0, BOTTOM), (280.0, BOTTOM - 4.0), 0.1);
        some(&mut shell, 3);
        assert!(shell.windows[1].x.value() > 0.0);
        run(&mut shell);
        assert_eq!(shell.showing(), "Clock");
        assert_eq!(shell.windows[1].open.value(), 0.0);
        // There is nothing before the first one.
        swipe(&mut shell, (120.0, BOTTOM), (280.0, BOTTOM - 4.0), 0.1);
        run(&mut shell);
        assert_eq!(shell.showing(), "Clock");
        swipe(&mut shell, (280.0, BOTTOM), (120.0, BOTTOM - 4.0), 0.1);
        run(&mut shell);
        assert_eq!(shell.showing(), "Calculator");
        assert_eq!(shell.windows[1].x.value(), 0.0);
    }

    #[test]
    fn controls_open_toggle_and_close() {
        let mut shell = Shell::new();
        shell.pose("home");
        swipe(&mut shell, (300.0, 20.0), (300.0, 330.0), 0.25);
        run(&mut shell);
        assert_eq!(shell.pull.value(), 1.0);
        tap(&mut shell, controls::tile(controls::STAY_ON).center());
        run(&mut shell);
        assert_eq!(shell.timeout(), None);
        let (x, y) = controls::TRACK.center();
        let before = shell.brightness();
        swipe(&mut shell, (x, y), (x + 60.0, y), 0.2);
        run(&mut shell);
        assert!(shell.brightness() > before + 0.1);
        assert_eq!(shell.pull.value(), 1.0);
        swipe(&mut shell, (200.0, 800.0), (200.0, 600.0), 0.1);
        run(&mut shell);
        assert_eq!(shell.pull.value(), 0.0);
    }

    #[test]
    fn settings_take_effect() {
        let mut shell = Shell::new();
        shell.pose("settings");
        shell.set_time(0.0, Some(0));
        let key = |shell: &Shell, wanted: char| {
            let keys = shell.pages.settings.keys();
            let (_, r) = keys.into_iter().find(|(key, _)| *key == wanted).unwrap();
            r.center()
        };
        for wanted in ['6', 'a', settings::DARK, '+', '+'] {
            let at = key(&shell, wanted);
            tap(&mut shell, at);
            run(&mut shell);
        }
        assert_eq!((shell.refresh_rate(), shell.timeout()), (60, Some(30)));
        assert!(shell.dark());
        shell.set_time(1.0, Some(0));
        assert_eq!(shell.wall, Some(3600));
        let (x, y) = settings::SLIDER.center();
        let before = shell.brightness();
        swipe(&mut shell, (x, y), (x - 60.0, y), 0.2);
        run(&mut shell);
        assert!(shell.brightness() < before - 0.1);
        assert!(!shell.wants_readings());
        let at = key(&shell, 'i');
        tap(&mut shell, at);
        assert!(shell.wants_readings());
    }

    #[test]
    fn restarting_needs_a_second_tap() {
        let mut shell = Shell::new();
        shell.pose("controls");
        let restart = controls::tile(6).center();
        tap(&mut shell, restart);
        run(&mut shell);
        assert_eq!(shell.requests(), []);
        tap(&mut shell, restart);
        some(&mut shell, 10);
        tap(&mut shell, controls::tile(7).center());
        assert_eq!(shell.requests(), []);
        tap(&mut shell, restart);
        tap(&mut shell, restart);
        assert_eq!(shell.requests(), [Request::Restart]);
        tap(&mut shell, controls::tile(5).center());
        assert_eq!(shell.requests(), [Request::ScreenOff]);
    }

    #[test]
    fn locking_keeps_the_app() {
        let mut shell = Shell::new();
        shell.pose("clock");
        shell.lock();
        assert!(!shell.advance(FRAME));
        assert_eq!(shell.showing(), "lock");
        swipe(&mut shell, (200.0, 700.0), (200.0, 400.0), 0.1);
        run(&mut shell);
        assert_eq!(shell.showing(), "Clock");
    }

    #[test]
    fn the_time_redraws_only_what_shows_it() {
        let mut shell = Shell::new();
        shell.pose("home");
        assert!(shell.set_time(0.0, Some(120)));
        assert!(!shell.set_time(1.0, Some(121)));
        assert!(shell.set_time(60.0, Some(180)));
        shell.pose("clock");
        assert!(shell.set_time(61.0, Some(181)));
    }

    #[test]
    fn a_cancelled_touch_is_not_a_tap() {
        let mut shell = Shell::new();
        shell.pose("home");
        let (x, y) = place(0).center();
        shell.touch(Phase::Down, x, y, 0.0);
        shell.touch(Phase::Cancel, x, y, 0.05);
        run(&mut shell);
        assert_eq!(shell.showing(), "home");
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
        for pose in [
            "lock",
            "home",
            "opening",
            "clock",
            "calculator",
            "settings",
            "about",
            "beside",
            "controls",
        ] {
            let mut shell = Shell::new();
            assert!(shell.pose(pose));
            shell.draw(&mut scene, &mut text, (1440, 3168));
            assert!(!scene.is_empty());
        }
    }
}
