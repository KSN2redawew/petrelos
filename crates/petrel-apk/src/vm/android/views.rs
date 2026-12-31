// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
pub(super) fn dim(v: &Value, density: f32) -> Result<i64> {
    if v.0 == 16 {
        return Ok(v.1 as i32 as i64);
    }
    if v.0 != 5 {
        return Err(format!("dimension type {} unsupported", v.0));
    }
    let scale = [1., 1. / 128., 1. / 32768., 1. / 8388608.][(v.1 >> 4) & 3];
    let unit = match v.1 & 15 {
        0 => 1.,
        1 | 2 => density,
        _ => return Err(format!("dimension unit {} unsupported", v.1 & 15)),
    };
    Ok(((v.1 as i32 >> 8) as f32 * scale * unit).round() as i64)
}
impl Vm {
    fn themed<'a>(&'a self, value: &'a Value) -> Result<&'a Value> {
        let mut v = self.apk.res.resolve(value)?;
        for _ in 0..16 {
            if v.0 != 2 {
                return Ok(v);
            }
            let mut theme = self.field(self.ui.activity, "theme")? as usize;
            let mut found = None;
            for _ in 0..16 {
                let Some((_, parent, bag)) = self.apk.res.bags.get(&theme) else {
                    break;
                };
                if let Some(item) = bag.get(&v.1) {
                    found = Some(item);
                    break;
                }
                theme = *parent;
            }
            v = self
                .apk
                .res
                .resolve(found.ok_or_else(|| format!("theme attribute {:#x} unsupported", v.1))?)?;
        }
        Err("theme cycle".into())
    }

