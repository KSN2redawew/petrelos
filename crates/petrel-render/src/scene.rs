// SPDX-License-Identifier: GPL-3.0-or-later
//! What to draw. A frame is a list of items, rebuilt from the state of the interface each time.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use bytemuck::{Pod, Zeroable};

use crate::paper::Paper;

/// A colour that is not premultiplied: red, green, blue, opacity.
pub type Color = [f32; 4];

/// Reads `0xRRGGBB`.
pub const fn rgb(hex: u32, alpha: f32) -> Color {
    [
        ((hex >> 16) & 255) as f32 / 255.0,
        ((hex >> 8) & 255) as f32 / 255.0,
        (hex & 255) as f32 / 255.0,
        alpha,
    ]
}

pub fn mix(a: Color, b: Color, t: f32) -> Color {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }

    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    pub fn grow(&self, by: f32) -> Self {
        Self::new(
            self.x - by,
            self.y - by,
            self.w + by * 2.0,
            self.h + by * 2.0,
        )
    }

    /// The same shape at `scale` of its size, around a point.
    pub fn scaled(&self, scale: f32, (x, y): (f32, f32)) -> Self {
        Self::new(
            x + (self.x - x) * scale,
            y + (self.y - y) * scale,
            self.w * scale,
            self.h * scale,
        )
    }
}

/// The same layout as `Item` in item.glsl.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub(crate) struct Item {
    pub rect: [f32; 4],
    pub clip: [f32; 4],
    pub fill: Color,
    pub lit: Color,
    pub look: [f32; 4],
    pub more: [f32; 4],
}

pub(crate) const SHAPE: f32 = 0.0;
pub(crate) const GLYPH: f32 = 1.0;
pub(crate) const PICTURE: f32 = 2.0;
pub(crate) const FUSED: f32 = 3.0;
pub(crate) const SHADOW: f32 = 4.0;
pub(crate) const MEMBER: f32 = 5.0;
pub(crate) const LINE: f32 = 6.0;
/// The place of the mask, plus one, is added to the kind as a multiple of this.
pub(crate) const KINDS: f32 = 8.0;

/// Where the light on a shape is.
#[derive(Clone, Copy, Debug)]
pub enum Light {
    None,
    /// Lit within `reach` of a point.
    Around {
        x: f32,
        y: f32,
        reach: f32,
        color: Color,
    },
    /// Lit from the left edge up to `x`.
    UpTo {
        x: f32,
        color: Color,
    },
}

/// How a shape looks.
#[derive(Clone, Copy, Debug)]
pub struct Look {
    pub radius: f32,
    pub fill: Color,
    /// How far what is behind the shape is blurred. Each step doubles it. `None` for plain paint.
    pub glass: Option<f32>,
    pub light: Light,
}

impl Look {
    pub fn paint(fill: Color, radius: f32) -> Self {
        Self {
            radius,
            fill,
            glass: None,
            light: Light::None,
        }
    }

    pub fn glass(tint: Color, radius: f32, blur: f32) -> Self {
        Self {
            glass: Some(blur),
            ..Self::paint(tint, radius)
        }
    }

    pub fn lit(self, light: Light) -> Self {
        Self { light, ..self }
    }
}

/// A picture from a file.
#[derive(Debug)]
pub struct Photo {
    pub(crate) id: u64,
    pub(crate) size: (u32, u32),
    /// Red, green, blue and an unused byte for each pixel, row by row.
    pub(crate) pixels: Vec<u8>,
}

impl Photo {
    /// How wide and how tall one can be. There is room for one more pixel at the edges.
    pub const MOST: u32 = PLATE - 1;

    /// `None` if the pixels do not fit the size, or the size does not fit the renderer.
    pub fn new(size: (u32, u32), pixels: Vec<u8>) -> Option<Self> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let fits = (1..=Self::MOST).contains(&size.0) && (1..=Self::MOST).contains(&size.1);
        let whole = pixels.len() == size.0 as usize * size.1 as usize * 4;
        (fits && whole).then(|| Self {
            id: NEXT.fetch_add(1, Ordering::Relaxed),
            size,
            pixels,
        })
    }

    pub fn size(&self) -> (u32, u32) {
        self.size
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }
}

/// How wide and how tall the renderer's own copy of a photo is.
pub(crate) const PLATE: u32 = 2048;
/// In the last number of a picture's item: it shows the photo.
pub(crate) const OF_PHOTO: f32 = 2.0;

/// Two layers. When `over` has anything in it, `world` is drawn first and can be blurred behind it.
#[derive(Clone, Default)]
pub struct Scene {
    pub(crate) world: Vec<Item>,
    pub(crate) over: Vec<Item>,
    pub(crate) paper: Option<Paper>,
    pub(crate) photo: Option<Arc<Photo>>,
}

impl Scene {
    /// The wallpaper. It is painted again only when it changes.
    pub fn set_paper(&mut self, paper: Paper) {
        self.paper = Some(paper);
    }

    /// The photo that `Painter::photo` shows. A new one takes a few frames to arrive on the GPU, and is
    /// not drawn before.
    pub fn set_photo(&mut self, photo: Option<Arc<Photo>>) {
        self.photo = photo;
    }

    pub fn clear(&mut self) {
        self.world.clear();
        self.over.clear();
    }

    /// How many things there are to draw.
    pub fn len(&self) -> usize {
        self.world.len() + self.over.len()
    }

    pub fn is_empty(&self) -> bool {
        self.world.is_empty() && self.over.is_empty()
    }
}
