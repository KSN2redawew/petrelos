// SPDX-License-Identifier: GPL-3.0-or-later
//! Turns the views of an app into a list of things to draw, and remembers where each one is.
use super::layout::{Kind, Room};
use super::*;

const BAR: f32 = 48.;

impl Area {
    fn cut(self, by: Self) -> Self {
        let x = self.x.max(by.x);
        let y = self.y.max(by.y);
        Self {
            x,
            y,
            w: ((self.x + self.w).min(by.x + by.w) - x).max(0.),
            h: ((self.y + self.h).min(by.y + by.h) - y).max(0.),
        }
    }
}

/// How bright a colour is, from 0 to 2550.
fn light(c: u32) -> u32 {
    (c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255)
}

/// A colour with a part of its opacity.
fn faint(c: u32, part: f32) -> u32 {
    let a = (c >> 24) as f32 * part;
    (a as u32) << 24 | c & 0xffffff
}

/// Mixes `part` of one colour into another, which keeps its opacity.
fn mix(a: u32, b: u32, part: f32) -> u32 {
    let one = |shift: u32| {
        let (a, b) = ((a >> shift & 255) as f32, (b >> shift & 255) as f32);
        ((a + (b - a) * part) as u32) << shift
    };
    a & 0xff00_0000 | one(16) | one(8) | one(0)
}

impl Vm {
    pub(super) fn render(&mut self) -> Result<()> {
        self.ui.dirty = false;
        let frame = std::mem::take(&mut self.ui.frame);
        let hits = std::mem::take(&mut self.ui.hits);
        self.ui.sizes.clear();
        if let Err(e) = self.build_frame() {
            self.ui.frame = frame;
            self.ui.hits = hits;
            return Err(e);
        }
        Ok(())
    }

    /// Whether the app's theme is a dark one. Themes that say nothing follow the system.
    fn is_dark(&self) -> Result<bool> {
        let mut theme = self.field(self.ui.activity, "theme")? as usize;
        for _ in 0..16 {
            match theme {
                // Material Light, and the same with a dark bar.
                0x0103_0237 | 0x0103_0238 => return Ok(false),
                0x0103_0224 => return Ok(true),
                _ => (),
            }
            let Some((_, parent, _)) = self.apk.res.bags.get(&theme) else {
                break;
            };
            theme = *parent;
        }
        Ok(self.ui.screen.dark)
    }

    /// A colour of the app's theme, by the number of its attribute.
    fn theme_color(&self, key: usize) -> Option<u32> {
        let name = Value(2, key, String::new());
        let v = self.themed(&name).ok()?;
        (28..=31).contains(&v.0).then_some(v.1 as u32)
    }

    /// The colour of whatever is switched on.
    fn accent(&self, dark: bool) -> u32 {
        self.theme_color(0x0101_0435)
            .unwrap_or(if dark { 0xff6c_c3c4 } else { 0xff2f_7f86 })
    }

    fn bar_color(&self, dark: bool) -> Result<u32> {
        // The style of the bar, and its background.
        if let Some((_, _, bag)) = self
            .theme_bag(0x0101_02ce)
            .and_then(|style| self.apk.res.bags.get(&style))
            && let Some(v) = bag.get(&0x0101_00d4)
            && let Ok(v) = self.themed(v)
            && (28..=31).contains(&v.0)
        {
            return Ok(v.1 as u32);
        }
        Ok(self
            .theme_color(0x0101_0433)
            .unwrap_or(if dark { 0xff21_2427 } else { 0xff37_474f }))
    }

    /// A style that the app's theme names.
    fn theme_bag(&self, key: usize) -> Option<usize> {
        let mut theme = self.field(self.ui.activity, "theme").ok()? as usize;
        for _ in 0..16 {
            let (_, parent, bag) = self.apk.res.bags.get(&theme)?;
            if let Some(v) = bag.get(&key) {
                return (v.0 == 1).then_some(v.1);
            }
            theme = *parent;
        }
        None
    }

