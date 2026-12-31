// SPDX-License-Identifier: GPL-3.0-or-later
//! The keyboard on the screen.
//!
//! A key counts when the finger lifts or when the next one comes down, so fast typing with two thumbs
//! loses nothing. A finger may slide to the key it meant. Moving along the space bar moves the cursor.

use petrel_render::{Align, Look, Rect, mix, rgb};

use crate::ui::{Feel, Id, Key, Kind, Style, Ui, id, nth};
use crate::{BOLD, HEIGHT, MEDIUM, Phase, WIDTH, faded, icons, lerp};

/// How much of the screen it takes, with the bottom edge.
pub(crate) const TALL: f32 = 296.0;
const ROW: f32 = 58.0;
const TOP: f32 = 10.0;
const GAP: f32 = 5.0;

const LETTERS: [&str; 3] = ["qwertyuiop", "asdfghjkl", "zxcvbnm"];
const NUMBERS: [&str; 3] = ["1234567890", "-/:;()€&@\"", ".,?!'"];
const SIGNS: [&str; 3] = ["[]{}#%^*+=", "_\\|~<>$£¥•", ".,?!'"];

const KEYS: Id = id("key");
const SHIFT: Id = id("shift");
const DELETE: Id = id("delete");
const PAGE: Id = id("page");
const SPACE: Id = id("space");
const ENTER: Id = id("enter");
const HIDE: Id = id("hide");

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shift {
    Off,
    Once,
    Always,
}

pub(crate) struct Keyboard {
    shift: Shift,
    shifted: f64,
    page: usize,
    /// It writes what the keys say, for passwords.
    exact: bool,
    /// How far along the space bar the cursor moved already, in steps.
    steps: i32,
    /// What each key writes that was tapped in this frame.
    means: Vec<(Id, Key)>,
}

impl Keyboard {
    pub fn new() -> Self {
        Self {
            shift: Shift::Once,
            shifted: -1.0,
            page: 0,
            exact: false,
            steps: 0,
            means: Vec::new(),
        }
    }

    /// A new sentence begins with a large letter.
    pub fn start_sentence(&mut self) {
        if self.shift == Shift::Off {
            self.shift = Shift::Once;
        }
    }

