// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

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

    pub(super) fn raster(&mut self, id: i64, n: &str, args: &[i64]) -> Result<i64> {
        let paint = *args.last().ok_or(BAD)?;
        let arg = |i| get(args, i).map(float);
        let pic = self.obj(id)?.picture.as_ref().ok_or("missing bitmap")?;
        let (w, h) = (pic.width as usize, pic.height as usize);
        let (x, y, right, bottom, color) = match n {
            "drawColor" => (0., 0., w as f32, h as f32, get(args, 1)?),
            "drawRect" if args.len() == 6 => {
                (arg(1)?, arg(2)?, arg(3)?, arg(4)?, self.paint_color(paint)?)
            }
            "drawCircle" if args.len() == 5 => {
                let (x, y, r) = (arg(1)?, arg(2)?, arg(3)?);
                (x - r, y - r, x + r, y + r, self.paint_color(paint)?)
            }
            _ => return missing("android/graphics/Canvas", n, " on bitmap"),
        };
        let xs = (x.round() as usize).min(w)..(right.round() as usize).min(w);
        let ys = (y.round() as usize).min(h)..(bottom.round() as usize).min(h);
        if xs.is_empty() || ys.is_empty() {
            return Ok(0);
        }
        let shared = Arc::strong_count(&pic.rgba) > 1;
        if shared {
            self.charge(4 * w * h)?
        }
        self.step((xs.len() * ys.len()).div_ceil(16))?;
        let [a, r, g, b] = (color as u32).to_be_bytes();
        let circle = n == "drawCircle";
        let radius = (right - x) / 2.;
        let pic = self.edit(id)?.picture.as_mut().ok_or(BAD)?;
        let pixels = Arc::make_mut(&mut pic.rgba);
        let mut changed = false;
        for j in ys {
            for i in xs.clone() {
                let dx = i as f32 + 0.5 - x - radius;
                let dy = j as f32 + 0.5 - y - radius;
                if circle && dx * dx + dy * dy > radius * radius {
                    continue;
                }
                let pos = 4 * (j * w + i);
                let pixel = pixels.get_mut(pos..pos + 4).ok_or(BAD)?;
                if pixel != [r, g, b, a] {
                    changed = true;
                    pixel.copy_from_slice(&[r, g, b, a]);
                }
            }
        }
        if changed {
            pic.identity = picture_id()
        }
        Ok(0)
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
