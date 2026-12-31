// SPDX-License-Identifier: GPL-3.0-or-later
use petrel_apk::*;
use std::time::Instant;

struct Font;
impl Measure for Font {
    fn width(&self, t: &str, s: f32, _: bool) -> f32 {
        t.chars().count() as f32 * s * 0.5
    }
}
fn tap(app: &mut App, x: f32, y: f32) {
    app.touch(Touch::Down, x, y);
    app.touch(Touch::Up, x, y);
}
fn run(data: Vec<u8>, game: bool) -> Result<(), String> {
    let apk = Apk::read(data)?;
    let name = apk.info().package;
    let screen = Screen {
        width: 360.,
        height: 640.,
        density: 2.,
        dark: false,
    };
    let mut app = App::start(apk, screen, Store::default(), Box::new(Font))?;
    if game {
        tap(&mut app, 150., 120.);
        tap(&mut app, 160., 170.);
        app.tick(0);
        if !app
            .frame()
            .iter()
            .any(|d| matches!(d, Draw::Picture { .. }))
        {
            return Err(format!("game frame missing {:?}", app.problems()));
        }
    }
    let count = if game { 120 } else { 3000 };
    let before = app.instructions();
    let start = Instant::now();
    for i in 1..=count {
        if game {
            if !app.tick(i * 1000 / 60) {
                return Err(format!("missed frame {i} {:?}", app.problems()));
            }
        } else if i % 2 == 1 {
            tap(&mut app, 60., 120.)
        } else {
            tap(&mut app, 240., 280.)
        }
        std::hint::black_box(app.frame());
        if let Some(e) = app.problems().first() {
            return Err(e.clone());
        }
    }
    let seconds = start.elapsed().as_secs_f64();
    let instructions = app.instructions() - before;
    println!(
        "{name} {count} frames, {:.3} ms/frame, {} instructions/frame, {:.1} million instructions/s",
        seconds * 1000. / count as f64,
        instructions / count,
        instructions as f64 / seconds / 1e6
    );
    Ok(())
}
fn main() -> Result<(), String> {
    run(include_bytes!("../tests/apps/Target.apk").to_vec(), false)?;
    if let Some(path) = std::env::args_os().nth(1) {
        run(std::fs::read(path).map_err(|e| e.to_string())?, true)?;
    }
    Ok(())
}
