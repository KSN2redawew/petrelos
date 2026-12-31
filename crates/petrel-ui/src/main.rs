// SPDX-License-Identifier: GPL-3.0-or-later
//! The PetrelOS interface on the phone's screen, drawn by the GPU.
//!
//!   petrel-ui [seconds=60] [hertz=120] [driver=FILE] [sysmem] [wait] [virtual] [play]
//!
//! `play` moves a finger by itself, to measure. `sysmem` turns off tiled drawing in Turnip. `wait` lets
//! the CPU wait for the GPU instead of the display. `virtual` takes a virtual screen instead. It
//! ends with the frame times it measured.

mod frame;
mod hand;
mod times;

use std::error::Error;
use std::os::fd::AsFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use petrel_display::{Fences, Image, Screen, Which};
use petrel_gpu::{Format, Gpu, LINEAR, Options};
use petrel_input::Touch;
use petrel_shell::Shell;
use rustix::event::{PollFd, PollFlags, Timespec, poll};

use frame::Painter;
use hand::Hand;
use times::Times;

const PICTURES: usize = 3;

struct Arguments {
    seconds: u64,
    hertz: u32,
    driver: Option<PathBuf>,
    which: Which,
    sysmem: bool,
    wait: bool,
    play: bool,
}

impl Arguments {
    fn parse(words: impl Iterator<Item = String>) -> Result<Self, Box<dyn Error>> {
        let mut found = Self {
            seconds: 60,
            hertz: 120,
            driver: None,
            which: Which::BuiltIn,
            sysmem: false,
            wait: false,
            play: false,
        };
        for word in words {
            match word.split_once('=') {
                Some(("seconds", value)) => found.seconds = value.parse()?,
                Some(("hertz", value)) => found.hertz = value.parse()?,
                Some(("driver", value)) => found.driver = Some(value.into()),
                _ => match word.as_str() {
                    "sysmem" => found.sysmem = true,
                    "wait" => found.wait = true,
                    "virtual" => found.which = Which::Virtual,
                    "play" => found.play = true,
                    _ => return Err(format!("unknown argument: {word}").into()),
                },
            }
        }
        Ok(found)
    }
}

fn main() -> Result<(), Box<dyn Error>> {
    let arguments = Arguments::parse(std::env::args().skip(1))?;
    if arguments.sysmem {
        // SAFETY: there is only this thread so far, and the driver reads it later.
        unsafe { std::env::set_var("TU_DEBUG", "sysmem") };
    }
    let gpu = Gpu::open(Options {
        driver: arguments.driver.clone(),
        features13: petrel_render::features(),
        ..Options::default()
    })?;
    println!("drawing with {}", gpu.driver().0);

    let mut screen = Screen::open_for_images(arguments.which, arguments.hertz)?;
    let (width, height) = screen.size();
    let size = (u32::try_from(width)?, u32::try_from(height)?);
    let hertz = screen.refresh_rate();
    println!("screen: {width}x{height} at {hertz} Hz");
    let mut pictures = Vec::with_capacity(PICTURES);
    for _ in 0..PICTURES {
        let usage = ash::vk::ImageUsageFlags::COLOR_ATTACHMENT;
        let picture = gpu.shared_image(Format::Xrgb8888, size, usage, &[LINEAR])?;
        screen.import(&Image {
            memory: picture.as_fd(),
            fourcc: picture.format().fourcc(),
            modifier: picture.modifier(),
            stride: picture.stride(),
            offset: picture.offset(),
        })?;
        pictures.push(picture);
    }
    let fences = !arguments.wait && screen.fences() != Fences::None && gpu.exports_sync_files();
    println!(
        "the {} waits for the GPU",
        if fences { "display" } else { "CPU" }
    );

    let mut painter = Painter::new(&gpu, size)?;
    let mut shell = Shell::new();
    let mut hand = Hand::new(arguments.play);
    // The phone's touch driver starts only after the screen is on, so this is tried again below.
    let mut touch = Touch::open().ok();
    let mut last_try = Instant::now();
    let mut times = Times::new(hertz);
    let mut free: Vec<usize> = (0..PICTURES).rev().collect();
    let period = 1.0 / f64::from(hertz);

    let began = Instant::now();
    let limit = Duration::from_secs(arguments.seconds);
    // A picture is queued for the next refresh, something has to be drawn, and the time since the
    // last picture.
    let (mut queued, mut stale, mut dt) = (false, true, period);
    let mut last_turn: Option<Duration> = None;
    let mut started = false;
    while began.elapsed() < limit {
        if let Some(panel) = &mut touch {
            panel.update()?;
        } else if !arguments.play && last_try.elapsed() > Duration::from_millis(250) {
            touch = Touch::open().ok();
            last_try = Instant::now();
        }

        if !queued && let Some(&next) = free.last() {
            let start = Instant::now();
            let now = began.elapsed().as_secs_f64();
            let finger = touch.as_ref().and_then(|t| hand.choose(t.fingers()));
            stale |= hand.guide(&mut shell, finger, now);
            if stale {
                free.pop();
                stale = shell.advance(dt);
                let fence = painter.draw(&pictures[next], &shell, fences)?;
                let mut waited = Duration::ZERO;
                if !fences {
                    let start = Instant::now();
                    painter.finish()?;
                    waited = start.elapsed();
                }
                let fence = fence.as_ref().map(|fence| fence.as_fd());
                if started {
                    screen.show_image(next, fence)?;
                } else {
                    screen.start_image(next, fence)?;
                    started = true;
                }
                queued = true;
                times.drawn(start.elapsed().saturating_sub(waited), painter.gpu_time());
            } else {
                // At rest. The next picture starts a new movement.
                last_turn = None;
                dt = period;
            }
        }

        let rest = limit.saturating_sub(began.elapsed());
        let most = Duration::from_millis(if queued {
            2000
        } else if touch.is_none() && !arguments.play {
            100
        } else if arguments.play {
            4
        } else {
            1000
        });
        let time = if queued { most } else { most.min(rest) };
        let time = Timespec {
            tv_sec: time.as_secs() as i64,
            tv_nsec: time.subsec_nanos().into(),
        };
        let mut sources = Vec::with_capacity(2);
        // The screen only answers to a queued picture, and a finger can wait until it is shown.
        if queued {
            sources.push(PollFd::new(&screen, PollFlags::IN));
        } else if let Some(touch) = &touch {
            sources.push(PollFd::new(touch, PollFlags::IN));
        }
        let ready = rustix::io::retry_on_intr(|| poll(&mut sources, Some(&time)))?;
        if queued {
            if ready == 0 {
                return Err("no answer from the display for 2 s".into());
            }
            if let Some(turn) = screen.turned()? {
                queued = false;
                free.extend(turn.free);
                if let Some(last) = last_turn {
                    let passed = (turn.at.saturating_sub(last)).as_secs_f64();
                    times.shown(passed);
                    // Movement goes by whole refreshes, so that a late wake-up does not show.
                    dt = (passed / period).round().clamp(1.0, 6.0) * period;
                }
                last_turn = Some(turn.at);
            }
        }
    }
    println!("{}", times.summary());
    // First the painter, which waits for the GPU, then the screen, then the pictures.
    drop(painter);
    drop(screen);
    drop(pictures);
    Ok(())
}
