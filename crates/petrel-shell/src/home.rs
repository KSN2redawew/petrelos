// SPDX-License-Identifier: GPL-3.0-or-later
//! The home screen. Icons can be held and moved, and the others make room.

use petrel_motion::Spring;
use petrel_render::{Align, Glass, Look, Rect, rgb};

use crate::apps::{self, ALL};
use crate::ui::{Feel, Id, Kind, Ui, id, nth};
use crate::wifi::fit;
use crate::{FOAM, HEAVY, MARGIN, MEDIUM, Phase, WIDTH, ease, faded, lerp, part, time};

pub(crate) const TILE: f32 = 64.0;
const DOCK: Rect = Rect::new(MARGIN, 722.0, WIDTH - MARGIN * 2.0, 106.0);
const COLUMNS: usize = 4;
/// Four places in the dock, and three rows above it.
const PLACES: usize = COLUMNS * 4;
const STEP: f32 = DOCK.w / COLUMNS as f32;
const ICON: Id = id("icon");

pub(crate) struct Home {
    /// The place of each app. Those of Android apps that are not there are free.
    places: Vec<usize>,
    /// Where each icon is now, by its middle.
    at: Vec<(Spring, Spring)>,
    /// The icon in a finger's hand, and how far its middle is from the finger.
    held: Option<(usize, f32, f32)>,
    /// Where the finger took it, as long as it was not moved from there.
    still: Option<(f32, f32)>,
}

/// The middle of the icon in a place. The first four are in the dock, the rest go up from there.
fn middle(place: usize) -> (f32, f32) {
    let x = DOCK.x + STEP * ((place % COLUMNS) as f32 + 0.5);
    let y = match place / COLUMNS {
        0 => DOCK.center().1,
        row => 656.0 - (row - 1) as f32 * 104.0,
    };
    (x, y)
}

impl Home {
    pub fn new() -> Self {
        let places: Vec<usize> = (0..ALL).collect();
        let at = places.iter().map(|&place| {
            let (x, y) = middle(place);
            let spring = |v: f32| Spring::new(f64::from(v), 0.34, 0.82);
            (spring(x), spring(y))
        });
        Self {
            at: at.collect(),
            places,
            held: None,
            still: None,
        }
    }

    /// Where an app's icon is.
    pub fn icon(&self, app: usize) -> Rect {
        let (x, y) = (self.at[app].0.value() as f32, self.at[app].1.value() as f32);
        Rect::new(x - TILE / 2.0, y - TILE / 2.0, TILE, TILE)
    }

    fn arrange(&mut self) {
        for (i, &place) in self.places.iter().enumerate() {
            if self.held.is_none_or(|held| held.0 != i) {
                let (x, y) = middle(place);
                self.at[i].0.set_target(f64::from(x));
                self.at[i].1.set_target(f64::from(y));
            }
        }
    }

    /// Draws everything. `arrived` is how far the home screen has come in from the lock screen, `front`
    /// the app that opens or closes and how open it is, and `written` how much is seen of the large
    /// writing. Returns an app that was tapped.
    pub fn show(
        &mut self,
        ui: &mut Ui,
        arrived: f32,
        written: f32,
        front: Option<(usize, f32)>,
        away: impl Fn(usize) -> bool,
    ) -> Option<usize> {
        for (x, y) in &mut self.at {
            ui.spring(x, 0.05);
            ui.spring(y, 0.05);
        }
        if let Some(wall) = ui.system.wall {
            let come = (1.0 - ease(part(arrived, 0.0, 0.8))) * 40.0;
            let weekday = time::weekday(wall);
            let color = faded(FOAM, written);
            ui.p.text(28.0, 132.0 + come, weekday, 44.0, HEAVY, color, Align::Left);
            let day = time::day(wall);
            ui.p.text(
                29.0,
                166.0 + come * 1.4,
                &day,
                20.0,
                MEDIUM,
                color,
                Align::Left,
            );
        }
        let rise = (1.0 - ease(part(arrived, 0.2, 1.0))) * 90.0;
        let dock = Rect::new(DOCK.x, DOCK.y + rise, DOCK.w, DOCK.h);
        ui.p.shape(
            dock,
            Look::glass(rgb(0x062029, 0.36), 38.0, Glass::Own(5.0)),
        );
        let mut opened = None;
        let last = self.held.map(|held| held.0);
        let order = (0..ALL).filter(|&i| Some(i) != last).chain(last);
        for i in order.collect::<Vec<_>>() {
            if let Some(app) = self.tile(ui, i, arrived, front, away(i)) {
                opened = Some(app);
            }
        }
        opened
    }