    fn send(&mut self, ui: &mut Ui, key: Key) {
        let key = match key {
            Key::Char(c) if self.shift != Shift::Off => Key::Char(c.to_ascii_uppercase()),
            key => key,
        };
        ui.memory.typed.push(key);
        ui.feel(Feel::Tick);
        if let Key::Char(c) = key {
            if self.shift == Shift::Once {
                self.shift = Shift::Off;
            }
            if matches!(c, '.' | '!' | '?') && !self.exact {
                self.shift = Shift::Once;
            }
            if c == ' ' && self.page != 0 {
                self.page = 0;
            }
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let up = ui.memory.board.value() as f32;
        if up < 0.002 {
            return;
        }
        if ui.memory.focus.is_some() && self.exact != ui.memory.exact {
            self.exact = ui.memory.exact;
            self.shift = if self.exact { Shift::Off } else { Shift::Once };
        }
        ui.group((0.0, (1.0 - up) * TALL), 1.0, (0.0, 0.0), 1.0, |ui| {
            self.draw(ui)
        });
    }

    /// Notes what a key writes, if it was tapped.
    fn mean(&mut self, ui: &mut Ui, id: Id, key: Key) {
        if ui.tapped(id).is_some() {
            while ui.tapped(id).is_some() {}
            self.means.push((ui.own(id), key));
        }
    }

    fn draw(&mut self, ui: &mut Ui) {
        let t = ui.theme;
        let panel = Rect::new(0.0, HEIGHT - TALL, WIDTH, TALL);
        ui.hot(id("panel"), panel, Kind::Wall);
        let back = mix(t.paper, t.ink, 0.07);
        ui.p.shape(panel, Look::paint([back[0], back[1], back[2], 1.0], 0.0));
        let rows = [LETTERS, NUMBERS, SIGNS][self.page];
        let large = self.shift != Shift::Off && self.page == 0;
        let step = WIDTH / 10.0;
        let mut popped = None;
        // Two keys can be tapped within one frame, and the first one comes first.
        let order: Vec<Id> = ui.memory.tapped().collect();
        for (line, keys) in rows.iter().enumerate() {
            let count = keys.chars().count() as f32;
            let wide = if line == 2 && self.page != 0 {
                step * 7.0 / count
            } else {
                step
            };
            let left = (WIDTH - count * wide) / 2.0;
            for (i, c) in keys.chars().enumerate() {
                let area = Rect::new(
                    left + i as f32 * wide,
                    panel.y + TOP + line as f32 * ROW,
                    wide,
                    ROW,
                );
                let key = nth(KEYS, c as usize);
                // The outer keys reach to the edge of the screen.
                let mut reach = area;
                if i == 0 && line == 1 {
                    reach.x = 0.0;
                    reach.w = area.x + area.w;
                }
                if i + 1 == count as usize && line == 1 {
                    reach.w = WIDTH - area.x;
                }
                ui.hot(key, reach, Kind::Key);
                self.mean(ui, key, Key::Char(c));
                let c = if large { c.to_ascii_uppercase() } else { c };
                let down = ui.pressed(key);
                let cap = Rect::new(area.x + GAP / 2.0, area.y + 3.0, area.w - GAP, ROW - 9.0);
                let label = c.to_string();
                ui.p.shape(cap, Look::paint(mix(t.card, t.ink, 0.04), 10.0));
                let (x, y) = cap.center();
                ui.p.text(x, y + 7.5, &label, 23.0, MEDIUM, t.ink, Align::Center);
                if down > 0.02 {
                    popped = Some((cap, label, down))
                        .filter(|new| {
                            popped
                                .as_ref()
                                .is_none_or(|old: &(Rect, String, f32)| old.2 < new.2)
                        })
                        .or(popped);
                }
            }
        }
        self.sides(ui, panel, step, back);
        self.bottom(ui, panel);
        let means = std::mem::take(&mut self.means);
        for id in order {
            let Some(&(_, key)) = means.iter().find(|mean| mean.0 == id) else {
                continue;
            };
            self.send(ui, key);
            if key == Key::Enter && !self.exact {
                self.start_sentence();
            }
        }
        // The pressed key rises above the finger.
        if let Some((cap, label, down)) = popped {
            let grown = lerp(0.8, 1.0, down);
            let r = Rect::new(cap.x - 9.0, cap.y - 60.0, cap.w + 18.0, 62.0);
            ui.group(
                (0.0, (1.0 - down) * 22.0),
                grown,
                (cap.center().0, cap.y),
                down,
                |ui| {
                    ui.p.shadow(r, 16.0, 14.0, rgb(0x04121A, 0.28));
                    ui.p.shape(r, Look::paint(t.card, 16.0));
                    let (x, y) = r.center();
                    ui.p.text(x, y + 11.0, &label, 33.0, MEDIUM, t.ink, Align::Center);
                },
            );
        }
    }

    fn sides(&mut self, ui: &mut Ui, panel: Rect, step: f32, back: petrel_render::Color) {
        let t = ui.theme;
        let y = panel.y + TOP + 2.0 * ROW;
        let wide = step * 1.5;
        let dim = mix(back, t.ink, 0.10);
        let left = Rect::new(0.0, y, wide, ROW);
        let right = Rect::new(WIDTH - wide, y, wide, ROW);
        let cap = |r: Rect| Rect::new(r.x + 4.0, r.y + 3.0, r.w - 8.0, ROW - 9.0);
        if ui.tap(SHIFT, left) {
            ui.feel(Feel::Tick);
            if self.page != 0 {
                self.page = 3 - self.page;
            } else {
                let twice = ui.now() - self.shifted < 0.35;
                self.shift = match self.shift {
                    _ if twice => Shift::Always,
                    Shift::Off => Shift::Once,
                    _ => Shift::Off,
                };
                self.shifted = ui.now();
            }
        }
        let on = f32::from(u8::from(self.page == 0 && self.shift != Shift::Off));
        let on = ui.to(nth(SHIFT, 1), on, 0.16, 1.0);
        ui.p.shape(cap(left), Look::paint(mix(dim, t.ink, on * 0.85), 10.0));
        let color = mix(t.ink, t.paper, on);
        let (x, y) = cap(left).center();
        if self.page == 0 {
            let icon = if self.shift == Shift::Always {
                icons::CAPITALS
            } else {
                icons::SHIFT
            };
            ui.p.icon(x, y, icon, 24.0, color);
        } else {
            let label = if self.page == 1 { "#+=" } else { "123" };
            ui.p.text(x, y + 5.5, label, 15.5, BOLD, t.ink, Align::Center);
        }
        ui.hot(DELETE, right, Kind::Repeat);
        self.mean(ui, DELETE, Key::Delete);
        let down = ui.pressed(DELETE);
        ui.p.shape(cap(right), Look::paint(mix(dim, t.ink, down * 0.25), 10.0));
        let (x, y) = cap(right).center();
        ui.p.icon(x, y, icons::DELETE, 25.0, t.ink);
    }

    fn bottom(&mut self, ui: &mut Ui, panel: Rect) {
        let t = ui.theme;
        let y = panel.y + TOP + 3.0 * ROW + 2.0;
        let part = |x: f32, w: f32| Rect::new(x, y, w, ROW - 9.0);
        let label = if self.page == 0 { "123" } else { "abc" };
        if ui.button(PAGE, part(4.0, 62.0), label, Style::Quiet) {
            self.page = usize::from(self.page == 0);
        }
        ui.round(HIDE, (94.0, y + 24.5), 44.0, icons::DOWN, Style::Quiet);
        let space = part(122.0, 184.0);
        ui.hot(SPACE, space, Kind::Slide);
        self.mean(ui, SPACE, Key::Char(' '));
        for s in ui.samples(SPACE) {
            match s.phase {
                Phase::Down => self.steps = 0,
                Phase::Move => {
                    let steps = ((s.x - s.x0) / 9.0) as i32;
                    while self.steps != steps {
                        let right = steps > self.steps;
                        self.steps += if right { 1 } else { -1 };
                        self.send(ui, if right { Key::Right } else { Key::Left });
                    }
                }
                _ => {}
            }
        }
        let down = ui.pressed(SPACE);
        ui.p.shape(
            space,
            Look::paint(mix(t.card, t.ink, 0.04 + down * 0.12), 14.0),
        );
        let (x, y) = space.center();
        ui.p.icon(x - 58.0, y, icons::BACK, 14.0, faded(t.ink, 0.35));
        ui.p.icon(x + 58.0, y, icons::FORWARD, 14.0, faded(t.ink, 0.35));
        if ui.button(ENTER, part(312.0, 80.0), "Enter", Style::Accent) {
            self.means.push((ui.own(ENTER), Key::Enter));
        }
    }

    /// Whether the key that puts the keyboard away was tapped. Asked before it is drawn.
    pub fn hides(ui: &mut Ui) -> bool {
        ui.tapped(HIDE).is_some()
    }
}
