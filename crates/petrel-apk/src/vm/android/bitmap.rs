// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

/// What is drawn on a bitmap. An outline has half of its width on each side of the edge.
enum Shape {
    Box([f32; 4], Option<f32>),
    Circle([f32; 2], f32, Option<f32>),
    Line([f32; 2], [f32; 2], f32),
}

impl Shape {
    /// Left, top, right and bottom.
    fn bounds(&self) -> [f32; 4] {
        match *self {
            Self::Box([left, top, right, bottom], half) => {
                let room = half.unwrap_or(0.);
                [left - room, top - room, right + room, bottom + room]
            }
            Self::Circle([x, y], radius, half) => {
                let reach = radius + half.unwrap_or(0.);
                [x - reach, y - reach, x + reach, y + reach]
            }
            Self::Line([x, y], [x2, y2], half) => [
                x.min(x2) - half,
                y.min(y2) - half,
                x.max(x2) + half,
                y.max(y2) + half,
            ],
        }
    }

    /// Whether the middle of a pixel is in it.
    fn has(&self, x: f32, y: f32) -> bool {
        match *self {
            Self::Box([left, top, right, bottom], half) => {
                let within = |room: f32| {
                    x >= left - room && x < right + room && y >= top - room && y < bottom + room
                };
                half.map_or_else(|| within(0.), |half| within(half) && !within(-half))
            }
            Self::Circle([cx, cy], radius, half) => {
                let away = (x - cx).hypot(y - cy);
                half.map_or(away <= radius, |half| (away - radius).abs() <= half)
            }
            Self::Line([x1, y1], [x2, y2], half) => {
                let (dx, dy) = (x2 - x1, y2 - y1);
                let along = ((x - x1) * dx + (y - y1) * dy) / (dx * dx + dy * dy).max(1e-6);
                let t = along.clamp(0., 1.);
                (x - x1 - dx * t).hypot(y - y1 - dy * t) <= half
            }
        }
    }
}

/// A colour in front of another one: red, green, blue and opacity, not premultiplied.
fn over(front: [u8; 4], back: [u8; 4]) -> [u8; 4] {
    let (a, b) = (u32::from(front[3]), u32::from(back[3]));
    if a == 255 || b == 0 {
        return front;
    }
    // In 255ths of 255ths.
    let rest = b * (255 - a);
    let whole = a * 255 + rest;
    let mut color = [0; 4];
    for (i, part) in color.iter_mut().take(3).enumerate() {
        let sum = u32::from(front[i]) * a * 255 + u32::from(back[i]) * rest;
        *part = ((sum + whole / 2) / whole) as u8;
    }
    color[3] = ((whole + 127) / 255) as u8;
    color
}

impl Vm {
    pub(super) fn bitmap(&mut self, width: i64, height: i64, config: i64) -> Result<i64> {
        let w = width as u32;
        let h = height as u32;
        let count = w as u64 * h as u64;
        if count == 0 || count > 4194304 {
            return Err("Bitmap.createBitmap size limit".into());
        }
        let len = count as usize * 4;
        self.charge(len)?;
        let mut pixels = vec![0; len];
        if self.text_of(config)? == "RGB_565" {
            for p in pixels.chunks_exact_mut(4) {
                p[3] = 255;
            }
        }
        let v = self.alloc("Landroid/graphics/Bitmap;")?;
        self.edit(v)?.picture = Some(Picture {
            identity: picture_id(),
            width: w,
            height: h,
            rgba: pixels.into(),
        });
        Ok(v)
    }

