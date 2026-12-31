// SPDX-License-Identifier: GPL-3.0-or-later
//! How long the CPU needs to describe a frame, for each kind of screen.

use std::time::Instant;

use petrel_render::{Scene, Text};
use petrel_shell::{Phase, Shell};

const FRAMES: usize = 600;

fn main() {
    let start = Instant::now();
    let mut known = Text::new();
    Shell::rehearse(&mut known, (1440, 3168));
    let time = start.elapsed().as_secs_f64() * 1000.0;
    let (letters, full) = known.drawn();
    println!("rehearsal: {time:.0} ms, {letters} letters, {full:.2} of the atlas");
    println!("            median      99%    worst   shapes");
    for pose in [
        "lock", "home", "opening", "beside", "recents", "controls", "clock", "writing", "calendar",
        "monitor", "flying", "settings", "power",
    ] {
        let mut shell = Shell::new();
        let (mut scene, text) = (Scene::default(), &mut known);
        shell.set_time(0.0, Some(1_798_744_500));
        shell.pose(pose);
        let mut times = Vec::with_capacity(FRAMES);
        for i in 0..FRAMES {
            let now = i as f64 / 120.0;
            shell.set_time(now, Some(1_798_744_500 + now as i64));
            // A finger that never rests keeps everything alive.
            let y = 500.0 + (now * 5.0).sin() as f32 * 120.0;
            let phase = if i == 0 { Phase::Down } else { Phase::Move };
            shell.touch(0, phase, 200.0, y, now);
            let start = Instant::now();
            shell.frame(1.0 / 120.0, &mut scene, text, (1440, 3168));
            times.push(start.elapsed().as_secs_f64() * 1000.0);
        }
        // The first frames draw every letter for the first time.
        let first = times[0];
        times.sort_by(f64::total_cmp);
        println!(
            "{pose:9} {:6.3} ms {:6.3} ms {:6.3} ms {:6}   first {first:.1} ms",
            times[FRAMES / 2],
            times[FRAMES * 99 / 100],
            times[FRAMES - 1],
            scene.len(),
        );
    }
}
