// SPDX-License-Identifier: GPL-3.0-or-later
//! What is drawn, and the same picture computed by the CPU to compare with.
//!
//! The scene is many round shapes, shrunk to a quarter, blurred, and shown through a large pane of
//! frosted glass. `reference` follows the shaders step by step, rounding where the GPU stores.

use std::f32::consts::TAU;

/// The background, behind all shapes.
pub const BACKGROUND: [f32; 3] = [0.06, 0.07, 0.12];

/// A rectangle with round corners, laid out as the vertex shader reads it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Shape {
    pub centre: [f32; 2],
    pub half: [f32; 2],
    pub colour: [f32; 4],
    pub radius: f32,
}

pub struct Scene {
    size: (u32, u32),
    /// Pixels to each side that the blur takes in, in the small picture.
    pub blur: i32,
    pub shapes: Vec<Shape>,
    pub pane: Shape,
}

impl Scene {
    pub fn new(size: (u32, u32), shapes: usize, blur: u32) -> Self {
        let mut scene = Self {
            size,
            blur: i32::try_from(blur).unwrap_or(i32::MAX),
            shapes: vec![Shape::default(); shapes],
            pane: Shape::default(),
        };
        scene.set_time(0.0);
        scene
    }

    /// Moves everything to where it is after so many seconds.
    pub fn set_time(&mut self, time: f32) {
        let (width, height) = (self.size.0 as f32, self.size.1 as f32);
        for (index, shape) in (0_u32..).zip(&mut self.shapes) {
            let random = |salt| random(index, salt);
            let turn = |salt| (random(salt) + time * (0.05 + 0.15 * random(salt + 1))) * TAU;
            let half = [
                width * (0.02 + 0.08 * random(0)),
                width * (0.02 + 0.08 * random(1)),
            ];
            *shape = Shape {
                centre: [
                    width * (0.5 + 0.55 * turn(2).sin()),
                    height * (0.5 + 0.52 * turn(4).sin()),
                ],
                half,
                colour: [
                    0.2 + 0.8 * random(6),
                    0.2 + 0.8 * random(7),
                    0.2 + 0.8 * random(8),
                    0.5 + 0.5 * random(9),
                ],
                radius: half[0].min(half[1]) * random(10),
            };
        }
        self.pane = Shape {
            centre: [width * 0.5, height * (0.5 + 0.1 * (time * 1.5).sin())],
            half: [width * 0.44, height * 0.36],
            radius: width * 0.08,
            ..Shape::default()
        };
    }

    pub fn falloff(&self) -> f32 {
        // The blur reaches three standard deviations.
        let sigma = (self.blur as f32 / 3.0).max(0.1);
        0.5 / (sigma * sigma)
    }

    /// The finished picture, computed by the CPU: red, green and blue for each pixel.
    pub fn reference(&self) -> Vec<[u8; 3]> {
        let (width, height) = (self.size.0 as usize, self.size.1 as usize);
        let mut scene = Picture::new(width, height, BACKGROUND);
        for shape in &self.shapes {
            let [x, y] = [0, 1].map(|axis| {
                let limit = [width, height][axis] as f32;
                let edge = |offset: f32| (shape.centre[axis] + offset).clamp(0.0, limit);
                let reach = shape.half[axis] + 1.0;
                edge(-reach).floor() as usize..edge(reach).ceil() as usize
            });
            for y in y {
                for x in x.clone() {
                    let alpha = shape.colour[3] * shape.covers(x, y);
                    let below = scene.get(x as i32, y as i32);
                    let blend = |c: usize| shape.colour[c] * alpha + below[c] * (1.0 - alpha);
                    scene.set(x, y, [blend(0), blend(1), blend(2)]);
                }
            }
        }

        let small = scene.shrink();
        let falloff = self.falloff();
        let small = small.blur((1, 0), self.blur, falloff);
        let small = small.blur((0, 1), self.blur, falloff);

        let mut result = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let behind = scene.get(x as i32, y as i32);
                let cover = self.pane.covers(x, y);
                let colour = if cover == 0.0 {
                    behind
                } else {
                    let glass = small.between(x, y).map(|c| c * 0.8 + 0.1);
                    mix(behind, glass, cover)
                };
                result.push(colour.map(store));
            }
        }
        result
    }
}