    fn build_frame(&mut self) -> Result<()> {
        self.ui.frame_bytes = 0;
        let s = self.ui.screen;
        let dark = self.is_dark()?;
        let area = Area {
            x: 0.,
            y: 0.,
            w: s.width,
            h: s.height,
        };
        let back = self
            .obj(self.ui.activity)?
            .fields
            .get("background")
            .copied()
            .map_or(if dark { 0xff151618 } else { 0xfffafafa }, |x| x as u32);
        self.fill(area, 0., back)?;
        if self.ui.root != 0 {
            let activity = self.ui.activity;
            let bar = self.field(activity, "toolbar")?;
            let custom = self.field(activity, "barCustom")?;
            let mut content = area;
            if bar != 0 || custom != 0 {
                let color = self.bar_color(dark)?;
                let place = Area { h: BAR, ..area };
                self.fill(place, 0., color)?;
                let mut left = 0.;
                for id in [bar, custom] {
                    if id == 0 {
                        continue;
                    }
                    // What stands on it takes its colour from it.
                    if !self.has(id, "background")? {
                        self.set(id, "background", color as i32 as i64)?;
                    }
                    let icon = id == bar && self.obj(bar)?.class.ends_with("Toolbar;");
                    let place = Area {
                        x: left,
                        w: if icon { BAR } else { (area.w - left).max(0.) },
                        ..place
                    };
                    self.lay(id, place, area, 0)?;
                    if icon {
                        left = BAR;
                    }
                }
                content.y += BAR;
                content.h = (content.h - BAR).max(0.);
            }
            let item = self.field(activity, "searchItem")?;
            if item != 0 {
                let view = self.field(item, "actionView")?;
                self.lay(view, Area { h: BAR, ..content }, area, 0)?;
                content.y += BAR;
                content.h = (content.h - BAR).max(0.);
            }
            self.lay(self.ui.root, content, area, 0)?;
        }
        let menu = self.field(self.ui.activity, "menuButton")?;
        if menu != 0 {
            let (w, h) = self.measure(menu, Room::Most(s.width), Room::Any, 0)?;
            let place = Area {
                x: s.width - w - 4.,
                y: s.height - h - 4.,
                w,
                h,
            };
            self.lay(menu, place, area, 0)?;
        }
        if self.ui.popup != 0 {
            self.ui.hits.clear();
            self.fill(area, 0., 0x8000_0000)?;
            let w = (s.width - 48.).clamp(0., 340.);
            let room = Room::Most((s.height - 64.).max(0.));
            let h = self.measure(self.ui.popup, Room::Exactly(w), room, 0)?.1;
            let card = Area {
                x: (s.width - w) / 2.,
                y: (s.height - h) / 2.,
                w,
                h,
            };
            let color: u32 = if dark { 0xff24272b } else { 0xffffffff };
            self.set(self.ui.popup, "background", color as i32 as i64)?;
            self.set(self.ui.popup, "corner", (20. * s.density) as i64)?;
            self.lay(self.ui.popup, card, area, 0)?;
        }
        Ok(())
    }

    fn fill(&mut self, a: Area, radius: f32, color: u32) -> Result<()> {
        if color >> 24 == 0 || a.w <= 0. || a.h <= 0. {
            return Ok(());
        }
        self.draw(Draw::Rect {
            x: a.x,
            y: a.y,
            w: a.w,
            h: a.h,
            radius: radius.min(a.w / 2.).min(a.h / 2.),
            color,
        })
    }

