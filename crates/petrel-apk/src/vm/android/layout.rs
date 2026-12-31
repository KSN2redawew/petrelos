// SPDX-License-Identifier: GPL-3.0-or-later
//! Sizes and places of views, by Android's own rules. Everything here is in points.
use super::*;

/// How much room a view gets in one direction.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Room {
    Exactly(f32),
    Most(f32),
    Any,
}

impl Room {
    fn limit(self) -> f32 {
        match self {
            Self::Exactly(v) | Self::Most(v) => v,
            Self::Any => f32::INFINITY,
        }
    }

    fn less(self, used: f32) -> Self {
        match self {
            Self::Exactly(v) => Self::Exactly((v - used).max(0.)),
            Self::Most(v) => Self::Most((v - used).max(0.)),
            Self::Any => Self::Any,
        }
    }

    /// The size of something that would like to be `natural`.
    fn settle(self, natural: f32) -> f32 {
        match self {
            Self::Exactly(v) => v,
            Self::Most(v) => natural.min(v),
            Self::Any => natural,
        }
    }

    /// What a child gets that wants a certain size.
    fn give(self, want: Want) -> Self {
        match (want, self) {
            (Want::Points(v), _) => Self::Exactly(v),
            (Want::Fill, room) => room,
            (Want::Wrap, Self::Any) => Self::Any,
            (Want::Wrap, Self::Exactly(v) | Self::Most(v)) => Self::Most(v),
        }
    }

    fn key(self) -> (u8, u32) {
        match self {
            Self::Exactly(v) => (0, v.to_bits()),
            Self::Most(v) => (1, v.to_bits()),
            Self::Any => (2, 0),
        }
    }