    pub(super) fn resource(&self, id: i64) -> Result<Value> {
        Ok(self
            .apk
            .res
            .resolve(&Value(1, id as u32 as usize, String::new()))?
            .clone())
    }
    pub(super) fn resource_text(&self, id: i64) -> Result<String> {
        let v = self.resource(id)?;
        if v.0 != 3 {
            return Err(format!("resource {id:#x} type {} is not a string", v.0));
        }
        Ok(v.2)
    }
    pub(super) fn entries(&mut self, rid: usize) -> Result<i64> {
        let bag = self
            .apk
            .res
            .bags
            .get(&rid)
            .ok_or_else(|| format!("missing entries {:#x}", rid))?;
        let mut items = vec![];
        for item in bag.2.values() {
            let text = &self.apk.res.resolve(item)?.2;
            if items.len() >= 1024 || text.len() > 4096 {
                return Err("entries limit".into());
            }
            items.push(text.clone());
        }
        let data = self.alloc("[Ljava/lang/String;")?;
        for text in items {
            let v = self.string(&text)?;
            self.edit(data)?.data.push(v)
        }
        Ok(data)
    }
    pub(super) fn inflate(&mut self, rid: i64) -> Result<i64> {
        let name = self.resource_text(rid)?;
        let tags = xml(self
            .apk
            .files
            .get(&name)
            .ok_or_else(|| format!("layout {name} missing"))?)?;
        let mut stack = vec![];
        let mut overlays = vec![];
        for tag in tags {
            overlays.truncate(tag.depth);
            overlays.push(tag.attrs.get("theme").map_or(0, |t| t.1));
            self.step(1)?;
            if tag.depth >= 48 || tag.depth > stack.len() || tag.depth == 0 && !stack.is_empty() {
                return Err("invalid layout depth".into());
            }
            stack.truncate(tag.depth);
            let class = if tag.name == "merge" {
                "Landroid/widget/FrameLayout;".into()
            } else if tag.name == "SurfaceView" {
                "Landroid/view/SurfaceView;".into()
            } else if tag.name.contains('.') {
                descriptor(&tag.name)
            } else if tag.name == "View" {
                "Landroid/view/View;".into()
            } else {
                format!("Landroid/widget/{};", tag.name)
            };
            let id = self.alloc(&class)?;
            if class == surface::DRAWER {
                self.set(id, "view", 1)?
            } else if self.apk.program.supers.contains_key(&class) {
                let attrs = self.alloc("Landroid/util/AttributeSet;")?;
                for (k, rid) in &tag.ids {
                    let v = tag.attrs.get(k).ok_or(BAD)?;
                    self.set(attrs, &format!("type{rid}"), v.0 as i64)?;
                    let val = if v.0 == 3 {
                        self.string(&v.2)?
                    } else {
                        v.1 as i64
                    };
                    self.set(attrs, &rid.to_string(), val)?;
                }
                self.ensure(&class)?;
                self.call(
                    &class,
                    "<init>",
                    "(Landroid/content/Context;Landroid/util/AttributeSet;)V",
                    &[id, self.ui.activity, attrs],
                    false,
                )?;
            } else {
                self.view_init(id, &class)?
            }
            for (k, value) in tag.attrs {
                if k == "entries" {
                    let data = self.entries(value.1)?;
                    self.bind(id, data)?;
                    continue;
                }
                if matches!(
                    k.as_str(),
                    "layout_below"
                        | "layout_alignParentBottom"
                        | "layout_centerHorizontal"
                        | "textStyle"
                ) {
                    self.set(id, &k, value.1 as i64)?;
                    continue;
                }
                if k == "id" {
                    self.set(id, "id", value.1 as i32 as i64)?;
                    continue;
                }
                if !matches!(
                    k.as_str(),
                    "text"
                        | "layout_weight"
                        | "orientation"
                        | "layout_width"
                        | "layout_height"
                        | "background"
                        | "textColor"
                        | "textSize"
                        | "visibility"
                        | "checked"
                        | "onClick"
                        | "hint"
                        | "src"
                ) {
                    continue;
                }
                let themed = if value.0 == 2 {
                    overlays
                        .iter()
                        .rev()
                        .filter_map(|key| self.apk.res.bags.get(key))
                        .find_map(|bag| bag.2.get(&value.1))
                        .unwrap_or(&value)
                } else {
                    &value
                };
                let v = self.themed(themed)?.clone();
                match k.as_str() {
                    "text" | "hint" | "onClick" if v.0 == 3 => {
                        self.charge(v.2.len())?;
                        if k == "text" {
                            self.edit(id)?.text = v.2
                        } else {
                            let s = self.string(&v.2)?;
                            self.set(id, &k, s)?
                        }
                    }
                    "layout_width" | "layout_height" | "textSize" => {
                        self.set(id, &k, dim(&v, self.ui.screen.density)?)?
                    }
                    "layout_weight" | "orientation" | "visibility" | "checked" => {
                        self.set(id, &k, v.1 as i64)?
                    }
                    "textColor" | "background" if (28..=31).contains(&v.0) => {
                        self.set(id, &k, v.1 as i64)?
                    }
                    "src" | "background" if v.0 == 3 => self.image(id, &v.2)?,
                    _ => {
                        return Err(format!(
                            "layout {name} {k} resource type {} unsupported",
                            v.0
                        ));
                    }
                }
            }
            if let Some(&parent) = stack.last() {
                self.add(parent, id)?
            }
            stack.push(id);
        }
        get(&stack, 0)
    }
    pub(super) fn image(&mut self, id: i64, name: &str) -> Result<()> {
        let mut path = name.to_string();
        for _ in 0..8 {
            if !path.ends_with(".xml") {
                break;
            }
            let tags = xml(self.apk.files.get(&path).ok_or(BAD)?)?;
            let root = tags.first().ok_or(BAD)?;
            match root.name.as_str() {
                "vector" => return self.vector(id, &tags),
                "selector" => {
                    let t = tags
                        .iter()
                        .find(|t| t.name == "item" && t.attrs.len() == 1)
                        .ok_or("drawable selector missing default")?;
                    let v = self.apk.res.resolve(t.attrs.get("drawable").ok_or(BAD)?)?;
                    if v.0 != 3 {
                        return Err(format!("drawable type {} unsupported", v.0));
                    }
                    path = v.2.clone();
                }
                "inset" | "shape" => {
                    let solid = tags
                        .iter()
                        .find(|t| t.name == "solid")
                        .ok_or_else(|| format!("shape {path} without solid unsupported"))?;
                    let v = self.themed(solid.attrs.get("color").ok_or(BAD)?)?;
                    if !(28..=31).contains(&v.0) {
                        return Err(format!(
                            "shape color type {} value {:#x} unsupported",
                            v.0, v.1
                        ));
                    }
                    return self.set(id, "background", v.1 as i64);
                }
                t => return Err(format!("drawable {path} {t} unsupported")),
            }
        }
        let name = &path[..];
        let pic = picture(
            self.apk
                .files
                .get(name)
                .ok_or_else(|| format!("missing image {name}"))?,
        )
        .map_err(|e| format!("{name}: {e}"))?;
        self.charge(pic.rgba.len())?;
        self.edit(id)?.picture = Some(pic);
        Ok(())
    }
    pub(super) fn view_init(&mut self, id: i64, c: &str) -> Result<()> {
        match c {
            "Landroid/widget/LinearLayout;"
            | "Landroid/widget/RadioGroup;"
            | "Landroid/widget/TableRow;"
            | "Landroid/widget/TableLayout;" => {
                self.set(id, "linear", 1)?;
                if c.ends_with("TableLayout;") {
                    self.set(id, "orientation", 1)?
                }
            }
            "Landroid/widget/ViewSwitcher;"
            | "Landroid/view/SurfaceView;"
            | "Landroid/widget/FrameLayout;"
            | "Landroid/widget/RelativeLayout;"
            | "Landroid/widget/ScrollView;"
            | "Landroid/widget/HorizontalScrollView;"
            | "Landroid/widget/ImageView;"
            | "Landroid/widget/TextView;"
            | "Landroid/view/ViewGroup;" => (),
            "Landroid/widget/ListView;" | "Landroid/widget/Spinner;" => {
                self.set(id, "linear", 1)?;
                self.set(id, "orientation", 1)?
            }
            "Landroid/widget/Button;" | "Landroid/widget/ImageButton;" => {
                self.set(id, "button", 1)?
            }
            "Landroid/widget/EditText;" => self.set(id, "edit", 1)?,
            "Landroid/widget/CheckBox;"
            | "Landroid/widget/RadioButton;"
            | "Landroid/widget/Switch;" => self.set(id, "toggle", 1)?,
            "Landroid/widget/SeekBar;" | "Landroid/widget/ProgressBar;" => {
                self.set(id, "max", 100)?;
                self.set(id, "progressBar", 1)?
            }
            "Landroid/view/View;" => {
                if self.obj(id)?.class != c {
                    self.set(id, "custom", 1)?
                }
            }
            _ => return Err(format!("view {c} is not supported")),
        }
        self.set(id, "view", 1)
    }
    pub(super) fn add(&mut self, parent: i64, id: i64) -> Result<()> {
        if self.field(id, "view")? == 0 || self.field(id, "parent")? != 0 || id == parent {
            return Err("invalid view child".into());
        }
        self.charge(16)?;
        self.set(id, "parent", parent)?;
        self.edit(parent)?.data.push(id);
        self.ui.dirty = true;
        Ok(())
    }
    pub(super) fn find(&mut self, root: i64, key: i64) -> Result<i64> {
        let mut stack = vec![root];
        while let Some(id) = stack.pop() {
            self.step(1)?;
            if id == 0 {
                continue;
            }
            if self.obj(id)?.fields.get("id") == Some(&key) {
                return Ok(id);
            }
            let children = &self.obj(id)?.data;
            if stack.len() + children.len() > 16384 {
                return Err("view limit".into());
            }
            stack.extend_from_slice(children)
        }
        Ok(0)
    }
    pub(super) fn draw(&mut self, d: Draw) -> Result<()> {
        if self.ui.locked != 0 {
            self.ui.pending_bytes += 128
                + if let Draw::Text { text, .. } = &d {
                    text.len()
                } else {
                    0
                };
            if self.ui.pending_bytes > 8 << 20 {
                return Err("surface frame limit".into());
            }
            self.ui.pending.push(d);
            return Ok(());
        }
        self.ui.frame_bytes += 128
            + if let Draw::Text { text, .. } = &d {
                text.len()
            } else {
                0
            };
        if self.ui.frame_bytes > 8 << 20 {
            return Err("frame limit".into());
        }
        self.ui.frame.push(d);
        Ok(())
    }
    pub(super) fn render(&mut self) -> Result<()> {
        self.ui.dirty = false;
        let frame = std::mem::take(&mut self.ui.frame);
        let hits = std::mem::take(&mut self.ui.hits);
        if let Err(e) = self.build_frame() {
            self.ui.frame = frame;
            self.ui.hits = hits;
            return Err(e);
        }
        Ok(())
    }
    fn build_frame(&mut self) -> Result<()> {
        self.ui.frame_bytes = 0;
        let s = self.ui.screen;
        let area = Area {
            x: 0.,
            y: 0.,
            w: s.width,
            h: s.height,
        };
        self.draw(Draw::Rect {
            x: 0.,
            y: 0.,
            w: s.width,
            h: s.height,
            radius: 0.,
            color: self
                .obj(self.ui.activity)?
                .fields
                .get("background")
                .copied()
                .map_or(if s.dark { 0xff151618 } else { 0xfffafafa }, |x| x as u32),
        })?;
        if self.ui.root != 0 {
            let bar = self.field(self.ui.activity, "toolbar")?;
            let mut content = area;
            if bar != 0 {
                self.layout(
                    bar,
                    Area {
                        w: if self.obj(bar)?.class.ends_with("Toolbar;") {
                            48.
                        } else {
                            area.w
                        },
                        h: 48.,
                        ..area
                    },
                    0,
                )?;
                content.y += 48.;
                content.h = (content.h - 48.).max(0.);
            }
            let custom = self.field(self.ui.activity, "barCustom")?;
            if custom != 0 {
                self.layout(
                    custom,
                    Area {
                        x: 48.,
                        w: (area.w - 48.).max(0.),
                        h: 48.,
                        ..area
                    },
                    0,
                )?;
            }
            let item = self.field(self.ui.activity, "searchItem")?;
            if item != 0 {
                self.layout(
                    self.field(item, "actionView")?,
                    Area { h: 48., ..content },
                    0,
                )?;
                content.y += 48.;
                content.h = (content.h - 48.).max(0.);
            }
            self.layout(self.ui.root, content, 0)?;
        }
        let menu = self.field(self.ui.activity, "menuButton")?;
        if menu != 0 {
            self.layout(
                menu,
                Area {
                    x: s.width - 88.,
                    y: s.height - 48.,
                    w: 88.,
                    h: 48.,
                },
                0,
            )?
        }
        if self.ui.popup != 0 {
            self.ui.hits.clear();
            self.draw(Draw::Rect {
                x: 0.,
                y: 0.,
                w: s.width,
                h: s.height,
                radius: 0.,
                color: if s.dark { 0xff181818 } else { 0xffffffff },
            })?;
            self.layout(self.ui.popup, area, 0)?
        }
        Ok(())
    }
    fn layout(&mut self, id: i64, area: Area, depth: usize) -> Result<()> {
        self.step(1)?;
        if depth > 48 || self.ui.hits.len() >= 8192 {
            return Err("view limit".into());
        }
        if self.field(id, "visibility")? != 0 {
            return Ok(());
        }
        let Area { w, h, .. } = area;
        let scale = self.ui.screen.density;
        let old_w = self.field(id, "width")?;
        let old_h = self.field(id, "height")?;
        self.set(id, "width", (w * scale) as i64)?;
        self.set(id, "height", (h * scale) as i64)?;
        if self.field(id, "custom")? != 0
            && (old_w != (w * scale) as i64 || old_h != (h * scale) as i64)
        {
            let class = &self.obj(id)?.class;
            if self
                .resolve_method(class, "onSizeChanged", "(IIII)V", true)
                .is_some()
            {
                self.callback(
                    id,
                    "onSizeChanged",
                    "(IIII)V",
                    &[(w * scale) as i64, (h * scale) as i64, old_w, old_h],
                )?;
            }
        }
        self.ui.hits.push((id, area));
        self.paint_view(id, area)?;
        self.surface(id, area)?;
        if self.field(id, "view")? == 0 || self.obj(id)?.data.len() > 8192 {
            return Err("invalid view tree".into());
        }
        let mut children = self.obj(id)?.data.clone();
        if self.obj(id)?.class == "Landroid/widget/ViewSwitcher;" {
            children = children
                .get(self.field(id, "displayed")? as usize)
                .copied()
                .into_iter()
                .collect();
        }
        if self.obj(id)?.class == surface::DRAWER && self.field(id, "open")? == 0 {
            children.truncate(1)
        }
        let relative = self.obj(id)?.class == "Landroid/widget/RelativeLayout;";
        let mut bottoms = BTreeMap::new();
        let linear = self.field(id, "linear")? != 0;
        let vertical = self.field(id, "orientation")? != 0;
        let count = children.len().max(1) as f32;
        let class = self.obj(id)?.class.as_str();
        let scrollable = class.ends_with("ScrollView;") || class == "Landroid/widget/ListView;";
        let horizontal = class.ends_with("HorizontalScrollView;");
        let scroll = float(self.field(id, "scroll")?);
        let hit_start = self.ui.hits.len();
        if scrollable {
            self.draw(Draw::Clip {
                x: area.x,
                y: area.y,
                w,
                h,
            })?
        }
        let mut total = 0.;
        let mut remaining = if vertical { h } else { w };
        for &child in &children {
            let weight = float(self.field(child, "layout_weight")?).max(0.);
            total += weight;
            let dim = self.field(
                child,
                if vertical {
                    "layout_height"
                } else {
                    "layout_width"
                },
            )?;
            if dim > 0 {
                remaining -= dim as f32 / scale
            } else if weight == 0. {
                remaining -= 48.;
            }
        }
        let mut offset = 0.;
        for child in children {
            let mut a = area;
            let cw = self.field(child, "layout_width")?;
            let ch = self.field(child, "layout_height")?;
            let weight = float(self.field(child, "layout_weight")?).max(0.);
            let extra = if total > 0. {
                remaining.max(0.) * weight / total
            } else {
                0.
            };
            if linear {
                if vertical {
                    a.y += offset;
                    a.h = if weight > 0. {
                        extra
                    } else if ch == -1 {
                        (h - offset).max(0.)
                    } else if ch > 0 {
                        ch as f32 / scale
                    } else {
                        48.
                    };
                    offset += a.h
                } else {
                    a.x += offset;
                    a.w = if weight > 0. {
                        extra
                    } else if cw > 0 {
                        cw as f32 / scale
                    } else {
                        w / count
                    };
                    offset += a.w
                }
            }
            if cw > 0 {
                a.w = cw as f32 / scale
            }
            if ch > 0 {
                a.h = ch as f32 / scale
            }
            if relative {
                let below = self.field(child, "layout_below")?;
                if below != 0 {
                    a.y = *bottoms
                        .get(&below)
                        .ok_or_else(|| format!("missing relative anchor {below:#x}"))?
                }
                if ch == -2 {
                    a.h = 48.;
                    if let Some(pic) = &self.obj(child)?.picture {
                        a.h = (pic.height as f32 / scale).min(h * 0.25);
                        a.w = (a.h * pic.width as f32 / pic.height as f32).min(w);
                        a.x += (w - a.w) / 2.;
                    }
                }
                if self.field(child, "layout_alignParentBottom")? != 0 {
                    a.y = area.y + h - a.h;
                }
                bottoms.insert(self.field(child, "id")?, a.y + a.h);
            }
            if scrollable {
                if horizontal {
                    a.x -= scroll
                } else {
                    a.y -= scroll
                }
            }
            self.layout(child, a, depth + 1)?;
        }
        if scrollable {
            let mut extent = 0f32;
            for (_, hit) in self.ui.hits.get_mut(hit_start..).ok_or(BAD)? {
                extent = extent.max(
                    scroll
                        + if horizontal {
                            hit.x + hit.w - area.x - w
                        } else {
                            hit.y + hit.h - area.y - h
                        },
                );
                let right = (hit.x + hit.w).min(area.x + w);
                let bottom = (hit.y + hit.h).min(area.y + h);
                hit.x = hit.x.max(area.x);
                hit.y = hit.y.max(area.y);
                hit.w = (right - hit.x).max(0.);
                hit.h = (bottom - hit.y).max(0.);
            }
            self.set(id, "extent", bits(extent))?;
            self.draw(Draw::Pop)?;
        }
        Ok(())
    }
    fn paint_view(&mut self, id: i64, area: Area) -> Result<()> {
        let Area { x, y, w, h } = area;
        let mut dark = self.ui.screen.dark;
        let mut ancestor = id;
        for _ in 0..48 {
            if ancestor == 0 {
                break;
            }
            if let Some(&v) = self.obj(ancestor)?.fields.get("background")
                && v as u32 >> 24 > 127
            {
                let c = v as u32;
                dark = ((c >> 16 & 255) * 3 + (c >> 8 & 255) * 6 + (c & 255)) < 1280;
                break;
            }
            ancestor = self.field(ancestor, "parent")?;
        }
        let button = self.field(id, "button")? != 0;
        let edit = self.field(id, "edit")? != 0;
        let bg = self.obj(id)?.fields.get("background").copied();
        if button || edit || bg.is_some() {
            let inset = if button || edit { 3. } else { 0. };
            self.draw(Draw::Rect {
                x: x + inset,
                y: y + inset,
                w: w - 2. * inset,
                h: h - 2. * inset,
                radius: 2. * inset,
                color: bg.map_or(if dark { 0xff343842 } else { 0xffe1e7f0 }, |v| v as u32),
            })?
        }
        if self.field(id, "progressBar")? != 0 {
            let ratio = self.field(id, "progress")? as f32 / self.field(id, "max")?.max(1) as f32;
            self.draw(Draw::Rect {
                x,
                y: y + h / 2.,
                w: w * ratio,
                h: 4.,
                radius: 2.,
                color: 0xff3388cc,
            })?
        }
        if let Some(picture) = self.obj(id)?.picture.clone() {
            self.draw(Draw::Picture {
                x,
                y,
                w,
                h,
                picture,
            })?
        }
        let mut text = self.obj(id)?.text.clone();
        if text.is_empty() && self.field(id, "hint")? != 0 {
            text = self.text_of(self.field(id, "hint")?)?
        }
        if self.field(id, "toggle")? != 0 {
            text.insert_str(
                0,
                if self.field(id, "checked")? != 0 {
                    "[x] "
                } else {
                    "[ ] "
                },
            )
        }
        if !text.is_empty() {
            let size = match self.field(id, "textSize")? {
                0 => 16.,
                v => v as f32 / self.ui.screen.density,
            };
            let centered = button || self.field(id, "layout_centerHorizontal")? != 0;
            let bold = button || self.field(id, "textStyle")? & 1 != 0;
            let color = self
                .obj(id)?
                .fields
                .get("textColor")
                .copied()
                .map_or(if dark { 0xfffafafa } else { 0xff151618 }, |v| v as u32);
            let available = (w - 12.).max(1.);
            let font = self.ui.measure.as_ref().ok_or(BAD)?;
            let width = font.width(&text, size, bold);
            let mut lines = vec![];
            if width > available && text.len() < 4096 && !centered && self.field(id, "toggle")? == 0
            {
                let mut line = String::new();
                for word in text.split_whitespace() {
                    let next = if line.is_empty() {
                        word.into()
                    } else {
                        format!("{line} {word}")
                    };
                    if !line.is_empty() && font.width(&next, size, bold) > available {
                        lines.push(line);
                        line = word.into()
                    } else {
                        line = next
                    }
                    if lines.len() >= 64 {
                        break;
                    }
                }
                lines.push(line)
            } else {
                lines.push(text)
            }
            let line_height = (h / lines.len() as f32).min(size * 1.25);
            let mut baseline = y + (h - line_height * lines.len() as f32) / 2. + line_height * 0.8;
            for text in lines {
                let width = self
                    .ui
                    .measure
                    .as_ref()
                    .ok_or(BAD)?
                    .width(&text, size, bold);
                let size = (size
                    * if width > available {
                        available / width
                    } else {
                        1.
                    })
                .min(line_height);
                self.draw(Draw::Text {
                    x: x + if centered {
                        ((w - width.min(available)) / 2.).max(0.)
                    } else {
                        6.
                    },
                    baseline,
                    size,
                    bold,
                    color,
                    text,
                })?;
                baseline += line_height
            }
        }
        if self.field(id, "custom")? != 0 {
            self.ui.clips = 0;
            self.ui.origin = area;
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
}
impl Vm {
    pub(super) fn bind(&mut self, id: i64, data: i64) -> Result<()> {
        self.set(id, "items", data)?;
        let len = self.obj(data)?.data.len();
        if len > 1024 {
            return Err("adapter limit".into());
        }
        self.edit(id)?.data.clear();
        let spinner = self.obj(id)?.class.ends_with("Spinner;");
        if spinner {
            self.set(id, "selected", if len == 0 { -1 } else { 0 })?;
            self.edit(id)?.text.clear();
            if len > 0 {
                self.select(id, 0)?
            }
        } else {
            for i in 0..len {
                let item = get(&self.obj(data)?.data, i)?;
                let text = self.text_of(item)?;
                self.charge(text.len())?;
                let row = self.alloc("Landroid/widget/TextView;")?;
                self.view_init(row, "Landroid/widget/TextView;")?;
                self.edit(row)?.text = text;
                self.set(row, "row", i as i64 + 1)?;
                self.add(id, row)?;
            }
        }
        self.ui.dirty = true;
        Ok(())
    }
    pub(super) fn select(&mut self, id: i64, i: usize) -> Result<()> {
        let data = self.field(id, "items")?;
        let item = get(&self.obj(data)?.data, i)?;
        let text = self.text_of(item)?;
        self.charge(text.len())?;
        self.edit(id)?.text = text;
        self.set(id, "selected", i as i64)?;
        self.ui.dirty = true;
        let l = self.field(id, "itemSelected")?;
        if l != 0 {
            self.callback(
                l,
                "onItemSelected",
                "(Landroid/widget/AdapterView;Landroid/view/View;IJ)V",
                &[id, id, i as i64, i as i64, 0],
            )?;
        }
        Ok(())
    }
}