    /// Draws a view and everything in it. `seen` is the part of the screen that is left for it.
    fn lay(&mut self, id: i64, area: Area, seen: Area, depth: usize) -> Result<()> {
        self.step(4)?;
        if depth > 48 || self.ui.hits.len() >= 8192 {
            return Err("view limit".into());
        }
        if self.field(id, "view")? == 0 {
            return Err("invalid view tree".into());
        }
        if self.field(id, "visibility")? != 0 {
            return Ok(());
        }
        let Area { w, h, .. } = area;
        let scale = self.ui.screen.density;
        let size = ((w * scale).round() as i64, (h * scale).round() as i64);
        let old = (self.field(id, "width")?, self.field(id, "height")?);
        self.set(id, "width", size.0)?;
        self.set(id, "height", size.1)?;
        if self.field(id, "custom")? != 0 && old != size {
            let class = &self.obj(id)?.class;
            if self
                .resolve_method(class, "onSizeChanged", "(IIII)V", true)
                .is_some()
            {
                let args = [size.0, size.1, old.0, old.1];
                self.callback(id, "onSizeChanged", "(IIII)V", &args)?;
            }
        }
        let visible = area.cut(seen);
        // Without a size there is still something to press: some apps draw over their edge.
        self.ui.hits.push((id, area, visible));
        self.paint_view(id, area)?;
        self.surface(id, area)?;
        let placed = self.arrange(id, Room::Exactly(w), Room::Exactly(h), depth)?;
        if placed.children.is_empty() {
            return Ok(());
        }
        let class = self.obj(id)?.class.as_str();
        let drawer = class == surface::DRAWER;
        let scrolls = class.ends_with("ScrollView;") || class == "Landroid/widget/ListView;";
        let sideways = class.ends_with("HorizontalScrollView;");
        let mut scroll = 0.;
        if scrolls {
            self.set(id, "extent", bits(placed.over))?;
            scroll = float(self.field(id, "scroll")?).clamp(0., placed.over);
            self.set(id, "scroll", bits(scroll))?;
            self.draw(Draw::Clip {
                x: area.x,
                y: area.y,
                w,
                h,
            })?;
        }
        for (i, (child, mut a)) in placed.children.into_iter().enumerate() {
            a.x += area.x;
            a.y += area.y;
            if sideways {
                a.x -= scroll;
            } else {
                a.y -= scroll;
            }
            if scrolls {
                let part = a.cut(visible);
                if part.w <= 0. || part.h <= 0. {
                    // Not in sight. A list may have a thousand of them.
                    continue;
                }
            }
            if drawer && i > 0 {
                self.fill(area, 0., 0x8000_0000)?;
            }
            let seen = if scrolls { visible } else { seen };
            self.lay(child, a, seen, depth + 1)?;
        }
        if scrolls {
            self.draw(Draw::Pop)?;
        }
        Ok(())
    }

    /// Whether a view stands on something dark.
    fn on_dark(&self, id: i64) -> Result<bool> {
        let mut ancestor = id;
        for _ in 0..48 {
            if ancestor == 0 {
                break;
            }
            if let Some(&v) = self.obj(ancestor)?.fields.get("background")
                && v as u32 >> 24 > 127
            {
                return Ok(light(v as u32) < 1280);
            }
            ancestor = self.field(ancestor, "parent")?;
        }
        let activity = self.obj(self.ui.activity)?.fields.get("background");
        Ok(match activity {
            Some(&v) => light(v as u32) < 1280,
            None => self.is_dark()?,
        })
    }

    fn paint_view(&mut self, id: i64, area: Area) -> Result<()> {
        let kind = self.kind(id)?;
        let dark = self.on_dark(id)?;
        let bg = self.obj(id)?.fields.get("background").copied();
        let behind = self.field(id, "backgroundPicture")?;
        let corner = self.field(id, "corner")? as f32 / self.ui.screen.density;
        let pressed = self.ui.pressed.is_some_and(|p| p.0 == id);
        let ink: u32 = if dark { 0xffff_ffff } else { 0xff00_0000 };
        let held = |color: u32| {
            if pressed {
                mix(color, ink, 0.14)
            } else {
                color
            }
        };
        if behind != 0 {
            if let Some(picture) = self.obj(behind)?.picture.clone() {
                self.draw(Draw::Picture {
                    x: area.x,
                    y: area.y,
                    w: area.w,
                    h: area.h,
                    picture,
                })?;
            }
        } else if let Some(color) = bg {
            self.fill(area, corner, held(color as u32))?;
        } else if matches!(kind, Kind::Button | Kind::Edit) {
            let own = Area {
                x: area.x + 3.,
                y: area.y + 3.,
                w: area.w - 6.,
                h: area.h - 6.,
            };
            self.fill(own, 8., held(if dark { 0xff343842 } else { 0xffe1e7f0 }))?;
        } else if pressed && matches!(kind, Kind::Row | Kind::Choice) {
            self.fill(area, 0., faint(ink, 0.1))?;
        }
        if kind == Kind::Edit && self.ui.focus == id {
            let color = self.accent(dark);
            self.draw(Draw::Outline {
                x: area.x + 3.,
                y: area.y + 3.,
                w: (area.w - 6.).max(0.),
                h: (area.h - 6.).max(0.),
                radius: 8.,
                width: 1.5,
                color,
            })?;
        }
        match kind {
            Kind::Progress => self.paint_progress(id, area, dark)?,
            Kind::Toggle => self.paint_toggle(id, area, dark)?,
            Kind::Choice => {
                let x = area.x + area.w - 16.;
                let y = area.y + area.h / 2. - 2.;
                for (from, to) in [(-4., 0.), (0., 4.)] {
                    let high = |x: f32| y + if x == 0. { 4. } else { 0. };
                    self.draw(Draw::Line {
                        x: x + from,
                        y: high(from),
                        x2: x + to,
                        y2: high(to),
                        width: 1.75,
                        color: faint(ink, 0.7),
                    })?;
                }
            }
            _ => (),
        }
        self.paint_picture(id, area)?;
        self.paint_text(id, area, dark)?;
        if self.field(id, "custom")? != 0 {
            self.ui.clips = 0;
            self.ui.origin = area;
            let Area { x, y, w, h } = area;
            self.draw(Draw::Clip { x, y, w, h })?;
            self.callback(
                id,
                "onDraw",
                "(Landroid/graphics/Canvas;)V",
                &[self.ui.canvas],
            )?;
            for _ in 0..=self.ui.clips {
                self.draw(Draw::Pop)?;
            }
        }
        Ok(())
    }

