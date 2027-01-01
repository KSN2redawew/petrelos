// SPDX-License-Identifier: GPL-3.0-or-later
//! A calendar. Months are beside each other, and a finger pushes them along.

use petrel_motion::Spring;
use petrel_render::{Align, Look, Rect};

use crate::apps::App;
use crate::ui::{Feel, Id, Kind, Style, Ui, id, nth};
use crate::{BOLD, HEAVY, HEIGHT, MARGIN, MEDIUM, Phase, REGULAR, WIDTH, faded, icons, time};

const DAY: i64 = 86_400;
const NAMES: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
const STEP: f32 = (WIDTH - MARGIN * 2.0) / 7.0;
const ROW: f32 = 56.0;
const TOP: f32 = 178.0;
const SWIPE: Id = id("months");

pub(crate) struct Calendar {
    /// The month in front, counted from the year 0. It is between two while it moves.
    at: Spring,
    from: f64,
    /// In days since 1970.
    chosen: Option<i64>,
}

fn split(month: i64) -> (i64, usize) {
    (month.div_euclid(12), month.rem_euclid(12) as usize + 1)
}

/// The number of the week, as most of the world counts: the first one has the year's first Thursday.
fn week(days: i64) -> i64 {
    let thursday = days - time::day_of_week(days) as i64 + 3;
    let year = time::date(thursday * DAY).2;
    (thursday - time::start(year, 1)) / 7 + 1
}

fn away(days: i64) -> String {
    match days {
        0 => "Today".to_owned(),
        1 => "Tomorrow".to_owned(),
        -1 => "Yesterday".to_owned(),
        2.. => format!("In {days} days"),
        _ => format!("{} days ago", -days),
    }
}

impl Calendar {
    pub fn new() -> Self {
        Self {
            at: Spring::new(0.0, 0.38, 0.95),
            from: 0.0,
            chosen: None,
        }
    }

    fn month(&mut self, ui: &mut Ui, month: i64, today: i64) {
        let t = ui.theme;
        let (year, number) = split(month);
        let first = time::start(year, number);
        let skip = time::day_of_week(first) as i64;
        for day in 0..time::length(year, number) {
            let cell = skip + day;
            let x = MARGIN + (cell % 7) as f32 * STEP + STEP / 2.0;
            let y = TOP + (cell / 7) as f32 * ROW + ROW / 2.0;
            let days = first + day;
            let key = nth(id("day"), days as usize);
            if ui.tap(key, Rect::new(x - STEP / 2.0, y - ROW / 2.0, STEP, ROW)) {
                self.chosen = Some(days);
                ui.feel(Feel::Tick);
            }
            let is_today = days == today;
            let chosen = self.chosen.unwrap_or(today) == days;
            let on = ui.to(nth(key, 1), f32::from(u8::from(chosen)), 0.3, 0.7);
            let down = ui.pressed(key);
            if on > 0.01 || down > 0.01 {
                let half = 21.0 * on.max(down * 0.9);
                let r = Rect::new(x - half, y - half, half * 2.0, half * 2.0);
                let fill = if is_today {
                    t.accent
                } else {
                    faded(t.ink, 0.12)
                };
                ui.p.shape(r, Look::paint(fill, half * 0.8));
            }
            let color = match (is_today, chosen) {
                (true, true) => t.on_accent,
                (true, false) => t.accent,
                _ if cell % 7 > 4 => t.soft,
                _ => t.ink,
            };
            let face = if is_today { HEAVY } else { MEDIUM };
            let text = (day + 1).to_string();
            ui.p.text(x, y + 6.5, &text, 18.5, face, color, Align::Center);
        }
    }
}

impl App for Calendar {
    fn closed(&mut self) {
        *self = Self::new();
    }

