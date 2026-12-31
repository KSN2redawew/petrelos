// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
impl Vm {
    pub(super) fn geometry(&mut self, c: &str, n: &str, s: &str, args: &[i64]) -> Result<i64> {
        let id = get(args, 0)?;
        let arg = |i| get(args, i);
        match (c, n) {
            ("Landroid/graphics/Bitmap;", "createBitmap") if args.len() == 3 => {
                self.bitmap(id, arg(1)?, arg(2)?)
            }
            ("Landroid/graphics/BitmapFactory;", "decodeResource") => {
                let path = self.resource_text(arg(1)?)?;
                let v = self.alloc("Landroid/graphics/Bitmap;")?;
                self.image(v, &path)?;
                Ok(v)
            }
            ("Landroid/graphics/Bitmap;", "getWidth" | "getHeight") => {
                let pic = self.obj(id)?.picture.as_ref().ok_or("missing bitmap")?;
                Ok(if n == "getWidth" {
                    pic.width
                } else {
                    pic.height
                } as i64)
            }
            ("Landroid/graphics/Rect;" | "Landroid/graphics/RectF;", _) => {
                let int = c.ends_with("/Rect;");
                let key = |k: &str| format!("{c}.{k}:{}", if int { "I" } else { "F" });
                let coords = ["left", "top", "right", "bottom"];
                if n == "intersects" && args.len() == 2 {
                    for (left, right) in [("left", "right"), ("top", "bottom")] {
                        if float(self.field(id, &key(left))?)
                            >= float(self.field(arg(1)?, &key(right))?)
                            || float(self.field(arg(1)?, &key(left))?)
                                >= float(self.field(id, &key(right))?)
                        {
                            return Ok(0);
                        }
                    }
                    return Ok(1);
                }
                if n == "<init>" || n == "set" {
                    if args.len() == 1 && n == "<init>" {
                        return Ok(0);
                    }
                    for (i, k) in coords.iter().enumerate() {
                        self.set(
                            id,
                            &key(k),
                            if args.len() == 2 {
                                self.field(arg(1)?, &key(k))?
                            } else {
                                arg(i + 1)?
                            },
                        )?
                    }
                    return Ok(0);
                }
                let v = |k: &str| self.field(id, &key(k));
                let diff = |a: i64, b: i64| {
                    if int {
                        (a as i32).wrapping_sub(b as i32) as i64
                    } else {
                        bits(float(a) - float(b))
                    }
                };
                let real = |x: i64| if int { x as f64 } else { float(x) as f64 };
                match n {
                    "width" => Ok(diff(v("right")?, v("left")?)),
                    "height" => Ok(diff(v("bottom")?, v("top")?)),
                    "contains" if args.len() == 3 => {
                        let x = real(arg(1)?);
                        let y = real(arg(2)?);
                        Ok((x >= real(v("left")?)
                            && x < real(v("right")?)
                            && y >= real(v("top")?)
                            && y < real(v("bottom")?)) as i64)
                    }
                    _ => missing(c, n, s),
                }
            }
            ("Landroid/graphics/Path;", "<init>" | "reset" | "rewind") if args.len() == 1 => {
                self.edit(id)?.data.clear();
                Ok(0)
            }
            ("Landroid/graphics/Path;", "moveTo" | "lineTo" | "close") => {
                self.charge(48)?;
                let p = if n == "close" {
                    [2, 0, 0]
                } else {
                    [(n == "lineTo") as i64, arg(1)?, arg(2)?]
                };
                self.edit(id)?.data.extend(p);
                Ok(0)
            }
            (
                "Landroid/graphics/Matrix;",
                "<init>" | "reset" | "setScale" | "setTranslate" | "postTranslate" | "postScale",
            ) if args.len() == 1 || args.len() == 3 => {
                if !n.starts_with("post") {
                    self.set(id, "sx", bits(1.))?;
                    self.set(id, "sy", bits(1.))?;
                    self.set(id, "tx", 0)?;
                    self.set(id, "ty", 0)?
                }
                if args.len() == 3 {
                    for (i, scale, shift) in [(1, "sx", "tx"), (2, "sy", "ty")] {
                        let amount = float(arg(i)?);
                        let old = float(self.field(id, shift)?);
                        if n.ends_with("Scale") {
                            self.set(id, scale, bits(float(self.field(id, scale)?) * amount))?;
                            self.set(id, shift, bits(old * amount))?
                        } else {
                            self.set(id, shift, bits(old + amount))?
                        }
                    }
                }
                Ok(1)
            }
            ("Landroid/graphics/Matrix;", "mapPoints") if args.len() == 2 => {
                let v = arg(1)?;
                let len = self.obj(v)?.data.len();
                self.step(len)?;
                let sx = float(self.field(id, "sx")?);
                let sy = float(self.field(id, "sy")?);
                let tx = float(self.field(id, "tx")?);
                let ty = float(self.field(id, "ty")?);
                for p in self.edit(v)?.data.chunks_exact_mut(2) {
                    p[0] = bits(float(p[0]) * sx + tx);
                    p[1] = bits(float(p[1]) * sy + ty);
                }
                Ok(0)
            }
            _ => missing(c, n, s),
        }
    }
    pub(super) fn path(&mut self, id: i64, width: f32, color: u32) -> Result<()> {
        let n = self.obj(id)?.data.len();
        self.step(n)?;
        let o = self.ui.origin;
        let scale = self.ui.screen.density;
        let mut start = (o.x, o.y);
        let mut last = start;
        for i in (0..n).step_by(3) {
            let data = &self.obj(id)?.data;
            let action = get(data, i)?;
            let next = if action == 2 {
                start
            } else {
                (
                    o.x + float(get(data, i + 1)?) / scale,
                    o.y + float(get(data, i + 2)?) / scale,
                )
            };
            if action == 0 {
                start = next
            } else {
                self.draw(Draw::Line {
                    x: last.0,
                    y: last.1,
                    x2: next.0,
                    y2: next.1,
                    width,
                    color,
                })?
            }
            last = next;
        }
        Ok(())
    }
}
