// SPDX-License-Identifier: GPL-3.0-or-later
//! Tests of the phone, by hand and by itself: does the glass feel, the screen shine, the motor move?

use petrel_render::{Align, Look, Rect, mix, rgb};

use crate::apps::App;
use crate::system::Request;
use crate::ui::{Feel, Id, Stack, Style, Ui, id, nth};
use crate::{FOAM, HEIGHT, MARGIN, MEDIUM, Phase, WIDTH, faded, icons};

const COLUMNS: usize = 9;
const ROWS: usize = 18;
/// Below the status bar, down to the edge that closes the app.
const FIELD: Rect = Rect::new(0.0, 52.0, WIDTH, HEIGHT - 52.0 - 30.0);
const DONE: Rect = Rect::new(WIDTH / 2.0 - 80.0, 400.0, 160.0, 56.0);
const SHADES: [u32; 8] = [
    0x000000, 0xFFFFFF, 0xFF0000, 0x00FF00, 0x0000FF, 0x101010, 0x808080, 0xE0E0E0,
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Page {
    Main,
    Touch,
    Shades,
    Motor,
    Light,
}

enum Step {
    To(Page),
    Back,
}

pub(crate) struct Check {
    pages: Stack<Page>,
    step: Option<Step>,
    cells: [bool; COLUMNS * ROWS],
    /// Fingers on the glass, and the most there were at once.
    fingers: Vec<(usize, f32, f32)>,
    most: usize,
    shade: usize,
    touch_works: bool,
    screen_works: bool,
    motor_works: bool,
    light_works: bool,
}

fn cell(i: usize) -> Rect {
    let (w, h) = (FIELD.w / COLUMNS as f32, FIELD.h / ROWS as f32);
    let (x, y) = ((i % COLUMNS) as f32, (i / COLUMNS) as f32);
    Rect::new(FIELD.x + x * w, FIELD.y + y * h, w, h)
}

/// Cells behind the button cannot be reached, so they do not count.
fn counts(i: usize) -> bool {
    let (x, y) = cell(i).center();
    !DONE.grow(16.0).contains(x, y)
}

impl Check {
    pub fn new() -> Self {
        Self {
            pages: Stack::new(Page::Main),
            step: None,
            cells: [false; COLUMNS * ROWS],
            fingers: Vec::new(),
            most: 0,
            shade: 0,
            touch_works: false,
            screen_works: false,
            motor_works: false,
            light_works: false,
        }
    }

    fn go(&mut self, page: Page) {
        self.cells.fill(false);
        self.fingers.clear();
        self.most = 0;
        self.shade = 0;
        self.step = Some(Step::To(page));
    }

    fn page(&mut self, ui: &mut Ui, page: Page) {
        let back = match page {
            Page::Main => ui.page(id("check"), "Test", false, |ui| self.list(ui)),
            Page::Touch => return self.touch(ui),
            Page::Shades => return self.shades(ui),
            Page::Motor => ui.page(id("check motor"), "Vibration", true, |ui| self.motor(ui)),
            Page::Light => ui.page(id("check light"), "Torch", true, |ui| self.light(ui)),
        };
        if back {
            self.step = Some(Step::Back);
        }
    }

    fn list(&mut self, ui: &mut Ui) -> f32 {
        ui.y = 148.0;
        let light = ui.system.can_light;
        let teal = rgb(0x2C7F86, 1.0);
        let tests = [
            (Page::Touch, icons::DRAW, "Touch", self.touch_works),
            (Page::Shades, icons::SUN, "Screen", self.screen_works),
            (Page::Motor, icons::VIBRATE, "Vibration", self.motor_works),
            (Page::Light, icons::TORCH, "Torch", self.light_works),
        ];
        let tests = &tests[..if light { 4 } else { 3 }];
        ui.card(tests.len());
        for (i, &(page, icon, title, works)) in tests.iter().enumerate() {
            let result = if works { "Works" } else { "" };
            if ui.link(nth(id("check"), i), Some((icon, teal)), title, result) {
                self.go(page);
            }
        }
        if ui.system.can_measure {
            ui.space(12.0);
            ui.card(2);
            let slate = rgb(0x4B5F8A, 1.0);
            let result = ui.system.measurement.clone();
            let icon = Some((icons::PULSE, slate));
            if ui.link(id("check smooth"), icon, "Smoothness", &result) {
                ui.system.requests.push(Request::Measure);
            }
            let result = ui.system.rush.clone();
            let icon = Some((icons::WAVE, slate));
            if ui.link(id("check rush"), icon, "Fast apps", &result) {
                ui.system.requests.push(Request::Rush);
            }
            ui.note("These two move by themselves for half a minute. Touch the screen to stop.");
        }
        ui.space(12.0);
        ui.card_of(52.0);
        let battery = match ui.system.charge {
            Some(charge) if charge.charging => format!("{}%, charging", charge.percent),
            Some(charge) => format!("{}%", charge.percent),
            None => "Not measured".to_owned(),
        };
        ui.info("Battery", &battery);
        ui.y
    }

    fn touch(&mut self, ui: &mut Ui) {
        let t = ui.theme;
        let all = Rect::new(0.0, 0.0, WIDTH, HEIGHT);
        ui.p.shape(all, Look::paint(t.paper, 0.0));
        for s in ui.drag(id("check field"), FIELD) {
            let known = self.fingers.iter().position(|finger| finger.0 == s.finger);
            let from = known.map_or((s.x, s.y), |i| (self.fingers[i].1, self.fingers[i].2));
            self.mark(from, (s.x, s.y));
            match (s.phase, known) {
                (Phase::Up | Phase::Cancel, Some(i)) => drop(self.fingers.remove(i)),
                (Phase::Up | Phase::Cancel, None) => {}
                (_, Some(i)) => self.fingers[i] = (s.finger, s.x, s.y),
                (_, None) => self.fingers.push((s.finger, s.x, s.y)),
            }
            self.most = self.most.max(self.fingers.len());
        }
        for i in 0..self.cells.len() {
            let lit = ui.to(nth(id("cell"), i), f32::from(self.cells[i]), 0.25, 0.8);
            let r = cell(i);
            let r = Rect::new(r.x + 1.5, r.y + 1.5, r.w - 3.0, r.h - 3.0);
            let color = mix(faded(t.ink, 0.06), t.accent, lit.clamp(0.0, 1.0));
            ui.p.shape(r, Look::paint(color, 7.0));
        }
        for &(_, x, y) in &self.fingers {
            let ring = Rect::new(x - 34.0, y - 34.0, 68.0, 68.0);
            ui.p.shape(ring, Look::paint(faded(t.ink, 0.22), 34.0));
        }
        let left = (0..self.cells.len()).filter(|&i| counts(i) && !self.cells[i]);
        let left = left.count();
        if left == 0 && !self.touch_works {
            self.touch_works = true;
            ui.feel(Feel::Heavy);
        }
        let label = if left == 0 {
            "It all works".to_owned()
        } else {
            format!("{left} left")
        };
        let back = DONE.grow(10.0);
        ui.p.shape(back, Look::paint(t.paper, 34.0));
        if ui.button(id("check done"), DONE, &label, Style::Accent) {
            self.step = Some(Step::Back);
        }
        let most = format!("At most {} at once", self.most);
        let (x, y) = (WIDTH / 2.0, DONE.y + DONE.h + 38.0);
        let behind = Rect::new(x - 86.0, y - 20.0, 172.0, 29.0);
        ui.p.shape(behind, Look::paint(t.paper, 14.0));
        ui.p.text(x, y, &most, 15.0, MEDIUM, t.ink, Align::Center);
    }

    /// Everything between two places counts: a quick finger is not seen in each cell.
    fn mark(&mut self, from: (f32, f32), to: (f32, f32)) {
        let steps = ((to.0 - from.0).hypot(to.1 - from.1) / 8.0).ceil().max(1.0) as usize;
        for step in 0..=steps {
            let t = step as f32 / steps as f32;
            let (x, y) = (from.0 + (to.0 - from.0) * t, from.1 + (to.1 - from.1) * t);
            if let Some(i) = (0..self.cells.len()).find(|&i| cell(i).contains(x, y)) {
                self.cells[i] = true;
            }
        }
    }

    fn shades(&mut self, ui: &mut Ui) {
        let all = Rect::new(0.0, 0.0, WIDTH, HEIGHT);
        let color = rgb(SHADES[self.shade], 1.0);
        ui.p.shape(all, Look::paint(color, 0.0));
        if self.shade == 0 {
            let hint = "Tap for the next colour, and look for spots";
            let (x, y) = (WIDTH / 2.0, HEIGHT / 2.0);
            ui.p.text(x, y, hint, 16.0, MEDIUM, faded(FOAM, 0.7), Align::Center);
        }
        if ui.tap(id("check shade"), FIELD) {
            if self.shade + 1 < SHADES.len() {
                self.shade += 1;
            } else {
                self.screen_works = true;
                self.step = Some(Step::Back);
            }
        }
    }

    fn motor(&mut self, ui: &mut Ui) -> f32 {
        ui.y = 148.0;
        ui.card(3);
        let kinds = [
            ("Light", Feel::Tick),
            ("Click", Feel::Click),
            ("Strong", Feel::Heavy),
        ];
        for (i, (title, feel)) in kinds.into_iter().enumerate() {
            if ui.link(nth(id("check feel"), i), None, title, "Tap to feel it") {
                ui.feel(feel);
            }
        }
        ui.space(16.0);
        self.answer(ui, id("check felt"), "I felt it", |check| {
            &mut check.motor_works
        })
    }

    fn light(&mut self, ui: &mut Ui) -> f32 {
        ui.y = 148.0;
        ui.card_of(72.0);
        let on = ui.system.torch;
        if ui.switch(
            id("check torch"),
            "Torch",
            "The light beside the camera",
            on,
        ) {
            ui.system.torch = !on;
        }
        ui.space(16.0);
        self.answer(ui, id("check lit"), "It shines", |check| {
            &mut check.light_works
        })
    }

    /// A button for what only a person can tell.
    fn answer(
        &mut self,
        ui: &mut Ui,
        key: Id,
        label: &str,
        result: impl Fn(&mut Self) -> &mut bool,
    ) -> f32 {
        let r = Rect::new(MARGIN, ui.y, WIDTH - MARGIN * 2.0, 60.0);
        if ui.button(key, r, label, Style::Accent) {
            *result(self) = true;
            self.step = Some(Step::Back);
        }
        r.y + r.h
    }
}

impl App for Check {
    fn closed(&mut self) {
        self.pages.jump(&[Page::Main]);
    }

    fn show(&mut self, ui: &mut Ui) {
        let mut pages = std::mem::replace(&mut self.pages, Stack::new(Page::Main));
        pages.show(ui, |ui, page| self.page(ui, page));
        match self.step.take() {
            Some(Step::To(page)) => pages.push(page),
            Some(Step::Back) => pages.pop(),
            None => {}
        }
        self.pages = pages;
    }

    #[cfg(test)]
    fn text(&self) -> String {
        if self.touch_works { "touch" } else { "" }.to_owned()
    }

    fn pose(&mut self, name: &str) {
        match name {
            "touch" => {
                self.mark((20.0, 80.0), (370.0, 330.0));
                self.mark((40.0, 760.0), (350.0, 520.0));
                self.pages.jump(&[Page::Main, Page::Touch]);
            }
            _ => self.pages.jump(&[Page::Main]),
        }
    }
}
