// SPDX-License-Identifier: GPL-3.0-or-later
//! A picture of the screen was taken: a flash, and a small print of it in the corner that leads to the
//! file.

use std::path::PathBuf;

use petrel_motion::Spring;
use petrel_render::{Align, Glass, Look, Painter, Rect, Stamp, rgb};

use crate::wifi::fit;
use crate::{FOAM, HEIGHT, INK, MEDIUM, WIDTH, lerp, part, time};

/// How long the print stays, in seconds.
const STAYS: f64 = 4.0;
/// The print with its white frame. There is room for a word below the picture.
const WIDE: f32 = 100.0;
const EDGE: f32 = 5.0;
const FOOT: f32 = 25.0;
const PICTURE: f32 = (WIDE - EDGE * 2.0) * HEIGHT / WIDTH;
const PLACE: Rect = Rect::new(
    16.0,
    HEIGHT - 52.0 - PICTURE - EDGE - FOOT,
    WIDE,
    PICTURE + EDGE + FOOT,
);

struct Print {
    /// None until the picture is small enough, which takes a moment.
    stamp: Option<Stamp>,
    saved: Option<Result<PathBuf, String>>,
    since: f64,
    /// 0 somewhere in the middle, 1 in its place.
    come: Spring,
    /// How far it is to the left of its place.
    aside: Spring,
    leaves: bool,
}

#[derive(Default)]
pub(crate) struct Shot {
    /// 1 when the picture is taken, and then it fades.
    flash: f64,
    print: Option<Print>,
    /// The finger on the print, where it began, and how far it has come.
    finger: Option<(usize, f32, f32)>,
}

pub(crate) enum Tap {
    Nothing,
    /// The finger is not for anybody else.
    Taken,
    Open(PathBuf),
}

impl Shot {
    pub fn begin(&mut self, now: f64) {
        self.flash = 1.0;
        self.finger = None;
        self.print = Some(Print {
            stamp: None,
            saved: None,
            since: now,
            come: Spring::new(0.0, 0.42, 0.86),
            aside: Spring::new(0.0, 0.3, 1.0),
            leaves: false,
        });
    }

    pub fn show(&mut self, stamp: Stamp) {
        if let Some(print) = &mut self.print {
            print.stamp = Some(stamp);
            print.come.set_target(1.0);
        }
    }

    pub fn saved(&mut self, result: Result<PathBuf, String>) {
        if let Some(print) = &mut self.print {
            print.saved = Some(result);
        }
    }

    /// True if it begins to leave.
    pub fn check(&mut self, now: f64) -> bool {
        let Some(print) = &mut self.print else {
            return false;
        };
        let over = self.finger.is_none() && !print.leaves && now - print.since > STAYS;
        if over {
            print.leave();
        }
        over
    }

    /// The screen goes off.
    pub fn forget(&mut self) {
        *self = Self::default();
    }

    pub fn down(&mut self, finger: usize, (x, y): (f32, f32)) -> Tap {
        let there = self
            .print
            .as_ref()
            .is_some_and(|print| print.stamp.is_some() && !print.leaves);
        if there && self.finger.is_none() && PLACE.contains(x, y) {
            self.finger = Some((finger, x, 0.0));
            return Tap::Taken;
        }
        Tap::Nothing
    }

    pub fn moved(&mut self, finger: usize, x: f32) -> Tap {
        match (&mut self.finger, &mut self.print) {
            (Some((own, from, far)), Some(print)) if *own == finger => {
                *far = x - *from;
                print.aside.hold(f64::from(far.min(0.0)));
                Tap::Taken
            }
            _ => Tap::Nothing,
        }
    }

    pub fn up(&mut self, finger: usize, cancelled: bool, now: f64) -> Tap {
        let Some((_, _, far)) = self.finger.take_if(|own| own.0 == finger) else {
            return Tap::Nothing;
        };
        let Some(print) = &mut self.print else {
            return Tap::Taken;
        };
        print.aside.release(0.0);
        print.aside.set_target(0.0);
        print.since = now;
        if far < -24.0 {
            print.leave();
        } else if far.abs() < 9.0
            && !cancelled
            && let Some(Ok(path)) = &print.saved
        {
            let path = path.clone();
            print.leave();
            return Tap::Open(path);
        }
        Tap::Taken
    }

    /// Draws it over everything. True while it moves.
    pub fn draw(&mut self, p: &mut Painter, dt: f64) -> bool {
        let mut moving = false;
        if let Some(print) = &mut self.print {
            print.come.advance(dt);
            print.aside.advance(dt);
            moving |= !print.come.settled(0.001) | !print.aside.settled(0.1);
            print.draw(p);
            if print.leaves && print.aside.value() < f64::from(-WIDE - 30.0) {
                self.print = None;
            }
        }
        if self.flash > 0.0 {
            let all = Rect::new(0.0, 0.0, WIDTH, HEIGHT);
            let light = (self.flash * self.flash) as f32 * 0.75;
            p.shape(all, Look::paint(rgb(0xFFFFFF, light), 0.0));
            self.flash -= dt * 3.2;
            moving = true;
        }
        moving
    }
}