    fn paint_progress(&mut self, id: i64, area: Area, dark: bool) -> Result<()> {
        let max = self.field(id, "max")?.max(1) as f32;
        let ratio = (self.field(id, "progress")? as f32 / max).clamp(0., 1.);
        let seek = self.obj(id)?.class.ends_with("SeekBar;");
        let ends = if seek { SEEK } else { 0. };
        let accent = self.accent(dark);
        let track = Area {
            x: area.x + ends,
            y: area.y + area.h / 2. - 2.,
            w: (area.w - 2. * ends).max(0.),
            h: 4.,
        };
        self.fill(track, 2., if dark { 0x40ffffff } else { 0x30000000 })?;
        let done = Area {
            w: track.w * ratio,
            ..track
        };
        self.fill(done, 2., accent)?;
        if seek {
            self.draw(Draw::Circle {
                x: track.x + track.w * ratio,
                y: area.y + area.h / 2.,
                radius: 8.,
                color: accent,
            })?;
        }
        Ok(())
    }

    fn paint_toggle(&mut self, id: i64, area: Area, dark: bool) -> Result<()> {
        let on = self.field(id, "checked")? != 0;
        let accent = self.accent(dark);
        let quiet = if dark { 0xffb0b6bc } else { 0xff5c646b };
        let middle = area.y + area.h / 2.;
        let class = self.obj(id)?.class.clone();
        if class.ends_with("Switch;") {
            let track = Area {
                x: area.x + area.w - 48.,
                y: middle - 13.,
                w: 44.,
                h: 26.,
            };
            self.fill(track, 13., if on { accent } else { faint(quiet, 0.45) })?;
            return self.draw(Draw::Circle {
                x: track.x + if on { 31. } else { 13. },
                y: middle,
                radius: 10.,
                color: 0xffffffff,
            });
        }
        let round = class.ends_with("RadioButton;");
        let (x, y) = (area.x + 5., middle - 10.);
        let color = if on { accent } else { quiet };
        if on && !round {
            let all = Area {
                x,
                y,
                w: 20.,
                h: 20.,
            };
            self.fill(all, 5., accent)?;
            let ink = if light(accent) < 1500 {
                0xffffffff
            } else {
                0xff101214
            };
            for (a, b) in [((5., 10.5), (8.7, 14.)), ((8.7, 14.), (15., 6.8))] {
                self.draw(Draw::Line {
                    x: x + a.0,
                    y: y + a.1,
                    x2: x + b.0,
                    y2: y + b.1,
                    width: 2.,
                    color: ink,
                })?;
            }
            return Ok(());
        }
        self.draw(Draw::Outline {
            x,
            y,
            w: 20.,
            h: 20.,
            radius: if round { 10. } else { 5. },
            width: 2.,
            color,
        })?;
        if on {
            self.draw(Draw::Circle {
                x: x + 10.,
                y: y + 10.,
                radius: 5.,
                color,
            })?;
        }
        Ok(())
    }

