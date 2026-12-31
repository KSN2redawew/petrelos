// SPDX-License-Identifier: GPL-3.0-or-later
//! The test picture: colour stripes, a moving bar, and a dot under each finger.

use petrel_display::Frame;
use petrel_input::Finger;

/// Bytes per pixel: blue, green, red, unused.
const PIXEL: usize = 4;
const BAR: [u8; PIXEL] = [0xf0, 0xf0, 0xf0, 0];
const DOTS: [[u8; PIXEL]; 5] = [
    [0x30, 0xc0, 0xff, 0],
    [0x60, 0xe0, 0x60, 0],
    [0xff, 0xa0, 0x40, 0],
    [0xb0, 0x60, 0xff, 0],
    [0xf0, 0xf0, 0x40, 0],
];

#[derive(Debug, Clone, Copy)]
struct Area {
    left: usize,
    top: usize,
    right: usize,
    bottom: usize,
}

pub struct Picture {
    width: usize,
    height: usize,
    background: Vec<u8>,
    /// For each of the screen's buffers, what was drawn over the background. None: nothing drawn yet.
    drawn: Vec<Option<Vec<Area>>>,
}

impl Picture {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            background: background(width, height),
            drawn: Vec::new(),
        }
    }

    pub fn draw(&mut self, frame: &mut Frame, time: f32, fingers: &[Finger], full: bool) {
        if self.drawn.len() <= frame.index {
            self.drawn.resize_with(frame.index + 1, || None);
        }
        let everything = Area {
            left: 0,
            top: 0,
            right: self.width,
            bottom: self.height,
        };
        let old = match self.drawn[frame.index].take() {
            Some(areas) if !full => areas,
            _ => vec![everything],
        };
        for area in old {
            self.restore(frame, area);
        }

        let mut areas = vec![self.bar(frame, time)];
        for finger in fingers {
            areas.push(self.dot(frame, finger));
        }
        self.drawn[frame.index] = Some(areas);
    }

    fn restore(&self, frame: &mut Frame, area: Area) {
        for y in area.top..area.bottom {
            let from = (y * self.width + area.left) * PIXEL;
            let to = y * frame.stride + area.left * PIXEL;
            let size = (area.right - area.left) * PIXEL;
            frame.pixels[to..to + size].copy_from_slice(&self.background[from..from + size]);
        }
    }

    /// Crosses the screen and comes back in 2 seconds, always at the same speed.
    fn bar(&self, frame: &mut Frame, time: f32) -> Area {
        let size = self.width / 12;
        let phase = (time / 2.0).fract() * 2.0;
        let position = if phase < 1.0 { phase } else { 2.0 - phase };
        let left = (position * (self.width - size) as f32) as usize;
        let area = Area {
            left,
            top: self.height / 3,
            right: left + size,
            bottom: self.height / 3 + size * 2,
        };
        for y in area.top..area.bottom {
            fill(frame, y, area.left, area.right, BAR);
        }
        area
    }

    fn dot(&self, frame: &mut Frame, finger: &Finger) -> Area {
        let radius = (self.width / 10) as f32;
        let (x, y) = (finger.x * self.width as f32, finger.y * self.height as f32);
        let inside = |value: f32, end: usize| (value.max(0.0) as usize).min(end);
        let area = Area {
            left: inside(x - radius, self.width),
            top: inside(y - radius, self.height),
            right: inside(x + radius + 1.0, self.width),
            bottom: inside(y + radius + 1.0, self.height),
        };
        let color = DOTS[finger.slot % DOTS.len()];
        for row in area.top..area.bottom {
            let distance = row as f32 - y;
            let half = (radius * radius - distance * distance).max(0.0).sqrt();
            let (left, right) = (inside(x - half, self.width), inside(x + half, self.width));
            fill(frame, row, left, right, color);
        }
        area
    }
}

fn fill(frame: &mut Frame, y: usize, left: usize, right: usize, color: [u8; PIXEL]) {
    let row = y * frame.stride;
    let pixels = &mut frame.pixels[row + left * PIXEL..row + right * PIXEL];
    for pixel in pixels.chunks_exact_mut(PIXEL) {
        pixel.copy_from_slice(&color);
    }
}

/// From the top: red, green, blue, white, then a gradient. A white line, 4 pixels wide, runs along
/// all four edges: it shows whether the whole panel is used.
fn background(width: usize, height: usize) -> Vec<u8> {
    let stripes = [
        [0, 0, 0xff, 0],
        [0, 0xff, 0, 0],
        [0xff, 0, 0, 0],
        [0xff, 0xff, 0xff, 0],
    ];
    let stripe = height / 16;
    let mut pixels = Vec::with_capacity(width * height * PIXEL);
    for y in 0..height {
        let shade = (y * 255 / height) as u8;
        let color = match stripes.get(y / stripe.max(1)) {
            Some(color) => *color,
            None => [0x50 + shade / 4, 0x20 + shade / 3, 0x10, 0],
        };
        let edge = y < 4 || y + 4 >= height;
        for x in 0..width {
            let line = edge || x < 4 || x + 4 >= width;
            pixels.extend_from_slice(if line { &[0xff; PIXEL] } else { &color });
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Partial redraws must give the same picture as full ones, also at the edges.
    #[test]
    fn partial_and_full_agree() {
        let (width, height, stride) = (120, 264, 512);
        let (mut a, mut b) = (Picture::new(width, height), Picture::new(width, height));
        let mut buffers = vec![vec![0_u8; stride * height]; 6];
        for step in 0..40_usize {
            let at = step as f32 / 39.0;
            let fingers = [
                Finger {
                    slot: 0,
                    x: at,
                    y: 1.0 - at,
                },
                Finger {
                    slot: 7,
                    x: 1.0,
                    y: at,
                },
            ];
            let index = step % 3;
            for (picture, full, buffer) in [(&mut a, false, index), (&mut b, true, index + 3)] {
                let mut frame = Frame {
                    pixels: &mut buffers[buffer],
                    width,
                    height,
                    stride,
                    index,
                };
                picture.draw(&mut frame, step as f32 / 7.0, &fingers[..step % 3], full);
            }
            assert!(buffers[index] == buffers[index + 3], "step {step}");
        }
    }
}
