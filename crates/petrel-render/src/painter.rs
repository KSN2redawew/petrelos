// SPDX-License-Identifier: GPL-3.0-or-later
//! Adds things to a scene, in points. Everything can be moved, scaled and faded as a group.

use crate::scene::{
    Color, FUSED, GLYPH, Item, KINDS, LINE, Light, Look, MEMBER, OF_PHOTO, PICTURE, PLATE, Photo,
    Rect, SHADOW, SHAPE, Scene,
};
use crate::text::{Face, Icon, Slot, Text};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Where a group is drawn.
#[derive(Clone, Copy)]
pub struct Place {
    scale: f32,
    x: f32,
    y: f32,
    opacity: f32,
    clip: [f32; 4],
    /// The item with the round corners that everything is cut to, plus one. 0: none.
    mask: usize,
}

/// One of several shapes that flow together.
#[derive(Clone, Copy, Debug)]
pub struct Drop {
    pub rect: Rect,
    pub radius: f32,
}

pub struct Painter<'a> {
    text: &'a mut Text,
    items: &'a mut Vec<Item>,
    /// Pixels per point.
    density: f32,
    size: (f32, f32),
    place: Place,
}

impl<'a> Painter<'a> {
    /// Draws the lower layer.
    pub fn world(scene: &'a mut Scene, text: &'a mut Text, size: (u32, u32), density: f32) -> Self {
        Self::new(&mut scene.world, text, size, density)
    }

    /// Draws the layer above, which can blur the lower one.
    pub fn over(scene: &'a mut Scene, text: &'a mut Text, size: (u32, u32), density: f32) -> Self {
        Self::new(&mut scene.over, text, size, density)
    }

    fn new(items: &'a mut Vec<Item>, text: &'a mut Text, (w, h): (u32, u32), density: f32) -> Self {
        let size = (w as f32, h as f32);
        Self {
            text,
            items,
            density,
            size,
            place: Place {
                scale: density,
                x: 0.0,
                y: 0.0,
                opacity: 1.0,
                clip: [0.0, 0.0, size.0, size.1],
                mask: 0,
            },
        }
    }

    /// Draws a group moved by (`dx`, `dy`), scaled around a point, and faded.
    pub fn group(
        &mut self,
        (dx, dy): (f32, f32),
        scale: f32,
        (cx, cy): (f32, f32),
        opacity: f32,
        draw: impl FnOnce(&mut Self),
    ) {
        if opacity <= 0.002 {
            return;
        }
        let before = self.enter((dx, dy), scale, (cx, cy), opacity);
        draw(self);
        self.leave(before);
    }

    /// Begins a group. Everything until `leave` belongs to it.
    pub fn enter(
        &mut self,
        (dx, dy): (f32, f32),
        scale: f32,
        (cx, cy): (f32, f32),
        opacity: f32,
    ) -> Place {
        let before = self.place;
        self.place.x += (cx + dx - cx * scale) * before.scale;
        self.place.y += (cy + dy - cy * scale) * before.scale;
        self.place.scale *= scale;
        self.place.opacity *= opacity;
        before
    }

    /// Begins a group that is seen only within a rectangle.
    pub fn enter_clip(&mut self, rect: Rect) -> Place {
        let before = self.place;
        let r = self.pixels(rect);
        let c = before.clip;
        self.place.clip = [
            c[0].max(r[0]),
            c[1].max(r[1]),
            c[2].min(r[0] + r[2]),
            c[3].min(r[1] + r[3]),
        ];
        before
    }

    /// Begins a group that is seen only within a rectangle with round corners. A new one replaces the
    /// one around it, so an outer one only counts for its straight sides.
    pub fn enter_round(&mut self, rect: Rect, radius: f32) -> Place {
        let before = self.enter_clip(rect);
        if radius > 0.3 {
            let r = self.pixels(rect);
            let look = [radius * self.place.scale, MEMBER, -1.0];
            self.push(r, [0.0; 4], look, [0.0; 4]);
            self.place.mask = self.items.len();
        }
        before
    }

    /// Ends a group, with what its beginning returned.
    pub fn leave(&mut self, before: Place) {
        self.place = before;
    }

    pub fn opacity(&self) -> f32 {
        self.place.opacity
    }

    /// The part of a rectangle that can be seen, in points of the whole screen: left, top, right and
    /// bottom.
    pub fn seen(&self, rect: Rect) -> [f32; 4] {
        let (r, c, d) = (self.pixels(rect), self.place.clip, self.density);
        [
            r[0].max(c[0]) / d,
            r[1].max(c[1]) / d,
            (r[0] + r[2]).min(c[2]) / d,
            (r[1] + r[3]).min(c[3]) / d,
        ]
    }