    /// As Android's `MeasureSpec`.
    fn spec(self, density: f32) -> i64 {
        let (mode, size) = match self {
            Self::Exactly(v) => (1u32, v),
            Self::Most(v) => (2, v),
            Self::Any => (0, 0.),
        };
        (mode << 30 | (size * density) as u32 & 0x3fff_ffff) as i32 as i64
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Want {
    Fill,
    Wrap,
    Points(f32),
}

pub(super) type Sizes = BTreeMap<(i64, (u8, u32), (u8, u32)), (f32, f32)>;

/// The size of a view, and where its children are in it.
#[derive(Default)]
pub(super) struct Placed {
    pub size: (f32, f32),
    pub children: Vec<(i64, Area)>,
    /// How far the content reaches over the end of a scrolling view.
    pub over: f32,
}

/// How the text of a view is set.
pub(super) struct Face {
    pub size: f32,
    pub bold: bool,
    pub line: f32,
}

const SIDES: [&str; 4] = ["Left", "Top", "Right", "Bottom"];
const GONE: i64 = 8;

/// The names under which an attribute for one or more sides is kept.
pub(super) fn spread(name: &str) -> Option<Vec<String>> {
    let (prefix, rest) = ["layout_margin", "padding"]
        .iter()
        .find_map(|p| name.strip_prefix(p).map(|rest| (p, rest)))?;
    let sides: &[&str] = match rest {
        "" => &SIDES,
        "Horizontal" => &["Left", "Right"],
        "Vertical" => &["Top", "Bottom"],
        "Left" | "Start" => &["Left"],
        "Right" | "End" => &["Right"],
        "Top" => &["Top"],
        "Bottom" => &["Bottom"],
        _ => return None,
    };
    Some(sides.iter().map(|side| format!("{prefix}{side}")).collect())
}

/// Where something of a size starts in a room: `None` where the gravity says nothing.
fn across(gravity: i64, room: f32, size: f32) -> Option<f32> {
    match gravity & 7 {
        1 => Some((room - size) / 2.),
        3 | 7 => Some(0.),
        5 => Some(room - size),
        _ => None,
    }
}

pub(super) fn down(gravity: i64, room: f32, size: f32) -> Option<f32> {
    across(gravity >> 4, room, size)
}

impl Vm {
    fn points(&self, id: i64, key: &str) -> Result<f32> {
        Ok(self.field(id, key)? as f32 / self.ui.screen.density)
    }

    pub(super) fn has(&self, id: i64, key: &str) -> Result<bool> {
        Ok(self.obj(id)?.fields.contains_key(key))
    }

    /// Left, top, right and bottom.
    fn margins(&self, id: i64) -> Result<[f32; 4]> {
        let mut out = [0.; 4];
        for (out, side) in out.iter_mut().zip(SIDES) {
            *out = self.points(id, &format!("layout_margin{side}"))?;
        }
        Ok(out)
    }

    pub(super) fn padding(&self, id: i64) -> Result<[f32; 4]> {
        let kind = self.kind(id)?;
        let mut out = match kind {
            Kind::Button => [14., 10., 14., 10.],
            Kind::Edit => [10., 8., 10., 8.],
            Kind::Row => [16., 8., 16., 8.],
            Kind::Choice => [8., 8., 28., 8.],
            _ => [0.; 4],
        };
        for (out, side) in out.iter_mut().zip(SIDES) {
            let key = format!("padding{side}");
            if self.has(id, &key)? {
                *out = self.points(id, &key)?;
            }
        }
        if kind == Kind::Toggle {
            // The box is before the text, a switch is behind it.
            if self.obj(id)?.class.ends_with("Switch;") {
                out[2] += 56.;
            } else {
                out[0] += 34.;
                out[2] += 10.;
            }
        }
        Ok(out)
    }

    pub(super) fn kind(&self, id: i64) -> Result<Kind> {
        let class = self.obj(id)?.class.as_str();
        Ok(if self.field(id, "toggle")? != 0 {
            Kind::Toggle
        } else if self.field(id, "button")? != 0 {
            Kind::Button
        } else if self.field(id, "edit")? != 0 {
            Kind::Edit
        } else if class.ends_with("Spinner;") {
            Kind::Choice
        } else if self.field(id, "progressBar")? != 0 {
            Kind::Progress
        } else if self.field(id, "row")? != 0
            || self.field(id, "menuItem")? != 0
            || self.field(id, "choice")? != 0
        {
            Kind::Row
        } else if self.field(id, "custom")? != 0
            || class == "Landroid/view/View;"
            || class.ends_with("SurfaceView;")
            || class.ends_with("WebView;")
        {
            Kind::Canvas
        } else if self.obj(id)?.picture.is_some() || class.ends_with("ImageView;") {
            Kind::Picture
        } else {
            Kind::Text
        })
    }

    pub(super) fn face(&self, id: i64) -> Result<Face> {
        let kind = self.kind(id)?;
        let size = match self.field(id, "textSize")? {
            0 => 16.,
            v => (v as f32 / self.ui.screen.density).clamp(1., 400.),
        };
        Ok(Face {
            size,
            bold: kind == Kind::Button || self.field(id, "textStyle")? & 1 != 0,
            line: (size * 1.25).ceil(),
        })
    }

    /// The text to show, and whether it is only a hint.
    pub(super) fn shown_text(&self, id: i64) -> Result<(String, bool)> {
        let text = &self.obj(id)?.text;
        if text.is_empty() && self.field(id, "hint")? != 0 {
            return Ok((self.text_of(self.field(id, "hint")?)?, true));
        }
        Ok((text.clone(), false))
    }

    /// Breaks the text of a view into lines that fit.
    pub(super) fn lines(&mut self, id: i64, room: f32) -> Result<Vec<String>> {
        let (text, _) = self.shown_text(id)?;
        self.step(1 + text.len() / 16)?;
        let Face { size, bold, .. } = self.face(id)?;
        let single = self.field(id, "singleLine")? != 0 || self.kind(id)? == Kind::Choice;
        let most = match self.field(id, "maxLines")? {
            _ if single => 1,
            n @ 1..=200 => n as usize,
            _ => 1000,
        };
        let font = self.ui.measure.as_ref().ok_or(BAD)?;
        let width = |text: &str| font.width(text, size, bold);
        // A little more than measured: what fits exactly must not break.
        let room = room + 0.5;
        let mut lines = vec![];
        for paragraph in text.split('\n') {
            if lines.len() > most {
                break;
            }
            if single || width(paragraph) <= room {
                lines.push(paragraph.to_string());
                continue;
            }
            let space = width(" ");
            let (mut line, mut used) = (String::new(), 0.);
            for word in paragraph.split(' ') {
                let wide = width(word);
                if !line.is_empty() && used + space + wide > room {
                    lines.push(std::mem::take(&mut line));
                    used = 0.;
                }
                if !line.is_empty() {
                    line.push(' ');
                    used += space;
                }
                if wide <= room {
                    line.push_str(word);
                    used += wide;
                    continue;
                }
                for c in word.chars() {
                    let one = width(c.encode_utf8(&mut [0; 4]));
                    if !line.is_empty() && used + one > room {
                        lines.push(std::mem::take(&mut line));
                        used = 0.;
                    }
                    line.push(c);
                    used += one;
                }
            }
            lines.push(line);
        }
        let cut = lines.len() > most;
        lines.truncate(most);
        if let Some(last) = lines.last_mut()
            && (cut || width(last) > room)
        {
            // Whoever types sees the end of a long line.
            let end = self.field(id, "edit")? != 0;
            while !last.is_empty() && width(last) + if end { 0. } else { width("…") } > room {
                if end {
                    last.remove(0);
                } else {
                    last.pop();
                }
            }
            if !end {
                last.push('…');
            }
        }
        Ok(lines)
    }

    /// How far below the top of a view its first line of text stands.
    fn baseline(&mut self, id: i64, size: (f32, f32)) -> Result<Option<f32>> {
        if !self.obj(id)?.data.is_empty()
            || matches!(
                self.kind(id)?,
                Kind::Picture | Kind::Canvas | Kind::Progress
            )
            || self.obj(id)?.picture.is_some()
        {
            return Ok(None);
        }
        let pad = self.padding(id)?;
        let count = self.lines(id, size.0 - pad[0] - pad[2])?.len();
        let line = self.face(id)?.line;
        let top = self.text_top(id, size.1, count as f32 * line)?;
        Ok(Some(top + line * 0.8))
    }

    /// Where the text of a view starts, from its top.
    pub(super) fn text_top(&self, id: i64, h: f32, text: f32) -> Result<f32> {
        let pad = self.padding(id)?;
        let room = h - pad[1] - pad[3];
        let middle = !matches!(self.kind(id)?, Kind::Text);
        let gravity = self.field(id, "gravity")?;
        let free = down(gravity, room, text);
        Ok(pad[1] + free.unwrap_or(if middle { (room - text) / 2. } else { 0. }))
    }

    /// The size that a view takes in a room.
    pub(super) fn measure(
        &mut self,
        id: i64,
        w: Room,
        h: Room,
        depth: usize,
    ) -> Result<(f32, f32)> {
        if let (Room::Exactly(w), Room::Exactly(h)) = (w, h) {
            return Ok((w, h));
        }
        let key = (id, w.key(), h.key());
        if let Some(&size) = self.ui.sizes.get(&key) {
            return Ok(size);
        }
        let size = self.arrange(id, w, h, depth)?.size;
        if self.ui.sizes.len() < 65536 {
            self.ui.sizes.insert(key, size);
        }
        Ok(size)
    }

    /// The children that take part.
    fn shown(&self, id: i64) -> Result<Vec<i64>> {
        let o = self.obj(id)?;
        if o.data.len() > 8192 {
            return Err("invalid view tree".into());
        }
        let mut children = match o.class.as_str() {
            "Landroid/widget/ViewSwitcher;" => o
                .data
                .get(self.field(id, "displayed")? as usize)
                .copied()
                .into_iter()
                .collect(),
            surface::DRAWER if self.field(id, "open")? == 0 => {
                o.data.iter().take(1).copied().collect()
            }
            _ => o.data.clone(),
        };
        for &child in &children {
            if self.field(child, "view")? == 0 {
                return Err("invalid view tree".into());
            }
        }
        children.retain(|&child| self.field(child, "visibility").is_ok_and(|v| v != GONE));
        Ok(children)
    }

    /// What a child wants in both directions.
    fn wants(&self, child: i64, unset: (Want, Want)) -> Result<(Want, Want)> {
        let want = |key: &str, unset: Want| -> Result<Want> {
            if !self.has(child, key)? {
                return Ok(unset);
            }
            Ok(match self.field(child, key)? {
                -1 => Want::Fill,
                v if v < 0 => Want::Wrap,
                v => Want::Points(v as f32 / self.ui.screen.density),
            })
        };
        Ok((
            want("layout_width", unset.0)?,
            want("layout_height", unset.1)?,
        ))
    }

    /// Measures a view and places its children.
    pub(super) fn arrange(&mut self, id: i64, w: Room, h: Room, depth: usize) -> Result<Placed> {
        self.step(4)?;
        if depth > 48 {
            return Err("view depth limit".into());
        }
        let children = self.shown(id)?;
        let least = (self.points(id, "minWidth")?, self.points(id, "minHeight")?);
        let mut placed = if children.is_empty() {
            let size = self.leaf(id, w, h)?;
            Placed {
                size,
                ..Placed::default()
            }
        } else {
            let class = self.obj(id)?.class.clone();
            match class.as_str() {
                "Landroid/widget/RelativeLayout;" => self.relative(id, &children, w, h, depth)?,
                "Landroid/widget/TableLayout;" => {
                    self.columns(&children, w, depth)?;
                    self.line(id, &children, true, w, h, depth)?
                }
                _ if class.ends_with("ScrollView;") || class == "Landroid/widget/ListView;" => {
                    self.scrolling(id, &children, &class, w, h, depth)?
                }
                _ if self.field(id, "linear")? != 0 => {
                    let vertical = self.field(id, "orientation")? != 0;
                    self.line(id, &children, vertical, w, h, depth)?
                }
                _ => self.stacked(id, &children, w, h, depth)?,
            }
        };
        if !matches!(w, Room::Exactly(_)) {
            placed.size.0 = placed.size.0.max(least.0).min(w.limit());
        }
        if !matches!(h, Room::Exactly(_)) {
            placed.size.1 = placed.size.1.max(least.1).min(h.limit());
        }
        Ok(placed)
    }

    /// The size of a view without children.
    fn leaf(&mut self, id: i64, w: Room, h: Room) -> Result<(f32, f32)> {
        let kind = self.kind(id)?;
        let pad = self.padding(id)?;
        let (wide, high) = (pad[0] + pad[2], pad[1] + pad[3]);
        let density = self.ui.screen.density;
        if self.field(id, "custom")? != 0 {
            let class = self.obj(id)?.class.clone();
            if self
                .resolve_method(&class, "onMeasure", "(II)V", true)
                .is_some()
            {
                self.set(id, "measuredWidth", 0)?;
                self.set(id, "measuredHeight", 0)?;
                let specs = [w.spec(density), h.spec(density)];
                self.callback(id, "onMeasure", "(II)V", &specs)?;
                let own = (
                    self.points(id, "measuredWidth")?.max(0.),
                    self.points(id, "measuredHeight")?.max(0.),
                );
                return Ok((w.settle(own.0), h.settle(own.1)));
            }
        }
        let picture = self
            .obj(id)?
            .picture
            .as_ref()
            .map(|p| (p.width as f32 / density, p.height as f32 / density));
        let natural = match kind {
            Kind::Canvas => {
                let all = |room: Room| match room {
                    Room::Any => 0.,
                    room => room.limit(),
                };
                (all(w), all(h))
            }
            Kind::Progress if self.obj(id)?.class.ends_with("SeekBar;") => {
                (w.limit().min(200.), 40.)
            }
            Kind::Progress => (w.limit().min(200.), 24.),
            _ if picture.is_some() => {
                let (pw, ph) = picture.ok_or(BAD)?;
                let (mut pw, mut ph) = (pw, ph);
                if self.field(id, "adjustViewBounds")? != 0 {
                    let fit = ((w.limit() - wide) / pw).min((h.limit() - high) / ph);
                    let fit = if matches!(w, Room::Exactly(_)) || matches!(h, Room::Exactly(_)) {
                        fit
                    } else {
                        fit.min(1.)
                    };
                    if fit.is_finite() && fit > 0. {
                        (pw, ph) = (pw * fit, ph * fit);
                    }
                }
                (pw + wide, ph + high)
            }
            Kind::Picture => (wide, high),
            _ => {
                let class = self.obj(id)?.class.as_str();
                if class.ends_with("Layout;") || class.ends_with("ViewGroup;") {
                    return Ok((w.settle(wide), h.settle(high)));
                }
                let lines = self.lines(id, w.limit() - wide)?;
                let face = self.face(id)?;
                let font = self.ui.measure.as_ref().ok_or(BAD)?;
                let text = lines
                    .iter()
                    .map(|line| font.width(line, face.size, face.bold))
                    .fold(0., f32::max);
                let least = match kind {
                    Kind::Button => (64., 48.),
                    Kind::Edit => (44., 48.),
                    Kind::Row | Kind::Choice => (48., 48.),
                    Kind::Toggle => (0., 44.),
                    _ => (0., 0.),
                };
                (
                    (text.ceil() + wide).max(least.0),
                    (lines.len() as f32 * face.line + high).max(least.1),
                )
            }
        };
        Ok((w.settle(natural.0), h.settle(natural.1)))
    }

    /// Children one after the other.
    fn line(
        &mut self,
        id: i64,
        children: &[i64],
        vertical: bool,
        w: Room,
        h: Room,
        depth: usize,
    ) -> Result<Placed> {
        struct Part {
            id: i64,
            /// Before, behind, and the same across.
            margin: [f32; 4],
            size: (f32, f32),
            weight: f32,
            across: Want,
        }
        // Everything below is (along, across).
        let turn = |v: (f32, f32)| if vertical { (v.1, v.0) } else { v };
        let sides = |v: [f32; 4]| {
            if vertical {
                [v[1], v[3], v[0], v[2]]
            } else {
                [v[0], v[2], v[1], v[3]]
            }
        };
        let pad = sides(self.padding(id)?);
        let (along, cross) = if vertical { (h, w) } else { (w, h) };
        let along_in = along.less(pad[0] + pad[1]);
        let cross_in = cross.less(pad[2] + pad[3]);
        let unset = if vertical {
            (Want::Fill, Want::Wrap)
        } else {
            (Want::Wrap, Want::Wrap)
        };
        let exact = matches!(along, Room::Exactly(_));
        let mut parts = Vec::with_capacity(children.len());
        let (mut used, mut total) = (0., 0.);
        for &child in children {
            let margin = sides(self.margins(child)?);
            let wants = self.wants(child, unset)?;
            let (mut want, want_across) = if vertical { (wants.1, wants.0) } else { wants };
            let mut weight = float(self.field(child, "layout_weight")?).max(0.);
            if !vertical && self.has(child, "cell")? {
                let cell = float(self.field(child, "cell")?) - margin[0] - margin[1];
                want = Want::Points(cell.max(0.));
                weight = 0.;
            }
            let shares = weight > 0. && want == Want::Points(0.);
            if shares && !exact {
                want = Want::Wrap;
            }
            let size = if shares && exact {
                (0., 0.)
            } else {
                let along = along_in.less(used + margin[0] + margin[1]).give(want);
                let cross = cross_in.less(margin[2] + margin[3]).give(want_across);
                self.sized(child, vertical, along, cross, depth)?
            };
            used += size.0 + margin[0] + margin[1];
            total += weight;
            parts.push(Part {
                id: child,
                margin,
                size,
                weight,
                across: want_across,
            });
        }
        if total > 0. && exact {
            let sum = float(self.field(id, "weightSum")?);
            let sum = if sum > 0. { sum } else { total };
            let extra = along_in.limit() - used;
            for part in parts.iter_mut().filter(|part| part.weight > 0.) {
                let new = (part.size.0 + extra * part.weight / sum).max(0.);
                let cross = cross_in
                    .less(part.margin[2] + part.margin[3])
                    .give(part.across);
                let size = self.sized(part.id, vertical, Room::Exactly(new), cross, depth)?;
                part.size = (new, size.1);
            }
            used = parts
                .iter()
                .map(|p| p.size.0 + p.margin[0] + p.margin[1])
                .sum();
        }
        let gravity = self.field(id, "gravity")?;
        let own = |vm: &Self, part: &Part| -> Result<i64> {
            let gravity = vm.field(part.id, "layout_gravity")?;
            Ok(if vm.has(part.id, "layout_gravity")? && gravity != -1 {
                gravity
            } else {
                0
            })
        };
        // Beside each other, texts stand on one line.
        let mut bases = vec![None; parts.len()];
        let mut deepest = 0f32;
        if !vertical && down(gravity, 0., 0.).is_none() {
            for (base, part) in bases.iter_mut().zip(&parts) {
                if down(own(self, part)?, 0., 0.).is_none() && part.across != Want::Fill {
                    *base = self
                        .baseline(part.id, part.size)?
                        .map(|base| base + part.margin[2]);
                    deepest = deepest.max(base.unwrap_or(0.));
                }
            }
        }
        let need = parts
            .iter()
            .zip(&bases)
            .map(|(part, base)| {
                part.size.1 + part.margin[2] + part.margin[3] + base.map_or(0., |b| deepest - b)
            })
            .fold(0., f32::max);
        let size = (
            along.settle(used + pad[0] + pad[1]),
            cross.settle(need + pad[2] + pad[3]),
        );
        let inner = (size.0 - pad[0] - pad[1], size.1 - pad[2] - pad[3]);
        let free = if vertical {
            down(gravity, inner.0, used)
        } else {
            across(gravity, inner.0, used)
        };
        let mut at = pad[0] + free.unwrap_or(0.).max(0.);
        let mut out = Vec::with_capacity(parts.len());
        for (part, base) in parts.iter().zip(&bases) {
            let room = (inner.1 - part.margin[2] - part.margin[3]).max(0.);
            let mut wide = part.size.1;
            if part.across == Want::Fill {
                wide = room;
            }
            let mine = own(self, part)?;
            let place = |gravity| {
                if vertical {
                    across(gravity, room, wide)
                } else {
                    down(gravity, room, wide)
                }
            };
            let shift = match base {
                Some(base) => deepest - base,
                None => place(mine).or_else(|| place(gravity)).unwrap_or(0.),
            };
            at += part.margin[0];
            let start = turn((at, pad[2] + part.margin[2] + shift));
            let size = turn((part.size.0, wide));
            out.push((
                part.id,
                Area {
                    x: start.0,
                    y: start.1,
                    w: size.0,
                    h: size.1,
                },
            ));
            at += part.size.0 + part.margin[1];
        }
        Ok(Placed {
            size: turn(size),
            children: out,
            over: 0.,
        })
    }

    /// Measures along and across a line.
    fn sized(
        &mut self,
        id: i64,
        vertical: bool,
        along: Room,
        cross: Room,
        depth: usize,
    ) -> Result<(f32, f32)> {
        if vertical {
            let (w, h) = self.measure(id, cross, along, depth + 1)?;
            Ok((h, w))
        } else {
            self.measure(id, along, cross, depth + 1)
        }
    }

    /// Gives the cells of a table's rows the width of their column.
    fn columns(&mut self, rows: &[i64], w: Room, depth: usize) -> Result<()> {
        let Some(&first) = rows.first() else {
            return Ok(());
        };
        let table = self.field(first, "parent")?;
        let mut widths: Vec<f32> = vec![];
        let mut cells = vec![];
        for &row in rows {
            if !self.obj(row)?.class.ends_with("TableRow;") {
                continue;
            }
            let mut at = 0;
            for cell in self.shown(row)? {
                self.edit(cell)?.fields.remove("cell");
                let span = self.field(cell, "layout_span")?.clamp(1, 64) as usize;
                if at + span > 256 {
                    return Err("table limit".into());
                }
                widths.resize(widths.len().max(at + span), 0.);
                let margin = self.margins(cell)?;
                let want = self.wants(cell, (Want::Wrap, Want::Wrap))?.0;
                let room = match w {
                    Room::Any => Room::Any,
                    room => Room::Most(room.limit()),
                };
                let room = match want {
                    Want::Points(v) if v > 0. => Room::Exactly(v),
                    _ => room,
                };
                let wide = self.measure(cell, room, Room::Any, depth + 2)?.0;
                if span == 1 {
                    widths[at] = widths[at].max(wide + margin[0] + margin[2]);
                }
                cells.push((cell, at, span));
                at += span;
            }
        }
        if let Room::Exactly(limit) | Room::Most(limit) = w
            && !widths.is_empty()
        {
            let pad = self.padding(table)?;
            let extra = limit - pad[0] - pad[2] - widths.iter().sum::<f32>();
            let list = self.field(table, "stretchColumns")?;
            let list = if list == 0 {
                String::new()
            } else {
                self.text_of(list)?
            };
            let chosen: Vec<usize> = if list.trim() == "*" || extra < 0. {
                (0..widths.len()).collect()
            } else {
                list.split(',')
                    .filter_map(|n| n.trim().parse().ok())
                    .filter(|n| *n < widths.len())
                    .collect()
            };
            for &i in &chosen {
                widths[i] = (widths[i] + extra / chosen.len() as f32).max(0.);
            }
        }
        for (cell, at, span) in cells {
            let wide: f32 = widths[at..at + span].iter().sum();
            self.set(cell, "cell", bits(wide))?;
        }
        // The rows were measured with other cells.
        self.ui.sizes.clear();
        Ok(())
    }

    /// Children on top of each other.
    fn stacked(
        &mut self,
        id: i64,
        children: &[i64],
        w: Room,
        h: Room,
        depth: usize,
    ) -> Result<Placed> {
        let pad = self.padding(id)?;
        let (wide, high) = (pad[0] + pad[2], pad[1] + pad[3]);
        let mut parts = Vec::with_capacity(children.len());
        let mut need = (0f32, 0f32);
        for &child in children {
            let m = self.margins(child)?;
            let wants = self.wants(child, (Want::Fill, Want::Fill))?;
            let size = self.measure(
                child,
                w.less(wide + m[0] + m[2]).give(wants.0),
                h.less(high + m[1] + m[3]).give(wants.1),
                depth + 1,
            )?;
            need.0 = need.0.max(size.0 + m[0] + m[2]);
            need.1 = need.1.max(size.1 + m[1] + m[3]);
            parts.push((child, m, wants, size));
        }
        let size = (w.settle(need.0 + wide), h.settle(need.1 + high));
        let mut out = Vec::with_capacity(parts.len());
        for (child, m, wants, (mut cw, mut ch)) in parts {
            let room = (
                (size.0 - wide - m[0] - m[2]).max(0.),
                (size.1 - high - m[1] - m[3]).max(0.),
            );
            if wants.0 == Want::Fill {
                cw = room.0;
            }
            if wants.1 == Want::Fill {
                ch = room.1;
            }
            let gravity = self.field(child, "layout_gravity")?.max(0);
            out.push((
                child,
                Area {
                    x: pad[0] + m[0] + across(gravity, room.0, cw).unwrap_or(0.),
                    y: pad[1] + m[1] + down(gravity, room.1, ch).unwrap_or(0.),
                    w: cw,
                    h: ch,
                },
            ));
        }
        Ok(Placed {
            size,
            children: out,
            over: 0.,
        })
    }

    /// Content that may be longer than its view.
    fn scrolling(
        &mut self,
        id: i64,
        children: &[i64],
        class: &str,
        w: Room,
        h: Room,
        depth: usize,
    ) -> Result<Placed> {
        let sideways = class.ends_with("HorizontalScrollView;");
        let (cw, ch) = if sideways {
            (Room::Any, h)
        } else {
            (w, Room::Any)
        };
        let mut placed = if class.ends_with("ListView;") {
            self.line(id, children, true, cw, ch, depth)?
        } else {
            self.stacked(id, children, cw, ch, depth)?
        };
        let whole = placed.size;
        placed.size = (w.settle(whole.0), h.settle(whole.1));
        let (long, view) = if sideways {
            (whole.0, placed.size.0)
        } else {
            (whole.1, placed.size.1)
        };
        if self.field(id, "fillViewport")? != 0 && long < view {
            for (_, area) in &mut placed.children {
                if sideways {
                    area.w += view - long;
                } else {
                    area.h += view - long;
                }
            }
        }
        placed.over = (long - view).max(0.);
        Ok(placed)
    }

    /// Children beside, above and below each other.
    fn relative(
        &mut self,
        id: i64,
        children: &[i64],
        w: Room,
        h: Room,
        depth: usize,
    ) -> Result<Placed> {
        let known = |room: Room| matches!(room, Room::Exactly(_)).then(|| room.limit());
        let (mut fixed_w, mut fixed_h) = (known(w), known(h));
        let pad = self.padding(id)?;
        // Without a size of its own it is as large as its content, and only then is its end known.
        if fixed_w.is_none() || fixed_h.is_none() {
            let places = self.related(children, w, h, (fixed_w, fixed_h), pad, depth)?;
            let mut need = (0f32, 0f32);
            for &(child, area) in &places {
                let m = self.margins(child)?;
                need.0 = need.0.max(area.x + area.w + m[2] + pad[2]);
                need.1 = need.1.max(area.y + area.h + m[3] + pad[3]);
            }
            let least = (self.points(id, "minWidth")?, self.points(id, "minHeight")?);
            fixed_w = fixed_w.or(Some(w.settle(need.0.max(least.0))));
            fixed_h = fixed_h.or(Some(h.settle(need.1.max(least.1))));
        }
        let children = self.related(children, w, h, (fixed_w, fixed_h), pad, depth)?;
        Ok(Placed {
            size: (fixed_w.unwrap_or(0.), fixed_h.unwrap_or(0.)),
            children,
            over: 0.,
        })
    }

    fn related(
        &mut self,
        children: &[i64],
        w: Room,
        h: Room,
        whole: (Option<f32>, Option<f32>),
        pad: [f32; 4],
        depth: usize,
    ) -> Result<Vec<(i64, Area)>> {
        const ACROSS: Rules = Rules {
            before: ["layout_toLeftOf", "layout_toStartOf"],
            behind: ["layout_toRightOf", "layout_toEndOf"],
            start: ["layout_alignLeft", "layout_alignStart"],
            end: ["layout_alignRight", "layout_alignEnd"],
            first: ["layout_alignParentLeft", "layout_alignParentStart"],
            last: ["layout_alignParentRight", "layout_alignParentEnd"],
            middle: "layout_centerHorizontal",
        };
        const DOWN: Rules = Rules {
            before: ["layout_above", ""],
            behind: ["layout_below", ""],
            start: ["layout_alignTop", "layout_alignBaseline"],
            end: ["layout_alignBottom", ""],
            first: ["layout_alignParentTop", ""],
            last: ["layout_alignParentBottom", ""],
            middle: "layout_centerVertical",
        };
        let ids: Vec<i64> = children
            .iter()
            .map(|&child| self.field(child, "id"))
            .collect::<Result<_>>()?;
        let mut done: BTreeMap<i64, Area> = BTreeMap::new();
        let mut places = vec![None; children.len()];
        // Whoever stands beside another one waits for it. A circle is cut open.
        while let Some(next) = places.iter().position(Option::is_none) {
            self.step(children.len())?;
            let mut chosen = next;
            for (i, &child) in children.iter().enumerate() {
                if places[i].is_some() {
                    continue;
                }
                let mut free = true;
                for key in [ACROSS, DOWN].iter().flat_map(Rules::anchors) {
                    let anchor = self.field(child, key)?;
                    free &= anchor == 0 || !ids.contains(&anchor) || done.contains_key(&anchor);
                }
                if free {
                    chosen = i;
                    break;
                }
            }
            let child = children[chosen];
            let m = self.margins(child)?;
            let wants = self.wants(child, (Want::Wrap, Want::Wrap))?;
            let x = self.edges(
                child,
                &ACROSS,
                &done,
                whole.0,
                (pad[0], pad[2]),
                (m[0], m[2]),
            )?;
            let y = self.edges(child, &DOWN, &done, whole.1, (pad[1], pad[3]), (m[1], m[3]))?;
            let room =
                |edges: &Edges, want: Want, own: Room| match (edges.from, edges.to) {
                    (Some(from), Some(to)) => Room::Exactly((to - from).max(0.)),
                    (from, to) => {
                        let end = to.or(edges.end);
                        match end {
                            Some(end) => Room::Exactly((end - from.unwrap_or(edges.start)).max(0.))
                                .give(want),
                            None => match own {
                                Room::Any => Room::Any.give(want),
                                // The end is not known yet: as much as there may be.
                                own => Room::Most((own.limit() - from.unwrap_or(0.)).max(0.))
                                    .give(want),
                            },
                        }
                    }
                };
            let size =
                self.measure(child, room(&x, wants.0, w), room(&y, wants.1, h), depth + 1)?;
            let area = Area {
                x: x.place(size.0),
                y: y.place(size.1),
                w: size.0,
                h: size.1,
            };
            done.insert(ids[chosen], area);
            places[chosen] = Some((child, area));
        }
        Ok(places.into_iter().flatten().collect())
    }

    /// Where a child must start and end in one direction.
    fn edges(
        &self,
        child: i64,
        rules: &Rules,
        done: &BTreeMap<i64, Area>,
        whole: Option<f32>,
        pad: (f32, f32),
        margin: (f32, f32),
    ) -> Result<Edges> {
        let across = rules.middle.ends_with("Horizontal");
        let find = |keys: [&'static str; 2]| -> Result<Option<(f32, f32)>> {
            for key in keys.into_iter().filter(|key| !key.is_empty()) {
                let anchor = self.field(child, key)?;
                if let Some(area) = done.get(&anchor).filter(|_| anchor != 0) {
                    return Ok(Some(if across {
                        (area.x, area.x + area.w)
                    } else {
                        (area.y, area.y + area.h)
                    }));
                }
            }
            Ok(None)
        };
        let says = |keys: [&'static str; 2]| -> Result<bool> {
            let mut any = false;
            for key in keys.into_iter().filter(|key| !key.is_empty()) {
                any |= self.field(child, key)? != 0;
            }
            Ok(any)
        };
        let start = pad.0 + margin.0;
        let end = whole.map(|whole| whole - pad.1 - margin.1);
        let mut from = find(rules.behind)?.map(|a| a.1 + margin.0);
        from = from.or(find(rules.start)?.map(|a| a.0 + margin.0));
        if from.is_none() && says(rules.first)? {
            from = Some(start);
        }
        let mut to = find(rules.before)?.map(|a| a.0 - margin.1);
        to = to.or(find(rules.end)?.map(|a| a.1 - margin.1));
        if to.is_none() && says(rules.last)? {
            to = end;
        }
        let middle = says([rules.middle, "layout_centerInParent"])?;
        Ok(Edges {
            from,
            to,
            start,
            end,
            middle,
        })
    }
}

/// The rules of a relative layout in one direction.
struct Rules {
    before: [&'static str; 2],
    behind: [&'static str; 2],
    start: [&'static str; 2],
    end: [&'static str; 2],
    first: [&'static str; 2],
    last: [&'static str; 2],
    middle: &'static str,
}

impl Rules {
    fn anchors(&self) -> impl Iterator<Item = &'static str> {
        [self.before, self.behind, self.start, self.end]
            .into_iter()
            .flatten()
            .filter(|key| !key.is_empty())
    }
}

struct Edges {
    /// Where it must start and end.
    from: Option<f32>,
    to: Option<f32>,
    /// Where the parent starts and ends.
    start: f32,
    end: Option<f32>,
    middle: bool,
}

impl Edges {
    fn place(&self, size: f32) -> f32 {
        match (self.from, self.to, self.end) {
            (Some(from), ..) => from,
            (None, Some(to), _) => to - size,
            (None, None, Some(end)) if self.middle => self.start + (end - self.start - size) / 2.,
            _ => self.start,
        }
    }
}

/// What a view is, as far as its look goes.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Kind {
    Text,
    Button,
    Edit,
    Toggle,
    /// A line of a list or a menu.
    Row,
    /// Opens a list to choose from.
    Choice,
    Progress,
    Picture,
    /// Draws by itself.
    Canvas,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every letter is half as wide as it is high.
    struct Font;

    impl Measure for Font {
        fn width(&self, text: &str, size: f32, _: bool) -> f32 {
            text.chars().count() as f32 * size / 2.
        }
    }

    fn vm() -> Vm {
        let mut vm = crate::vm::engine();
        vm.ui.screen.density = 2.;
        vm.ui.measure = Some(Box::new(Font));
        vm
    }

    /// Sizes in points, as in a layout: -1 fills, -2 wraps.
    fn view(vm: &mut Vm, class: &str, size: (i64, i64), more: &[(&str, i64)]) -> i64 {
        let class = format!("Landroid/widget/{class};");
        let id = vm.alloc(&class).unwrap();
        vm.view_init(id, &class).unwrap();
        for (key, v) in [("layout_width", size.0), ("layout_height", size.1)] {
            vm.set(id, key, if v > 0 { v * 2 } else { v }).unwrap();
        }
        for (key, v) in more {
            vm.set(id, key, *v).unwrap();
        }
        id
    }

    fn places(vm: &mut Vm, id: i64, w: Room, h: Room) -> ((f32, f32), Vec<[f32; 4]>) {
        let placed = vm.arrange(id, w, h, 0).unwrap();
        let areas = placed.children.iter().map(|c| [c.1.x, c.1.y, c.1.w, c.1.h]);
        (placed.size, areas.collect())
    }

    const ONE: i64 = 0x3f80_0000;

    #[test]
    fn weights_share_what_is_left() {
        let mut vm = vm();
        let row = view(&mut vm, "LinearLayout", (-1, -2), &[("paddingLeft", 20)]);
        for more in [
            &[][..],
            &[("layout_weight", ONE), ("layout_marginLeft", 8)],
            &[("layout_weight", ONE)],
        ] {
            let wide = if more.is_empty() { 50 } else { 0 };
            let child = view(&mut vm, "ImageView", (wide, 30), more);
            vm.add(row, child).unwrap();
        }
        let (size, children) = places(&mut vm, row, Room::Exactly(164.), Room::Any);
        assert_eq!(size, (164., 30.));
        let wanted = [
            [10., 0., 50., 30.],
            [64., 0., 50., 30.],
            [114., 0., 50., 30.],
        ];
        assert_eq!(children, wanted);
    }

    #[test]
    fn text_breaks_where_it_must() {
        let mut vm = vm();
        let text = view(&mut vm, "TextView", (-2, -2), &[("textSize", 40)]);
        vm.edit(text).unwrap().text = "one two three\nfour abcdefghijkl".into();
        // Ten points a letter.
        let lines = vm.lines(text, 80.).unwrap();
        assert_eq!(lines, ["one two", "three", "four", "abcdefgh", "ijkl"]);
        let size = vm.measure(text, Room::Most(80.), Room::Any, 0).unwrap();
        assert_eq!(size, (80., 125.));
        vm.set(text, "maxLines", 2).unwrap();
        assert_eq!(vm.lines(text, 80.).unwrap(), ["one two", "three…"]);
    }

    #[test]
    fn a_relative_layout_follows_its_rules() {
        let mut vm = vm();
        let root = view(&mut vm, "RelativeLayout", (-1, -1), &[]);
        let title = view(
            &mut vm,
            "ImageView",
            (40, 20),
            &[("id", 1), ("layout_centerHorizontal", -1)],
        );
        // Stands between the two others, and comes before one of them.
        let middle = view(
            &mut vm,
            "ImageView",
            (-1, -1),
            &[("layout_below", 1), ("layout_above", 2)],
        );
        let button = view(
            &mut vm,
            "ImageView",
            (-1, 30),
            &[("id", 2), ("layout_alignParentBottom", -1)],
        );
        for child in [title, middle, button] {
            vm.add(root, child).unwrap();
        }
        let exact = (Room::Exactly(100.), Room::Exactly(200.));
        let children = places(&mut vm, root, exact.0, exact.1).1;
        let wanted = [
            [30., 0., 40., 20.],
            [0., 20., 100., 150.],
            [0., 170., 100., 30.],
        ];
        assert_eq!(children, wanted);
        // Two that wait for each other are placed anyway.
        vm.set(title, "layout_below", 2).unwrap();
        vm.set(button, "layout_below", 1).unwrap();
        assert_eq!(places(&mut vm, root, exact.0, exact.1).1.len(), 3);
    }

    #[test]
    fn columns_of_a_table_are_equally_wide_in_all_rows() {
        let mut vm = vm();
        let table = view(&mut vm, "TableLayout", (-1, -2), &[]);
        let all = vm.string("1").unwrap();
        vm.set(table, "stretchColumns", all).unwrap();
        for widths in [[20, 30], [50, 10]] {
            let row = view(&mut vm, "TableRow", (-1, -2), &[]);
            vm.add(table, row).unwrap();
            for wide in widths {
                let cell = view(&mut vm, "ImageView", (wide, 10), &[]);
                vm.add(row, cell).unwrap();
            }
        }
        places(&mut vm, table, Room::Exactly(100.), Room::Any);
        for row in vm.obj(table).unwrap().data.clone() {
            let cells = places(&mut vm, row, Room::Exactly(100.), Room::Any).1;
            assert_eq!([cells[0][2], cells[1][0], cells[1][2]], [50., 50., 50.]);
        }
    }

    #[test]
    fn long_content_scrolls() {
        let mut vm = vm();
        let scroll = view(&mut vm, "ScrollView", (-1, -1), &[]);
        let child = view(&mut vm, "ImageView", (-1, 500), &[]);
        vm.add(scroll, child).unwrap();
        let placed = vm
            .arrange(scroll, Room::Exactly(100.), Room::Exactly(200.), 0)
            .unwrap();
        assert_eq!(placed.over, 300.);
        assert_eq!(placed.children[0].1.h, 500.);
    }
}