    fn paint_picture(&mut self, id: i64, area: Area) -> Result<()> {
        let Some(picture) = self.obj(id)?.picture.clone() else {
            return Ok(());
        };
        let density = self.ui.screen.density;
        let pad = self.padding(id)?;
        let own = (
            picture.width as f32 / density,
            picture.height as f32 / density,
        );
        let room = Area {
            x: area.x + pad[0],
            y: area.y + pad[1],
            w: (area.w - pad[0] - pad[2]).max(0.),
            h: (area.h - pad[1] - pad[3]).max(0.),
        };
        if room.w <= 0. || room.h <= 0. {
            return Ok(());
        }
        let fit = (room.w / own.0).min(room.h / own.1);
        // The numbers of Android's `ScaleType`; without one a picture fits into its view.
        let (sx, sy, place) = match self.field(id, "scaleType")? {
            _ if !self.has(id, "scaleType")? => (fit, fit, 0.5),
            0 => (1., 1., 0.),
            1 => (room.w / own.0, room.h / own.1, 0.),
            2 => (fit, fit, 0.),
            4 => (fit, fit, 1.),
            5 => (1., 1., 0.5),
            6 => {
                let cover = (room.w / own.0).max(room.h / own.1);
                (cover, cover, 0.5)
            }
            7 => (fit.min(1.), fit.min(1.), 0.5),
            _ => (fit, fit, 0.5),
        };
        let (w, h) = (own.0 * sx, own.1 * sy);
        let over = w > room.w + 0.5 || h > room.h + 0.5;
        if over {
            self.draw(Draw::Clip {
                x: room.x,
                y: room.y,
                w: room.w,
                h: room.h,
            })?;
        }
        self.draw(Draw::Picture {
            x: room.x + (room.w - w) * place,
            y: room.y + (room.h - h) * place,
            w,
            h,
            picture,
        })?;
        if over {
            self.draw(Draw::Pop)?;
        }
        Ok(())
    }

    fn paint_text(&mut self, id: i64, area: Area, dark: bool) -> Result<()> {
        let (text, hint) = self.shown_text(id)?;
        let kind = self.kind(id)?;
        let typing = kind == Kind::Edit && self.ui.focus == id;
        if text.is_empty() && !typing {
            return Ok(());
        }
        let pad = self.padding(id)?;
        let room = (area.w - pad[0] - pad[2]).max(1.);
        let lines = self.lines(id, room)?;
        let face = self.face(id)?;
        let mut color = self
            .obj(id)?
            .fields
            .get("textColor")
            .copied()
            .map_or(if dark { 0xfffafafa } else { 0xff151618 }, |v| v as u32);
        if hint {
            color = faint(color, 0.55);
        }
        if self.field(id, "disabled")? != 0 {
            color = faint(color, 0.4);
        }
        let gravity = self.field(id, "gravity")?;
        let high = lines.len() as f32 * face.line;
        let top = area.y + self.text_top(id, area.h, high)?;
        let mut baseline = top + face.line * 0.8;
        let mut end = (area.x + pad[0], baseline);
        for text in lines {
            let font = self.ui.measure.as_ref().ok_or(BAD)?;
            let width = font.width(&text, face.size, face.bold);
            let free = (room - width).max(0.);
            let x = area.x
                + pad[0]
                + match gravity & 7 {
                    1 => free / 2.,
                    5 => free,
                    _ if kind == Kind::Button && gravity & 7 == 0 => free / 2.,
                    _ => 0.,
                };
            end = (if hint { x } else { x + width }, baseline);
            // Text that is far away from the screen costs nothing.
            let seen = baseline > -face.line && baseline < self.ui.screen.height + face.line;
            if !text.is_empty() && seen {
                self.draw(Draw::Text {
                    x,
                    baseline,
                    size: face.size,
                    bold: face.bold,
                    color,
                    text,
                })?;
            }
            baseline += face.line;
        }
        if typing {
            let caret = Area {
                x: end.0 + 1.,
                y: end.1 - face.size * 0.85,
                w: 2.,
                h: face.size * 1.1,
            };
            self.fill(caret, 1., self.accent(dark))?;
        }
        Ok(())
    }
}

/// The room beside the line of a slider, for its knob.
pub(super) const SEEK: f32 = 16.;