    /// A place on the whole screen, as this group sees it.
    pub fn local(&self, (x, y): (f32, f32)) -> (f32, f32) {
        let p = &self.place;
        (
            (x * self.density - p.x) / p.scale,
            (y * self.density - p.y) / p.scale,
        )
    }

    /// Draws only within a rectangle.
    pub fn clipped(&mut self, rect: Rect, draw: impl FnOnce(&mut Self)) {
        let before = self.enter_clip(rect);
        draw(self);
        self.leave(before);
    }

    fn pixels(&self, r: Rect) -> [f32; 4] {
        let p = &self.place;
        [
            p.x + r.x * p.scale,
            p.y + r.y * p.scale,
            r.w * p.scale,
            r.h * p.scale,
        ]
    }

    /// Whether nothing of a shape would be seen.
    fn hidden(&self, r: [f32; 4], room: f32) -> bool {
        let c = self.place.clip;
        r[0] - room >= c[2]
            || r[1] - room >= c[3]
            || r[0] + r[2] + room <= c[0]
            || r[1] + r[3] + room <= c[1]
    }

    fn push(&mut self, rect: [f32; 4], fill: Color, look: [f32; 3], more: [f32; 4]) -> &mut Item {
        self.items.push(Item {
            rect,
            clip: self.place.clip,
            fill,
            lit: [0.0; 4],
            look: [
                look[0],
                look[1] + KINDS * self.place.mask as f32,
                look[2],
                self.place.opacity,
            ],
            more,
        });
        self.items.last_mut().expect("just added")
    }

    /// Fills the screen with what is behind this layer: the wallpaper, or the layer below.
    /// `aside` moves it sideways, in widths of the screen.
    pub fn behind(&mut self, zoom: f32, blur: f32, aside: f32, tint: Color) {
        let all = [0.0, 0.0, self.size.0, self.size.1];
        self.push(all, tint, [0.0, PICTURE, -1.0], [zoom, blur, aside, 0.0]);
    }

    /// Shows a part of what is behind this layer in a small frame, as if the screen had its size.
    pub fn picture(&mut self, rect: Rect, radius: f32, tint: Color) {
        let r = self.pixels(rect);
        let look = [radius * self.place.scale, PICTURE, -1.0];
        self.push(r, tint, look, [1.0, 0.0, 0.0, 1.0]);
    }

    /// Shows a photo in a rectangle. It is the one that `Scene::set_photo` gets for this frame.
    pub fn photo(&mut self, rect: Rect, photo: &Photo) {
        // The renderer's copy is larger than the photo. All of it is laid out, and cut to the photo.
        let whole = Rect::new(
            rect.x,
            rect.y,
            rect.w * PLATE as f32 / photo.size.0 as f32,
            rect.h * PLATE as f32 / photo.size.1 as f32,
        );
        let before = self.enter_clip(rect);
        let r = self.pixels(whole);
        self.push(r, [0.0; 4], [0.0, PICTURE, -1.0], [1.0, 0.0, 0.0, OF_PHOTO]);
        self.leave(before);
    }

    pub fn shape(&mut self, rect: Rect, look: Look) {
        let s = self.place.scale;
        let (x, y) = (self.place.x, self.place.y);
        let (more, lit) = match look.light {
            Light::None => ([0.0; 4], [0.0; 4]),
            Light::Around {
                x: cx,
                y: cy,
                reach,
                color,
            } => ([x + cx * s, y + cy * s, reach * s, 1.0], color),
            Light::UpTo { x: edge, color } => ([x + edge * s, 0.0, 0.0, 2.0], color),
        };
        let r = self.pixels(rect);
        if self.hidden(r, 2.0) {
            return;
        }
        let blur = look.glass.unwrap_or(-1.0);
        self.push(r, look.fill, [look.radius * s, SHAPE, blur], more)
            .lit = lit;
    }

    /// Draws a line with round ends.
    pub fn line(&mut self, from: (f32, f32), to: (f32, f32), width: f32, color: Color) {
        let p = self.place;
        let at = |(x, y): (f32, f32)| (p.x + x * p.scale, p.y + y * p.scale);
        let (a, b) = (at(from), at(to));
        let half = (width * p.scale / 2.0).max(0.4);
        let (left, top) = (a.0.min(b.0) - half, a.1.min(b.1) - half);
        let rect = [
            left,
            top,
            a.0.max(b.0) + half - left,
            a.1.max(b.1) + half - top,
        ];
        if self.hidden(rect, 1.0) {
            return;
        }
        self.push(rect, color, [half, LINE, -1.0], [a.0, a.1, b.0, b.1]);
    }