    /// Draws on a bitmap: whole rectangles and circles, their outlines, and lines.
    pub(super) fn raster(&mut self, id: i64, n: &str, args: &[i64]) -> Result<i64> {
        let paint = *args.last().ok_or(BAD)?;
        let arg = |i| get(args, i).map(float);
        let pic = self.obj(id)?.picture.as_ref().ok_or("missing bitmap")?;
        let (w, h) = (pic.width as usize, pic.height as usize);
        let all = n == "drawColor";
        let color = if all {
            get(args, 1)?
        } else {
            self.paint_color(paint)?
        };
        // Android draws lines without a width one pixel wide.
        let width = if all {
            0.
        } else {
            float(self.field(paint, "stroke")?).max(1.)
        };
        let half = width / 2.;
        let hollow = !all && self.is_outline(paint)?;
        let shape = match n {
            "drawColor" => Shape::Box([0., 0., w as f32, h as f32], None),
            "drawRect" if args.len() == 6 => {
                let edges = [arg(1)?, arg(2)?, arg(3)?, arg(4)?];
                Shape::Box(edges, hollow.then_some(half))
            }
            "drawCircle" if args.len() == 5 => {
                Shape::Circle([arg(1)?, arg(2)?], arg(3)?, hollow.then_some(half))
            }
            "drawLine" if args.len() == 6 => {
                Shape::Line([arg(1)?, arg(2)?], [arg(3)?, arg(4)?], half)
            }
            _ => return missing("android/graphics/Canvas", n, " on bitmap"),
        };
        let [left, top, right, bottom] = shape.bounds();
        let xs = (left.floor() as usize).min(w)..(right.ceil() as usize).min(w);
        let ys = (top.floor() as usize).min(h)..(bottom.ceil() as usize).min(h);
        if xs.is_empty() || ys.is_empty() {
            return Ok(0);
        }
        if Arc::strong_count(&pic.rgba) > 1 {
            self.charge(4 * w * h)?
        }
        self.step((xs.len() * ys.len()).div_ceil(16))?;
        let [a, r, g, b] = (color as u32).to_be_bytes();
        let pic = self.edit(id)?.picture.as_mut().ok_or(BAD)?;
        let pixels = Arc::make_mut(&mut pic.rgba);
        let mut changed = false;
        for j in ys {
            for i in xs.clone() {
                if !shape.has(i as f32 + 0.5, j as f32 + 0.5) {
                    continue;
                }
                let pos = 4 * (j * w + i);
                let pixel = pixels.get_mut(pos..pos + 4).ok_or(BAD)?;
                let new = over([r, g, b, a], [pixel[0], pixel[1], pixel[2], pixel[3]]);
                if pixel != new {
                    changed = true;
                    pixel.copy_from_slice(&new);
                }
            }
        }
        if changed {
            pic.identity = picture_id()
        }
        Ok(0)
    }

    /// Whether a paint draws only the outline of a shape.
    pub(super) fn is_outline(&self, paint: i64) -> Result<bool> {
        let style = self.field(paint, "setStyle")?;
        Ok(style != 0 && self.text_of(style)? == "STROKE")
    }

    fn paint_color(&self, id: i64) -> Result<i64> {
        Ok(self
            .obj(id)?
            .fields
            .get("color")
            .copied()
            .unwrap_or(0xff000000))
    }

    pub(super) fn hsv(&self, id: i64) -> Result<i64> {
        let data = &self.obj(id)?.data;
        let h = float(get(data, 0)?).rem_euclid(360.) / 60.;
        let s = float(get(data, 1)?).clamp(0., 1.);
        let v = float(get(data, 2)?).clamp(0., 1.);
        let channel = |n: f32| {
            let k = (n + h) % 6.;
            (255. * v * (1. - s * k.min(4. - k).clamp(0., 1.))).round() as u32
        };
        Ok((0xff000000 | channel(5.) << 16 | channel(3.) << 8 | channel(1.)) as i32 as i64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlines_leave_the_inside_free() {
        let hollow = Shape::Box([2., 2., 10., 10.], Some(0.5));
        assert!(hollow.has(2.4, 5.) && hollow.has(5., 9.9) && !hollow.has(5., 5.));
        assert!(Shape::Box([2., 2., 10., 10.], None).has(5., 5.));
        let ring = Shape::Circle([10., 10.], 5., Some(1.));
        assert!(ring.has(15., 10.) && !ring.has(10., 10.) && !ring.has(17., 10.));
        let line = Shape::Line([0., 0.], [10., 10.], 0.8);
        assert!(line.has(5., 5.) && !line.has(5., 8.) && !line.has(12., 12.));
    }

    #[test]
    fn colours_mix() {
        assert_eq!(over([9, 8, 7, 255], [1, 1, 1, 255]), [9, 8, 7, 255]);
        assert_eq!(over([9, 8, 7, 5], [0, 0, 0, 0]), [9, 8, 7, 5]);
        assert_eq!(over([255, 0, 0, 0], [1, 2, 3, 255]), [1, 2, 3, 255]);
        let half = over([255, 0, 0, 128], [0, 0, 255, 255]);
        assert_eq!(half, [128, 0, 127, 255]);
    }
}
