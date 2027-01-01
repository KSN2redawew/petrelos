// SPDX-License-Identifier: GPL-3.0-or-later
//! Pictures of the screen, for the power key together with volume down.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use petrel_render::Stamp;
use petrel_shell::Shell;

/// The small one is so many times smaller.
const SMALLER: usize = 5;

enum News {
    Small(Stamp),
    Saved(Result<PathBuf, String>),
}

pub struct Shots {
    tell: Sender<News>,
    news: Receiver<News>,
}

impl Shots {
    pub fn new() -> Self {
        let (tell, news) = channel();
        Self { tell, news }
    }

    /// Saves what the screen shows, on a thread of its own. `pixels` are blue, green, red and nothing,
    /// row by row.
    pub fn take(&self, pixels: Vec<u8>, (width, height): (u32, u32), name: String) {
        let tell = self.tell.clone();
        let work = move || {
            // The interface is gone if nobody listens.
            if let Some(stamp) = shrink(&pixels, width as usize, height as usize) {
                let _ = tell.send(News::Small(stamp));
            }
            let colors = pixels.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0]]);
            let colors: Vec<u8> = colors.collect();
            let saved = petrel_files::save_picture("/".into(), &name, (width, height), &colors);
            match &saved {
                Ok(path) => println!("screenshot: {}", path.display()),
                Err(why) => println!("no screenshot: {why}"),
            }
            let _ = tell.send(News::Saved(saved));
        };
        if let Err(error) = thread::Builder::new().name("screenshot".into()).spawn(work) {
            let _ = self.tell.send(News::Saved(Err(error.to_string())));
        }
    }

    /// Hands over what is new. True if the picture changes with it.
    pub fn exchange(&self, shell: &mut Shell) -> bool {
        let mut new = false;
        for news in self.news.try_iter() {
            new = true;
            match news {
                News::Small(stamp) => shell.show_shot(stamp),
                News::Saved(result) => shell.shot_saved(result),
            }
        }
        new
    }
}

/// Every pixel is the middle of those that it stands for.
fn shrink(pixels: &[u8], width: usize, height: usize) -> Option<Stamp> {
    let (w, h) = (width / SMALLER, height / SMALLER);
    let mut small = Vec::with_capacity(w * h * 4);
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0_u32; 3];
            for row in 0..SMALLER {
                let start = ((y * SMALLER + row) * width + x * SMALLER) * 4;
                for pixel in pixels.get(start..start + SMALLER * 4)?.chunks_exact(4) {
                    for (sum, color) in sum.iter_mut().zip([pixel[2], pixel[1], pixel[0]]) {
                        *sum += u32::from(color);
                    }
                }
            }
            let count = (SMALLER * SMALLER) as u32;
            small.extend(sum.map(|sum| (sum / count) as u8));
            small.push(255);
        }
    }
    Stamp::new((w as u32, h as u32), small)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_small_one_has_the_same_shape() {
        let pixels = [10, 20, 30, 0].repeat(50 * 110);
        let small = shrink(&pixels, 50, 110).unwrap();
        assert_eq!(small.size(), (10, 22));
        assert!(shrink(&pixels[..400], 50, 110).is_none());
    }
}
