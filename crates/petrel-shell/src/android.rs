// SPDX-License-Identifier: GPL-3.0-or-later
//! What the shell and whoever runs Android apps say to each other. The shell never sees an app's code:
//! it sends touches and gets lists of things to draw.

use std::path::PathBuf;
use std::sync::Arc;

use petrel_render::{Color, Face, Stamp};

use crate::system::System;
use crate::{BOLD, HEIGHT, Phase, REGULAR, WIDTH};

/// How many Android apps the home screen has room for.
pub(crate) const GUESTS: usize = 6;
/// What the shell keeps of each app: the status bar, and the way back.
pub(crate) const HEAD: f32 = 92.0;
const FOOT: f32 = 30.0;
/// The part of the screen that an Android app has, in points.
pub const ANDROID_SIZE: (f32, f32) = (WIDTH, HEIGHT - HEAD - FOOT);

/// The letters of Android apps, for whoever has to know how wide they are.
pub fn android_face(bold: bool) -> Face {
    if bold { BOLD } else { REGULAR }
}

/// What an .apk file says about itself.
#[derive(Clone, Debug, Default)]
pub struct AndroidInfo {
    pub package: String,
    pub name: String,
    pub version: String,
    pub icon: Option<Arc<Stamp>>,
    /// The names of what it wants to be allowed.
    pub wants: Vec<String>,
}

/// One thing to draw, in points from the top left corner of the app.
#[derive(Clone, Debug)]
pub enum AndroidDraw {
    Shape {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: Color,
    },
    Outline {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        width: f32,
        color: Color,
    },
    Text {
        x: f32,
        baseline: f32,
        size: f32,
        bold: bool,
        color: Color,
        text: String,
    },
    Picture {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        picture: Arc<Stamp>,
    },
    /// Only what is within is seen, until the `Pop` that belongs to it.
    Clip {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    Pop,
    Line {
        from: (f32, f32),
        to: (f32, f32),
        width: f32,
        color: Color,
    },
}

#[derive(Clone, Debug, Default)]
pub struct AndroidFrame {
    pub draws: Vec<AndroidDraw>,
    /// A text field waits for letters.
    pub types: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum AndroidCommand {
    /// Reads what an .apk file says about itself.
    Look(PathBuf),
    /// Runs one in a place on the home screen, instead of what ran there.
    Start {
        slot: usize,
        path: PathBuf,
        dark: bool,
    },
    Touch {
        slot: usize,
        phase: Phase,
        x: f32,
        y: f32,
    },
    Type {
        slot: usize,
        text: String,
    },
    Delete(usize),
    Back(usize),
    /// Whether anybody sees it. If not, it rests.
    Show {
        slot: usize,
        seen: bool,
    },
    Stop(usize),
}

#[derive(Clone, Debug)]
pub enum AndroidNews {
    Looked {
        path: PathBuf,
        info: Result<AndroidInfo, String>,
    },
    Frame {
        slot: usize,
        frame: Arc<AndroidFrame>,
    },
    /// A short message.
    Says {
        slot: usize,
        text: String,
    },
    Vibrates {
        slot: usize,
        long: bool,
    },
    /// It is over. If it did not end by itself, this is why.
    Over {
        slot: usize,
        why: Option<String>,
    },
}

impl AndroidNews {
    fn slot(&self) -> Option<usize> {
        match self {
            Self::Looked { .. } => None,
            Self::Frame { slot, .. }
            | Self::Says { slot, .. }
            | Self::Vibrates { slot, .. }
            | Self::Over { slot, .. } => Some(*slot),
        }
    }
}

/// An Android app that is on the home screen.
#[derive(Clone, Debug)]
pub(crate) struct Guest {
    pub path: PathBuf,
    pub info: AndroidInfo,
}

/// What the shell knows about Android apps.
#[derive(Default)]
pub(crate) struct Guests {
    /// Whether there is somebody who can run them.
    pub can_run: bool,
    pub all: [Option<Guest>; GUESTS],
    /// The .apk file that was looked at last.
    pub looked: Option<(PathBuf, Result<AndroidInfo, String>)>,
    pub commands: Vec<AndroidCommand>,
    news: Vec<AndroidNews>,
    /// The app that shall be opened, or taken from the home screen, by its place among all.
    pub opens: Option<usize>,
    pub leaves: Option<usize>,
    /// The app in front has ended by itself.
    pub over: bool,
}

impl Guests {
    /// True if the picture changes with it.
    pub fn tell(&mut self, news: Vec<AndroidNews>) -> bool {
        let new = !news.is_empty() || !self.can_run;
        self.can_run = true;
        for news in news {
            match news {
                AndroidNews::Looked { path, info } => self.looked = Some((path, info)),
                // Only the newest picture counts.
                AndroidNews::Frame { slot, .. } => {
                    let old = |news: &AndroidNews| matches!(news, AndroidNews::Frame { slot: of, .. } if *of == slot);
                    self.news.retain(|news| !old(news));
                    self.news.push(news);
                }
                _ => self.news.push(news),
            }
        }
        new
    }

    /// What is new about one app.
    pub fn news(&mut self, slot: usize) -> Vec<AndroidNews> {
        self.news
            .extract_if(.., |news| news.slot() == Some(slot))
            .collect()
    }

    pub fn find(&self, package: &str) -> Option<usize> {
        let same = |guest: &Option<Guest>| {
            guest
                .as_ref()
                .is_some_and(|guest| guest.info.package == package)
        };
        self.all.iter().position(same)
    }

    /// Puts an app on the home screen, or the newer one in the place of the old. `None` if there is no
    /// room.
    pub fn add(&mut self, path: PathBuf, info: AndroidInfo) -> Option<usize> {
        let free = || self.all.iter().position(Option::is_none);
        let slot = self.find(&info.package).or_else(free)?;
        self.all[slot] = Some(Guest { path, info });
        Some(slot)
    }

    pub fn remove(&mut self, slot: usize) {
        self.all[slot] = None;
        self.commands.push(AndroidCommand::Stop(slot));
        self.news(slot);
    }
}

impl System {
    pub fn guest(&self, slot: usize) -> Option<&Guest> {
        self.android.all.get(slot)?.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(package: &str) -> AndroidInfo {
        AndroidInfo {
            package: package.to_owned(),
            ..AndroidInfo::default()
        }
    }

    #[test]
    fn an_app_has_one_place_and_the_newest_frame_counts() {
        let mut guests = Guests::default();
        assert_eq!(guests.add("/a.apk".into(), info("a")), Some(0));
        assert_eq!(guests.add("/b.apk".into(), info("b")), Some(1));
        assert_eq!(guests.add("/a2.apk".into(), info("a")), Some(0));
        for i in 2..GUESTS {
            let name = format!("c{i}");
            assert_eq!(guests.add("/c.apk".into(), info(&name)), Some(i));
        }
        assert_eq!(guests.add("/d.apk".into(), info("d")), None);
        guests.remove(1);
        assert_eq!(guests.add("/d.apk".into(), info("d")), Some(1));

        let frame = |slot, types| AndroidNews::Frame {
            slot,
            frame: Arc::new(AndroidFrame {
                types,
                ..AndroidFrame::default()
            }),
        };
        assert!(guests.tell(vec![frame(0, false), frame(1, false), frame(0, true)]));
        let news = guests.news(0);
        assert!(matches!(&news[..], [AndroidNews::Frame { frame, .. }] if frame.types));
        assert_eq!(guests.news(1).len(), 1);
        assert!(guests.news(1).is_empty());
        assert!(!guests.tell(Vec::new()));
    }
}
