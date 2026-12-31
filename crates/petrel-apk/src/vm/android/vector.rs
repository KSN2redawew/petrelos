// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
type Point = (f32, f32);
struct Path<'a> {
    rest: &'a str,
    edges: Vec<(Point, Point)>,
}
impl Path<'_> {
    fn skip(&mut self) {
        self.rest = self.rest.trim_start_matches([' ', ',', '\n', '\t', '\r'])
    }
    fn number(&mut self) -> Result<f32> {
        self.skip();
        let mut dot = false;
        let mut n = 0;
        for c in self.rest.bytes() {
            match c {
                b'+' | b'-' if n == 0 => (),
                b'0'..=b'9' => (),
                b'.' if !dot => dot = true,
                _ => break,
            }
            n += 1
        }
        let x = self.rest[..n]
            .parse::<f32>()
            .map_err(|_| "invalid vector coordinate")?;
        if !x.is_finite() || x.abs() > 1e6 {
            return Err(BAD.into());
        }
        self.rest = &self.rest[n..];
        Ok(x)
    }
    fn point(&mut self, base: Point) -> Result<Point> {
        Ok((base.0 + self.number()?, base.1 + self.number()?))
    }
    fn line(&mut self, a: Point, b: Point) -> Result<()> {
        if self.edges.len() >= 8192 {
            return Err("vector edge limit".into());
        }
        if a.1 != b.1 {
            self.edges.push((a, b))
        }
        Ok(())
    }
    fn parse(&mut self) -> Result<()> {
        let mut op = ' ';
        let mut pos = (0., 0.);
        let mut start = pos;
        let mut control: Option<Point> = None;
        for _ in 0..8192 {
            self.skip();
            let Some(c) = self.rest.chars().next() else {
                return self.line(pos, start);
            };
            if c.is_ascii_alphabetic() {
                self.rest = &self.rest[1..];
                op = c
            }
            let base = if op.is_ascii_lowercase() {
                pos
            } else {
                (0., 0.)
            };
            let prev = control.take();
            let next = match op.to_ascii_uppercase() {
                'M' => {
                    self.line(pos, start)?;
                    start = self.point(base)?;
                    pos = start;
                    op = if op == 'm' { 'l' } else { 'L' };
                    continue;
                }
                'L' => self.point(base)?,
                'H' => (base.0 + self.number()?, pos.1),
                'V' => (pos.0, base.1 + self.number()?),
                'Z' => {
                    op = ' ';
                    start
                }
                'C' | 'S' | 'Q' => {
                    let a = pos;
                    let b = if op.eq_ignore_ascii_case(&'S') {
                        let prev = prev.unwrap_or(a);
                        (2. * a.0 - prev.0, 2. * a.1 - prev.1)
                    } else {
                        self.point(base)?
                    };
                    let cubic = !op.eq_ignore_ascii_case(&'Q');
                    let c = self.point(base)?;
                    let d = if cubic {
                        control = Some(c);
                        self.point(base)?
                    } else {
                        c
                    };
                    for k in 1..=12 {
                        let t = k as f32 / 12.;
                        let u = 1. - t;
                        let calc = |a: f32, b: f32, c: f32, d: f32| {
                            if cubic {
                                u * u * u * a
                                    + 3. * u * u * t * b
                                    + 3. * u * t * t * c
                                    + t * t * t * d
                            } else {
                                u * u * a + 2. * u * t * b + t * t * c
                            }
                        };
                        let p = (calc(a.0, b.0, c.0, d.0), calc(a.1, b.1, c.1, d.1));
                        self.line(pos, p)?;
                        pos = p;
                    }
                    continue;
                }
                _ => return Err(format!("vector path command {op:?} unsupported")),
            };
            self.line(pos, next)?;
            pos = next;
        }
        Err("vector command limit".into())
    }
}
impl Vm {
    pub(super) fn vector(&mut self, id: i64, tags: &[Tag]) -> Result<()> {
        let root = &tags.at(0)?.attrs;
        let size = |k: &str| -> Result<usize> {
            let n = views::dim(root.get(k).ok_or(BAD)?, self.ui.screen.density)?;
            if !(1..=1024).contains(&n) {
                return Err("vector size limit".into());
            }
            Ok(n as usize)
        };
        let w = size("width")?;
        let h = size("height")?;
        let viewport = |k: &str| -> Result<f32> {
            let v = root.get(k).ok_or(BAD)?;
            let f = if v.0 == 4 {
                float(v.1 as i64)
            } else {
                v.1 as f32
            };
            if !f.is_finite() || f <= 0. {
                return Err(BAD.into());
            }
            Ok(f)
        };
        let sx = w as f32 / viewport("viewportWidth")?;
        let sy = h as f32 / viewport("viewportHeight")?;
        self.charge(w * h * 4)?;
        let mut rgba = vec![0; w * h * 4];
        for tag in tags.iter().skip(1) {
            if tag.name != "path" || tag.attrs.contains_key("strokeColor") {
                return Err(format!("unsupported vector element {}", tag.name));
            }
            let fill = self
                .apk
                .res
                .resolve(tag.attrs.get("fillColor").ok_or("missing vector fill")?)?;
            if !(28..=31).contains(&fill.0) {
                return Err(format!("unsupported vector color type {}", fill.0));
            }
            let [a, r, g, b] = (fill.1 as u32).to_be_bytes();
            let mut path = Path {
                rest: &tag.attrs.get("pathData").ok_or("missing pathData")?.2,
                edges: vec![],
            };
            path.parse()?;
            self.step(1 + h * (path.edges.len() + w) / 16)?;
            let mut crossings = vec![];
            for y in 0..h {
                crossings.clear();
                let row = (y as f32 + 0.5) / sy;
                for &((x0, y0), (x1, y1)) in &path.edges {
                    if (y0 <= row) != (y1 <= row) {
                        crossings.push((
                            (x0 + (row - y0) / (y1 - y0) * (x1 - x0)) * sx,
                            if y1 > y0 { 1 } else { -1 },
                        ));
                    }
                }
                crossings.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                let mut winding = 0;
                let mut left = 0;
                for &(x, delta) in &crossings {
                    let right = ((x - 0.5).ceil() as usize).min(w);
                    if winding != 0 {
                        for x in left..right {
                            let i = (y * w + x) * 4;
                            rgba[i..i + 4].copy_from_slice(&[r, g, b, a]);
                        }
                    }
                    winding += delta;
                    left = right;
                }
            }
        }
        self.edit(id)?.picture = Some(Picture {
            identity: picture_id(),
            width: w as u32,
            height: h as u32,
            rgba: rgba.into(),
        });
        Ok(())
    }
}
