// SPDX-License-Identifier: GPL-3.0-or-later
//! The apps. Each one keeps its own state and describes its page in `show`.

mod calculator;
mod calendar;
mod check;
mod clock;
mod draw;
mod files;
mod glide;
mod monitor;
mod notes;
mod settings;
mod sheet;
mod viewer;
mod wifi;

use petrel_render::Icon;

use crate::icons;
use crate::ui::Ui;

pub(crate) use clock::left as time_left;

pub(crate) trait App {
    /// Draws the app and answers touches. The page is `WIDTH` by `HEIGHT` points; the top 48 belong to
    /// the status bar, and the last 30 to the edge that closes the app.
    fn show(&mut self, ui: &mut Ui);

    /// Its card was thrown away. It begins at its first page the next time, but forgets nothing that
    /// somebody made in it.
    fn closed(&mut self) {}

    /// Goes to one of its pages, because something outside of it leads there.
    fn visit(&mut self, _page: &str) {}

    /// Goes to a state for pictures.
    fn pose(&mut self, _name: &str) {}

    /// Everything that was written in it.
    #[cfg(test)]
    fn text(&self) -> String {
        String::new()
    }
}

pub(crate) struct Info {
    pub name: &'static str,
    pub icon: Icon,
    pub color: u32,
}

const fn info(name: &'static str, icon: Icon, color: u32) -> Info {
    Info { name, icon, color }
}

/// In the order in which they are on the home screen at first: four in the dock, then the rest.
pub(crate) const APPS: [Info; 10] = [
    info("Clock", icons::CLOCK, 0x1B5263),
    info("Notes", icons::NOTES, 0xB08429),
    info("Draw", icons::DRAW, 0xB9654B),
    info("Settings", icons::SETTINGS, 0x4B5F8A),
    info("Calendar", icons::CALENDAR, 0x9C4560),
    info("Calculator", icons::CALCULATOR, 0x47506B),
    info("Monitor", icons::MONITOR, 0x3B7350),
    info("Glide", icons::BIRD, 0x2C7F86),
    info("Test", icons::PULSE, 0x6A5A8C),
    info("Files", icons::FOLDER, 0x3F6E9A),
];
pub(crate) const CLOCK: usize = 0;
pub(crate) const NOTES: usize = 1;
pub(crate) const DRAW: usize = 2;
pub(crate) const SETTINGS: usize = 3;
pub(crate) const FILES: usize = 9;

pub(crate) fn all() -> Vec<Box<dyn App>> {
    vec![
        Box::new(clock::Clock::new()),
        Box::new(notes::Notes::new()),
        Box::new(draw::Draw::new()),
        Box::new(settings::Settings::new()),
        Box::new(calendar::Calendar::new()),
        Box::new(calculator::Calculator::default()),
        Box::new(monitor::Monitor::new()),
        Box::new(glide::Glide::new()),
        Box::new(check::Check::new()),
        Box::new(files::Files::new()),
    ]
}
