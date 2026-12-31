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
/// A number that may be written with or without a point.
fn real(v: &Value) -> i64 {
    if v.0 == 4 {
        v.1 as i64
    } else {
        bits(v.1 as i32 as f32)
    }
}

impl Vm {
    pub(super) fn themed<'a>(&'a self, value: &'a Value) -> Result<&'a Value> {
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
            let mut attrs = tag.attrs;
            self.styled(&mut attrs);
            for (k, value) in attrs {
                if k == "entries" {
                    let data = self.entries(value.1)?;
                    self.bind(id, data)?;
                    continue;
                }
                if self.place_attribute(id, &k, &value)? {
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
                    // Shown, unseen and gone have other numbers in a layout than in a program.
                    "visibility" => self.set(id, &k, (v.1 as i64 & 3) * 4)?,
                    "layout_weight" => self.set(id, &k, real(&v))?,
                    "orientation" | "checked" => self.set(id, &k, v.1 as i64)?,
                    "textColor" | "background" if (28..=31).contains(&v.0) => {
                        self.set(id, &k, v.1 as i64)?
                    }
                    "textColor" if v.0 == 3 => {
                        if let Some(color) = self.usual_color(&v.2) {
                            self.set(id, &k, color)?
                        }
                    }
                    "src" if v.0 == 3 => self.image(id, &v.2)?,
                    "background" if v.0 == 3 => self.backdrop(id, &v.2)?,
                    // Nothing at all.
                    "background" if v.0 <= 1 => self.set(id, &k, 0)?,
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
    /// Attributes that only say where a view goes and how its content is set.
    fn place_attribute(&mut self, id: i64, k: &str, value: &Value) -> Result<bool> {
        if let Some(keys) = layout::spread(k) {
            if let Ok(size) = self
                .themed(value)
                .and_then(|v| dim(v, self.ui.screen.density))
            {
                for key in keys {
                    self.set(id, &key, size)?;
                }
            }
            return Ok(true);
        }
        match k {
            "minWidth" | "minHeight" => {
                let size = self
                    .themed(value)
                    .and_then(|v| dim(v, self.ui.screen.density));
                // A list's height comes from Android itself.
                self.set(id, k, size.unwrap_or(0))?;
            }
            "gravity" | "layout_gravity" | "scaleType" | "adjustViewBounds" | "singleLine"
            | "maxLines" | "layout_span" | "fillViewport" | "textStyle" => {
                if let Ok(v) = self.themed(value) {
                    let v = v.1 as i32 as i64;
                    self.set(id, k, v)?;
                }
            }
            "weightSum" => {
                let sum = real(self.themed(value)?);
                self.set(id, k, sum)?;
            }
            "stretchColumns" => {
                let text = if value.0 == 3 {
                    value.2.clone()
                } else {
                    value.1.to_string()
                };
                let text = self.string(&text)?;
                self.set(id, k, text)?;
            }
            "textAppearance" => self.appearance(id, value)?,
            "layout_below" | "layout_above" | "layout_centerInParent" => {
                self.set(id, k, value.1 as i32 as i64)?;
            }
            _ if k.starts_with("layout_align")
                || k.starts_with("layout_to")
                || k.starts_with("layout_center") =>
            {
                self.set(id, k, value.1 as i32 as i64)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Adds what a view's style says and the view itself does not.
    fn styled(&self, attrs: &mut BTreeMap<String, Value>) {
        const NAMES: [(usize, &str); 20] = [
            (0x0101_0095, "textSize"),
            (0x0101_0097, "textStyle"),
            (0x0101_0098, "textColor"),
            (0x0101_00af, "gravity"),
            (0x0101_00b3, "layout_gravity"),
            (0x0101_00d4, "background"),
            (0x0101_00d5, "padding"),
            (0x0101_00d6, "paddingLeft"),
            (0x0101_00d7, "paddingTop"),
            (0x0101_00d8, "paddingRight"),
            (0x0101_00d9, "paddingBottom"),
            (0x0101_00f4, "layout_width"),
            (0x0101_00f5, "layout_height"),
            (0x0101_00f6, "layout_margin"),
            (0x0101_00f7, "layout_marginLeft"),
            (0x0101_00f8, "layout_marginTop"),
            (0x0101_00f9, "layout_marginRight"),
            (0x0101_00fa, "layout_marginBottom"),
            (0x0101_0181, "layout_weight"),
            (0x0101_0034, "textAppearance"),
        ];
        let Some(style) = attrs.get("style").filter(|v| v.0 == 1) else {
            return;
        };
        let mut style = style.1;
        for _ in 0..16 {
            let Some((_, parent, bag)) = self.apk.res.bags.get(&style) else {
                break;
            };
            for (key, name) in NAMES {
                if let Some(v) = bag.get(&key)
                    && !attrs.contains_key(name)
                {
                    attrs.insert(name.into(), v.clone());
                }
            }
            style = *parent;
        }
    }

    /// The size, weight and colour that a named look gives to text.
    fn appearance(&mut self, id: i64, value: &Value) -> Result<()> {
        let mut style = value.1;
        let mut own = None;
        if value.0 == 2 {
            // Large, medium and small are Android's own.
            own = match value.1 {
                0x0101_0040 => Some(22.),
                0x0101_0041 => Some(18.),
                0x0101_0042 => Some(14.),
                _ => None,
            };
            let mut theme = self.field(self.ui.activity, "theme")? as usize;
            style = 0;
            for _ in 0..16 {
                let Some((_, parent, bag)) = self.apk.res.bags.get(&theme) else {
                    break;
                };
                if let Some(v) = bag.get(&value.1) {
                    style = v.1;
                    break;
                }
                theme = *parent;
            }
        }
        let density = self.ui.screen.density;
        for _ in 0..16 {
            own = own.or(match style {
                0x0103_0042 | 0x0103_0043 => Some(22.),
                0x0103_0044 | 0x0103_0045 => Some(18.),
                0x0103_0046 | 0x0103_0047 => Some(14.),
                _ => None,
            });
            let Some((_, parent, bag)) = self.apk.res.bags.get(&style) else {
                break;
            };
            let parent = *parent;
            let size = bag
                .get(&0x0101_0095)
                .and_then(|v| dim(self.themed(v).ok()?, density).ok());
            let weight = bag.get(&0x0101_0097).map(|v| v.1 as i64);
            let color = bag
                .get(&0x0101_0098)
                .and_then(|v| self.themed(v).ok())
                .filter(|v| (28..=31).contains(&v.0))
                .map(|v| v.1 as i64);
            for (key, v) in [
                ("textSize", size),
                ("textStyle", weight),
                ("textColor", color),
            ] {
                if let Some(v) = v
                    && !self.has(id, key)?
                {
                    self.set(id, key, v)?;
                }
            }
            style = parent;
        }
        if let Some(size) = own
            && !self.has(id, "textSize")?
        {
            self.set(id, "textSize", (size * density) as i64)?;
        }
        Ok(())
    }

    /// The colour that a list of colours has when nothing special is the case.
    fn usual_color(&self, name: &str) -> Option<i64> {
        let tags = xml(self.apk.files.get(name)?).ok()?;
        let item = tags
            .iter()
            .rfind(|t| t.name == "item" && t.attrs.contains_key("color"))?;
        let v = self.themed(item.attrs.get("color")?).ok()?;
        (28..=31).contains(&v.0).then_some(v.1 as i64)
    }

    /// A picture or a shape behind a view.
    pub(super) fn backdrop(&mut self, id: i64, name: &str) -> Result<()> {
        let back = self.alloc("Landroid/graphics/drawable/Drawable;")?;
        self.image(back, name)?;
        self.set(id, "backgroundPicture", 0)?;
        if self.obj(back)?.picture.is_some() {
            self.set(id, "backgroundPicture", back)?;
            return Ok(());
        }
        let shape: Vec<_> = self
            .obj(back)?
            .fields
            .iter()
            .map(|(k, v)| (k.clone(), *v))
            .collect();
        for (key, v) in shape {
            // A shape brings room for the content, unless the view has its own.
            if !key.starts_with("padding") || !self.has(id, &key)? {
                self.set(id, &key, v)?;
            }
        }
        Ok(())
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
                    let color = v.1 as i64;
                    let density = self.ui.screen.density;
                    let mut more = vec![];
                    for tag in &tags {
                        for (key, v) in &tag.attrs {
                            let size = || dim(self.themed(v).ok()?, density).ok();
                            let key = match (tag.name.as_str(), key.as_str()) {
                                ("corners", "radius") => "corner",
                                ("padding", "left") => "paddingLeft",
                                ("padding", "top") => "paddingTop",
                                ("padding", "right") => "paddingRight",
                                ("padding", "bottom") => "paddingBottom",
                                _ => continue,
                            };
                            more.extend(size().map(|size| (key, size)));
                        }
                    }
                    for (key, size) in more {
                        self.set(id, key, size)?;
                    }
                    return self.set(id, "background", color);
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
                if c.ends_with("TableLayout;") || c.ends_with("RadioGroup;") {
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
            "Landroid/widget/ListView;" | "Landroid/widget/Spinner;" => (),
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