    fn tile(
        &mut self,
        ui: &mut Ui,
        i: usize,
        arrived: f32,
        front: Option<(usize, f32)>,
        away: bool,
    ) -> Option<usize> {
        let app = apps::face(ui.system, i)?;
        let key = nth(ICON, i);
        if ui.long(key) {
            let (x, y) = (self.at[i].0.value() as f32, self.at[i].1.value() as f32);
            self.held = Some((i, x, y));
        }
        for s in ui.samples(key) {
            if !matches!(self.held, Some((held, ..)) if held == i) {
                continue;
            }
            match s.phase {
                Phase::Down | Phase::Move => {
                    if s.phase == Phase::Down {
                        let (x, y) = middle(self.places[i]);
                        self.held = Some((i, x - s.x, y - s.y));
                        self.still = Some((s.x, s.y));
                    }
                    let near = |&(x, y): &(f32, f32)| (s.x - x).hypot(s.y - y) < 12.0;
                    self.still = self.still.filter(near);
                    let (_, dx, dy) = self.held.unwrap_or((i, 0.0, 0.0));
                    let (x, y) = (s.x + dx, s.y + dy);
                    self.at[i].0.hold(f64::from(x));
                    self.at[i].1.hold(f64::from(y));
                    self.move_to(ui, i, x, y);
                }
                Phase::Up | Phase::Cancel => {
                    self.at[i].0.release(f64::from(s.vx));
                    self.at[i].1.release(f64::from(s.vy));
                    self.held = None;
                    self.arrange();
                    ui.feel(Feel::Tick);
                    // An Android app that was held and not moved shows what it is, and can go.
                    let still = self.still.take().is_some() && s.phase == Phase::Up;
                    ui.system.android.about = apps::slot(i).filter(|_| still);
                }
            }
        }
        let held = self.held.is_some_and(|held| held.0 == i);
        let r = self.icon(i);
        ui.hot_unseen(key, r.grow(11.0), Kind::Long);
        let tapped = ui.tapped(key).is_some();
        if away {
            return tapped.then_some(i); // the icon is the app now
        }
        let down = ui.pressed(key);
        let lifted = ui.to(nth(key, 1), f32::from(u8::from(held)), 0.28, 0.7);
        // Each icon comes in a little after the one to its left and below.
        let place = self.places[i];
        let late = (place % COLUMNS) as f32 * 0.07 + (place / COLUMNS) as f32 * 0.09;
        let come = ease(part(arrived, late, 0.62 + late));
        // The others make room for an app that opens.
        let (cx, cy) = r.center();
        let (mut dx, mut dy, mut size) = (0.0, (1.0 - come) * 90.0, lerp(0.8, 1.0, come));
        if let Some((app, open)) = front
            && app != i
        {
            let from = self.icon(app).center();
            let (ax, ay) = (cx - from.0, cy - from.1);
            let long = ax.hypot(ay).max(1.0);
            let push = open.clamp(-0.2, 1.0) * 5200.0 / (long + 60.0);
            dx += ax / long * push;
            dy += ay / long * push;
            size *= 1.0 - open.clamp(0.0, 1.0) * 0.12;
        }
        let grown = size * (1.0 - down * 0.08 * (1.0 - lifted) + lifted * 0.14);
        ui.group((dx, dy), grown, (cx, cy), come, |ui| {
            if lifted > 0.01 {
                let shade = rgb(0x02090D, 0.42 * lifted.min(1.0));
                ui.p.shadow(r, 21.0, 18.0, shade);
            }
            apps::tile(ui.p, &app, r, 21.0, 1.0);
            // The dock needs no names. A name fades while its icon is on the way there.
            let named = part(DOCK.y - 8.0 - cy, 0.0, 30.0) * (1.0 - lifted.clamp(0.0, 1.0));
            if named > 0.0 {
                let color = faded(FOAM, named);
                let y = cy + TILE / 2.0 + 20.0;
                let name = fit(ui.p, &app.name, 13.0, MEDIUM, STEP - 6.0);
                ui.p.text(cx, y, &name, 13.0, MEDIUM, color, Align::Center);
            }
        });
        tapped.then_some(i)
    }

    /// Takes the place under the finger. Whoever is there goes to where the icon was.
    fn move_to(&mut self, ui: &mut Ui, i: usize, x: f32, y: f32) {
        let near = |place: &usize| {
            let (px, py) = middle(*place);
            (px - x).hypot(py - y)
        };
        let Some(place) = (0..PLACES).min_by(|a, b| near(a).total_cmp(&near(b))) else {
            return;
        };
        if place == self.places[i] || near(&place) > 44.0 {
            return;
        }
        let before = self.places[i];
        if let Some(other) = self.places.iter().position(|&taken| taken == place) {
            self.places[other] = before;
        }
        self.places[i] = place;
        self.arrange();
        ui.feel(Feel::Tick);
    }
}