    fn show(&mut self, ui: &mut Ui) {
        let t = ui.theme;
        let all = Rect::new(0.0, 0.0, WIDTH, HEIGHT);
        ui.p.shape(all, Look::paint(t.paper, 0.0));
        let Some(wall) = ui.system.wall else {
            ui.p.text(
                28.0,
                122.0,
                "The time is not set",
                24.0,
                HEAVY,
                t.ink,
                Align::Left,
            );
            return;
        };
        let today = wall.div_euclid(DAY);
        let (_, month, year) = time::date(wall);
        let this = year * 12 + month as i64 - 1;
        if self.at.target() == 0.0 {
            self.at.jump(this as f64);
        }
        ui.hot(SWIPE, Rect::new(0.0, 60.0, WIDTH, 520.0), Kind::Swipe);
        for s in ui.samples(SWIPE) {
            match s.phase {
                Phase::Down => {
                    self.from = self.at.value();
                    self.at.hold(self.from);
                }
                Phase::Move => self.at.hold(self.from + f64::from((s.x0 - s.x) / WIDTH)),
                Phase::Up | Phase::Cancel => {
                    let speed = -f64::from(s.vx / WIDTH);
                    let near = self.from.round();
                    let goes = self.at.value() + speed * 0.16;
                    self.at.release(speed);
                    self.at
                        .set_target(goes.round().clamp(near - 1.0, near + 1.0));
                }
            }
        }
        // All of the way at the same pace would take too long from far away.
        let at = {
            self.at.advance(ui.dt());
            if !self.at.settled(0.0006) {
                ui.keep_moving();
            }
            self.at.value()
        };
        let low = at.floor();
        for i in 0..2 {
            let month = low as i64 + i;
            let x = (month as f64 - at) as f32;
            if x.abs() >= 1.0 {
                continue;
            }
            let (year, number) = split(month);
            let opacity = 1.0 - x.abs();
            // The name moves less than the days.
            ui.group((x * 120.0, 0.0), 1.0, (0.0, 0.0), opacity, |ui| {
                let name = time::month(number);
                ui.p.text(26.0, 122.0, name, 38.0, HEAVY, t.ink, Align::Left);
                let after = 26.0 + ui.p.width(name, 38.0, HEAVY) * 0.985 + 12.0;
                ui.p.text(
                    after,
                    122.0,
                    &year.to_string(),
                    22.0,
                    MEDIUM,
                    t.soft,
                    Align::Left,
                );
            });
            let deaf = ui.deaf;
            ui.deaf |= x.abs() > 0.3;
            ui.group((x * WIDTH, 0.0), 1.0, (0.0, 0.0), 1.0, |ui| {
                self.month(ui, month, today)
            });
            ui.deaf = deaf;
        }
        for (i, name) in NAMES.into_iter().enumerate() {
            let x = MARGIN + (i as f32 + 0.5) * STEP;
            ui.p.text(x, 166.0, name, 13.0, MEDIUM, t.soft, Align::Center);
        }

        let chosen = self.chosen.unwrap_or(today);
        let time = chosen * DAY;
        ui.y = 552.0;
        ui.card_of(118.0);
        let r = ui.next_row(118.0);
        let x = r.x + 20.0;
        let day = format!("{} {}", time::weekday(time), time::day(time));
        ui.p.text(
            x,
            r.y + 38.0,
            &away(chosen - today),
            23.0,
            BOLD,
            t.ink,
            Align::Left,
        );
        ui.p.text(x, r.y + 65.0, &day, 16.0, MEDIUM, t.ink, Align::Left);
        let (_, _, year) = time::date(time);
        let of_year = chosen - time::start(year, 1) + 1;
        let detail = format!("Week {}, day {of_year} of {year}", week(chosen));
        ui.p.text(x, r.y + 92.0, &detail, 14.5, REGULAR, t.soft, Align::Left);

        let y = 734.0;
        let goes = self.at.target();
        if ui.round(
            id("back"),
            (MARGIN + 32.0, y),
            60.0,
            icons::BACK,
            Style::Quiet,
        ) {
            self.at.set_target(goes - 1.0);
        }
        if ui.round(
            id("on"),
            (WIDTH - MARGIN - 32.0, y),
            60.0,
            icons::FORWARD,
            Style::Quiet,
        ) {
            self.at.set_target(goes + 1.0);
        }
        let middle = Rect::new(MARGIN + 76.0, y - 30.0, WIDTH - MARGIN * 2.0 - 152.0, 60.0);
        if ui.button(id("today"), middle, "Today", Style::Accent) {
            self.chosen = None;
            // From far away it starts close by.
            let this = this as f64;
            if (self.at.value() - this).abs() > 3.0 {
                self.at.jump(this + 3.0 * (self.at.value() - this).signum());
            }
            self.at.set_target(this);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weeks() {
        let of = |year, month, day| week(time::start(year, month) + day - 1);
        assert_eq!(of(2026, 12, 31), 53);
        assert_eq!(of(2027, 1, 3), 53);
        assert_eq!(of(2027, 1, 4), 1);
        assert_eq!(of(2024, 12, 30), 1);
        assert_eq!(split(2026 * 12 + 11), (2026, 12));
    }
}