impl Print {
    fn leave(&mut self) {
        self.leaves = true;
        self.aside.set_target(f64::from(-WIDE - 60.0));
    }

    fn draw(&self, p: &mut Painter) {
        if let Some(Err(why)) = &self.saved {
            let r = Rect::new(16.0, HEIGHT - 100.0, WIDTH - 32.0, 48.0);
            let x = self.aside.value() as f32 * 4.0;
            p.group((x, 0.0), 1.0, (0.0, 0.0), 1.0, |p| {
                p.shape(r, Look::glass(rgb(0x0C2933, 0.86), 24.0, Glass::Own(5.0)));
                let why = format!("No picture: {why}");
                let why = fit(p, &why, 15.0, MEDIUM, r.w - 40.0);
                let y = r.center().1 + 5.0;
                p.text(r.x + 20.0, y, &why, 15.0, MEDIUM, FOAM, Align::Left);
            });
            return;
        }
        let Some(stamp) = &self.stamp else {
            return;
        };
        let come = self.come.value() as f32;
        // It starts as large as it can be without showing how coarse it is.
        let size = lerp(2.3, 1.0, come);
        let (cx, cy) = PLACE.center();
        let way = (
            lerp(WIDTH / 2.0 - cx, 0.0, come) + self.aside.value() as f32,
            lerp(HEIGHT / 2.0 - cy, 0.0, come),
        );
        p.group(way, size, (cx, cy), part(come, 0.0, 0.25), |p| {
            p.shadow(PLACE, 12.0, 14.0, rgb(0x02090D, 0.4));
            p.shape(PLACE, Look::paint(rgb(0xFBFDFC, 1.0), 12.0));
            let picture = Rect::new(PLACE.x + EDGE, PLACE.y + EDGE, WIDE - EDGE * 2.0, PICTURE);
            p.stamped(picture, 8.0, stamp);
            let y = PLACE.y + PLACE.h - 8.5;
            p.text(cx, y, "Pictures", 13.0, MEDIUM, INK, Align::Center);
        });
    }
}

/// What the file is called.
pub(crate) fn name(wall: Option<i64>) -> String {
    let Some(wall) = wall else {
        return "Screenshot.png".to_owned();
    };
    let (day, month, year) = time::date(wall);
    let second = wall.rem_euclid(86_400);
    format!(
        "Screenshot {year}-{month:02}-{day:02} {:02}.{:02}.{:02}.png",
        second / 3600,
        second / 60 % 60,
        second % 60
    )
}

/// A made-up one, for pictures.
pub(crate) fn pose() -> Option<Stamp> {
    let (w, h) = (180_u32, 396_u32);
    let pixel = |i: u32| {
        let down = (i / w * 255 / h) as u8;
        [30 + down / 3, 90 + down / 3, 110 + down / 4, 255]
    };
    Stamp::new((w, h), (0..w * h).flat_map(pixel).collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::Phone;

    fn taken() -> Phone {
        let mut phone = Phone::new("home");
        phone.rest();
        phone.shell.begin_shot();
        phone.shell.show_shot(pose().unwrap());
        phone.rest();
        phone
    }

    #[test]
    fn names_tell_the_time() {
        assert_eq!(name(None), "Screenshot.png");
        let name = name(Some(1_798_744_500));
        assert_eq!(name, "Screenshot 2026-12-31 19.15.00.png");
    }

    #[test]
    fn the_print_leads_to_the_file() {
        let mut phone = taken();
        phone.tap(PLACE.center());
        phone.rest();
        assert_eq!(phone.showing(), "home", "it is not saved yet");
        let path = PathBuf::from("/home/Pictures/Screenshot.png");
        phone.shell.shot_saved(Ok(path.clone()));
        phone.tap(PLACE.center());
        phone.rest();
        assert_eq!(phone.showing(), "Files");
        let asked = phone.shell.file_commands();
        let opens = |command: &crate::FileCommand| matches!(command, crate::FileCommand::Open(opened) if *opened == path);
        assert!(asked.iter().any(|(_, command)| opens(command)), "{asked:?}");
    }

    #[test]
    fn it_does_not_open_the_lock() {
        let mut phone = Phone::new("lock");
        phone.shell.begin_shot();
        phone.shell.show_shot(pose().unwrap());
        phone
            .shell
            .shot_saved(Ok("/home/Pictures/Screenshot.png".into()));
        phone.rest();
        phone.tap(PLACE.center());
        phone.rest();
        assert_eq!(phone.showing(), "lock");
    }

    #[test]
    fn it_leaves_by_itself_or_with_a_finger() {
        let mut phone = taken();
        let (shown, now) = (phone.scene.len(), phone.now);
        assert!(!phone.shell.shot.check(now + 1.0));
        assert!(phone.shell.shot.check(now + 5.0));
        phone.rest();
        assert!(phone.scene.len() < shown);
        let mut phone = taken();
        let (x, y) = PLACE.center();
        phone.swipe((x, y), (x - 45.0, y), 0.1);
        phone.rest();
        assert!(phone.scene.len() < shown);
        assert_eq!(phone.showing(), "home");
    }
}