/// The same number from 0 to 1 for the same arguments, everywhere.
fn random(index: u32, salt: u32) -> f32 {
    let mut x = index.wrapping_mul(0x9e37_79b9) ^ salt.wrapping_mul(0x85eb_ca6b) ^ 0x5bd1_e995;
    for _ in 0..2 {
        x = (x ^ (x >> 15)).wrapping_mul(0x2c1b_3c6d);
        x ^= x >> 12;
    }
    (x >> 8) as f32 / (1 << 24) as f32
}

impl Shape {
    /// How much of the pixel is inside, as in shape.frag and glass.frag.
    fn covers(&self, x: usize, y: usize) -> f32 {
        let at = [x as f32 + 0.5, y as f32 + 0.5];
        let outside = [0, 1].map(|i| (at[i] - self.centre[i]).abs() - self.half[i] + self.radius);
        let corner = outside[0].max(0.0).hypot(outside[1].max(0.0));
        let edge = outside[0].max(outside[1]).min(0.0) + corner - self.radius;
        (0.5 - edge).clamp(0.0, 1.0)
    }
}

fn store(channel: f32) -> u8 {
    (channel.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn mix(a: [f32; 3], b: [f32; 3], part: f32) -> [f32; 3] {
    [0, 1, 2].map(|c| a[c] * (1.0 - part) + b[c] * part)
}

/// A picture as the GPU keeps it: 8 bits per channel.
struct Picture {
    width: usize,
    height: usize,
    pixels: Vec<[u8; 3]>,
}

impl Picture {
    fn new(width: usize, height: usize, colour: [f32; 3]) -> Self {
        Self {
            width,
            height,
            pixels: vec![colour.map(store); width * height],
        }
    }

    /// Outside of the picture, the pixel at the edge.
    fn get(&self, x: i32, y: i32) -> [f32; 3] {
        let x = x.clamp(0, self.width as i32 - 1) as usize;
        let y = y.clamp(0, self.height as i32 - 1) as usize;
        self.pixels[y * self.width + x].map(|c| f32::from(c) / 255.0)
    }

    fn set(&mut self, x: usize, y: usize, colour: [f32; 3]) {
        self.pixels[y * self.width + x] = colour.map(store);
    }

    fn make(width: usize, height: usize, pixel: impl Fn(i32, i32) -> [f32; 3]) -> Self {
        let mut picture = Self::new(width, height, [0.0; 3]);
        for y in 0..height {
            for x in 0..width {
                picture.set(x, y, pixel(x as i32, y as i32));
            }
        }
        picture
    }

    fn shrink(&self) -> Self {
        let (width, height) = (self.width.div_ceil(4), self.height.div_ceil(4));
        Self::make(width, height, |x, y| {
            let mut sum = [0.0; 3];
            for i in 0..16 {
                let pixel = self.get(x * 4 + i % 4, y * 4 + i / 4);
                sum = [0, 1, 2].map(|c| sum[c] + pixel[c]);
            }
            sum.map(|c| c / 16.0)
        })
    }

    fn blur(&self, (dx, dy): (i32, i32), radius: i32, falloff: f32) -> Self {
        Self::make(self.width, self.height, |x, y| {
            let (mut sum, mut weights) = ([0.0; 3], 0.0);
            for i in -radius..=radius {
                let weight = (-((i * i) as f32) * falloff).exp();
                let pixel = self.get(x + i * dx, y + i * dy);
                sum = [0, 1, 2].map(|c| sum[c] + weight * pixel[c]);
                weights += weight;
            }
            sum.map(|c| c / weights)
        })
    }

    /// The colour of this small picture at a pixel of the large one.
    fn between(&self, x: usize, y: usize) -> [f32; 3] {
        let (x, y) = ((x as f32 + 0.5) / 4.0 - 0.5, (y as f32 + 0.5) / 4.0 - 0.5);
        let (left, top) = (x.floor(), y.floor());
        let get = |right, down| self.get(left as i32 + right, top as i32 + down);
        let upper = mix(get(0, 0), get(1, 0), x - left);
        let lower = mix(get(0, 1), get(1, 1), x - left);
        mix(upper, lower, y - top)
    }
}

/// How a picture from the GPU differs from the one it should be.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Difference {
    /// The largest, in any channel, out of 255.
    pub largest: u8,
    /// Pixels that are off by more than `ALLOWED`.
    pub wrong: usize,
    /// The first and last column and row with such a pixel. Errors of tiled rendering show here.
    pub area: Option<[usize; 4]>,
}

/// GPUs may round while they blend, and each of several layers adds to it.
pub const ALLOWED: u8 = 4;

/// `pixels` has 4 bytes for each; `red_first` tells whether red or blue is the first of them.
pub fn compare(pixels: &[u8], red_first: bool, expected: &[[u8; 3]], width: usize) -> Difference {
    let mut found = Difference::default();
    let (pixels, _) = pixels.as_chunks::<4>();
    for (index, (&[a, b, c, _], expected)) in pixels.iter().zip(expected).enumerate() {
        let pixel = if red_first { [a, b, c] } else { [c, b, a] };
        let off = (0..3).map(|c| pixel[c].abs_diff(expected[c])).max();
        let off = off.unwrap_or(0);
        found.largest = found.largest.max(off);
        if off > ALLOWED {
            let (x, y) = (index % width, index / width);
            let [left, top, right, bottom] = found.area.unwrap_or([x, y, x, y]);
            found.area = Some([left.min(x), top.min(y), right.max(x), bottom.max(y)]);
            found.wrong += 1;
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reference_has_shapes_glass_and_background() {
        let mut scene = Scene::new((40, 80), 1, 3);
        scene.shapes[0] = Shape {
            centre: [20.0, 4.0],
            half: [6.0, 3.0],
            colour: [1.0, 0.0, 0.0, 1.0],
            radius: 1.0,
        };
        let picture = scene.reference();
        assert_eq!(picture.len(), 40 * 80);
        assert_eq!(picture[0], BACKGROUND.map(store));
        assert_eq!(picture[4 * 40 + 20], [255, 0, 0]);
        // The middle is glass, with nothing but background behind it.
        let glass = BACKGROUND.map(|c| store(f32::from(store(c)) / 255.0 * 0.8 + 0.1));
        assert_eq!(picture[40 * 40 + 20], glass);
    }

    #[test]
    fn time_moves_the_scene_the_same_way_every_time() {
        let mut one = Scene::new((100, 100), 20, 4);
        let two = Scene::new((100, 100), 20, 4);
        assert_eq!(one.shapes, two.shapes);
        one.set_time(1.0);
        assert_ne!(one.shapes, two.shapes);
    }

    #[test]
    fn differences_are_counted_and_located() {
        let expected = vec![[10, 20, 30]; 6];
        let mut pixels = [30, 20, 10, 0].repeat(6);
        assert_eq!(compare(&pixels, false, &expected, 3), Difference::default());
        pixels[4 * 4] += ALLOWED;
        let found = compare(&pixels, false, &expected, 3);
        assert_eq!((found.largest, found.wrong), (ALLOWED, 0));
        pixels[4 * 5 + 1] = 200;
        let found = compare(&pixels, false, &expected, 3);
        assert_eq!((found.largest, found.wrong), (180, 1));
        assert_eq!(found.area, Some([2, 1, 2, 1]));
        assert!(compare(&pixels, true, &expected, 3).wrong > 0);
    }
}