    pub fn shadow(&mut self, rect: Rect, radius: f32, soft: f32, color: Color) {
        let s = self.place.scale;
        let r = self.pixels(rect);
        if self.hidden(r, soft * s * 2.0) {
            return;
        }
        self.push(
            r,
            color,
            [radius * s, SHADOW, -1.0],
            [soft * s, 0.0, 0.0, 0.0],
        );
    }

    /// Draws shapes as one, flowing together where they are within about `reach` of each other.
    pub fn fused(&mut self, drops: &[Drop], reach: f32, tint: Color, glass: Option<f32>) {
        let s = self.place.scale;
        let first = self.items.len();
        let mut bounds = [f32::MAX, f32::MAX, f32::MIN, f32::MIN];
        for drop in drops {
            let r = self.pixels(drop.rect);
            if r[2] <= 1.0 || r[3] <= 1.0 {
                continue;
            }
            bounds = [
                bounds[0].min(r[0]),
                bounds[1].min(r[1]),
                bounds[2].max(r[0] + r[2]),
                bounds[3].max(r[1] + r[3]),
            ];
            self.push(r, [0.0; 4], [drop.radius * s, MEMBER, -1.0], [0.0; 4]);
        }
        let count = self.items.len() - first;
        if count == 0 {
            return;
        }
        let swell = reach * s / 6.0;
        let rect = [
            bounds[0] - swell,
            bounds[1] - swell,
            bounds[2] - bounds[0] + swell * 2.0,
            bounds[3] - bounds[1] + swell * 2.0,
        ];
        self.push(
            rect,
            tint,
            [0.0, FUSED, glass.unwrap_or(-1.0)],
            [first as f32, count as f32, reach * s, 0.0],
        );
    }

    pub fn width(&mut self, text: &str, size: f32, face: Face) -> f32 {
        self.text.width(face, size, text)
    }

    /// Draws a line with its baseline at `y`.
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &mut self,
        x: f32,
        y: f32,
        text: &str,
        size: f32,
        face: Face,
        color: Color,
        align: Align,
    ) {
        // Large text is set a little tighter, small text a little looser.
        let tracking = (0.004 - 0.00062 * (size - 14.0)).clamp(-0.04, 0.008);
        let run = self.text.run(face, text);
        let count = run.glyphs.len().saturating_sub(1) as f32;
        let width = (run.width + count * tracking) * size;
        let glyphs = run.glyphs.clone();
        let x = match align {
            Align::Left => x,
            Align::Center => x - width / 2.0,
            Align::Right => x - width,
        };
        let drawn = self.drawn_size(size);
        for (i, (id, offset)) in glyphs.into_iter().enumerate() {
            if let Some(slot) = self.text.glyph(face, id, drawn) {
                let x = x + (offset + i as f32 * tracking) * size;
                self.stamp(slot, x, y, size / drawn as f32, color);
            }
        }
    }

    /// Draws an icon centred on a point.
    pub fn icon(&mut self, x: f32, y: f32, icon: Icon, size: f32, color: Color) {
        let drawn = self.drawn_size(size);
        if let Some(slot) = self.text.icon(icon, drawn) {
            let half = size / 2.0;
            self.stamp(slot, x - half, y - half, size / drawn as f32, color);
        }
    }

    /// Glyphs are drawn at the size they have at rest. While something zooms, that size is used as
    /// long as it fits, and then others in steps of the square root of two. So a long zoom needs few
    /// more, and cards of open apps still look sharp.
    fn drawn_size(&self, size: f32) -> u32 {
        // Six percent larger than drawn is not seen, and springs go a little too far.
        const MORE: f32 = 0.17;
        let zoom = (self.place.scale / self.density).max(0.01);
        let steps = (zoom.log2() * 2.0 - MORE).ceil();
        let drawn = size * self.density * (steps / 2.0).exp2();
        (drawn.round() as u32).max(1)
    }

    fn stamp(&mut self, slot: Slot, x: f32, y: f32, scale: f32, color: Color) {
        let s = self.place.scale * scale;
        let rect = [
            self.place.x + x * self.place.scale + slot.left * s,
            self.place.y + y * self.place.scale + slot.top * s,
            slot.w * s,
            slot.h * s,
        ];
        if self.hidden(rect, 0.0) {
            return;
        }
        let place = [slot.x, slot.y, slot.x + slot.w, slot.y + slot.h];
        self.push(rect, color, [0.0, GLYPH, -1.0], place);
    }
}
