// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
impl Vm {
    pub(in crate::vm) fn android(
        &mut self,
        c: &str,
        n: &str,
        s: &str,
        args: &[i64],
    ) -> Result<i64> {
        let id = args.first().copied().unwrap_or(0);
        let a = || get(args, 1);
        let b = || get(args, 2);
        let scale = self.ui.screen.density;
        match (c, n) {
            (_, "getSystemService") if s.starts_with("(Ljava/lang/String;") => {
                let service = self.text_of(a()?)?;
                if service == "layout_inflater" {
                    return self.alloc("Landroid/view/LayoutInflater;");
                }
                Err(format!("getSystemService({service}) is not supported"))
            }
            ("Landroid/content/res/Resources;", "getIdentifier") => {
                let name = self.text_of(a()?)?;
                let kind = self.text_of(b()?)?;
                let key = if name.contains('/') {
                    name
                } else {
                    format!("{kind}/{name}")
                };
                let pkg = self.text_of(get(args, 3)?)?;
                if pkg == "android" {
                    return Err(format!("system resource android:{key} is not supported"));
                }
                Ok(self.apk.res.named.get(&key).copied().unwrap_or(0))
            }
            ("Landroid/content/res/Resources;", "getDrawable") => {
                let v = self.alloc("Landroid/graphics/drawable/Drawable;")?;
                self.image(v, &self.resource_text(a()?)?)?;
                Ok(v)
            }
            (
                "Landroid/graphics/drawable/Drawable;",
                "getIntrinsicWidth" | "getIntrinsicHeight",
            ) => {
                let p = self.obj(id)?.picture.as_ref().ok_or("missing drawable")?;
                Ok(if n == "getIntrinsicWidth" {
                    p.width
                } else {
                    p.height
                } as i64)
            }
            (_, "setImageDrawable" | "setBackgroundDrawable") => {
                let pic = if a()? == 0 {
                    None
                } else {
                    self.obj(a()?)?.picture.clone()
                };
                self.edit(id)?.picture = pic;
                self.ui.dirty = true;
                Ok(0)
            }

            (
                "Landroid/graphics/Path;"
                | "Landroid/graphics/Matrix;"
                | "Landroid/graphics/Bitmap;"
                | "Landroid/graphics/BitmapFactory;"
                | "Landroid/graphics/Rect;"
                | "Landroid/graphics/RectF;",
                _,
            ) => self.geometry(c, n, s, args),
            (_, "setImageBitmap") => {
                let pic = self.obj(a()?)?.picture.clone();
                self.edit(id)?.picture = pic;
                self.ui.dirty = true;
                Ok(0)
            }
            ("Landroid/graphics/Paint;", "measureText") if args.len() == 2 => {
                let size = self.field(id, "textSize")?.max(1) as f32 / scale;
                Ok(bits(
                    self.ui
                        .measure
                        .as_ref()
                        .ok_or(BAD)?
                        .width(&self.text_of(a()?)?, size, false)
                        * scale,
                ))
            }
            ("Landroid/view/GestureDetector;", "<init>") => self
                .set(
                    id,
                    "listener",
                    if s.starts_with("(Landroid/content/Context;") {
                        b()?
                    } else {
                        a()?
                    },
                )
                .map(|_| 0),
            ("Landroid/view/GestureDetector;", "onTouchEvent") => {
                let event = a()?;
                let l = self.field(id, "listener")?;
                let method = match self.field(event, "action")? {
                    0 => "onDown",
                    1 => "onSingleTapUp",
                    _ => return Ok(0),
                };
                self.callback(l, method, "(Landroid/view/MotionEvent;)Z", &[event])
            }
            (
                "Landroid/view/GestureDetector$SimpleOnGestureListener;",
                "<init>" | "onDown" | "onSingleTapUp",
            ) => Ok(0),

            ("Landroid/app/Activity;", "getMenuInflater") => {
                self.alloc("Landroid/view/MenuInflater;")
            }
            ("Landroid/view/MenuInflater;", "inflate") => {
                let path = self.resource_text(a()?)?;
                let tags = xml(self.apk.files.get(&path).ok_or(BAD)?)?;
                for tag in tags {
                    if tag.name == "item" {
                        let title = self
                            .apk
                            .res
                            .resolve(tag.attrs.get("title").ok_or("missing menu title")?)?
                            .2
                            .clone();
                        let key = tag.attrs.get("id").map_or(0, |v| v.1 as i32 as i64);
                        let item = self.alloc("Landroid/view/MenuItem;")?;
                        self.charge(title.len() + 16)?;
                        self.edit(item)?.text = title;
                        self.set(item, "itemId", key)?;
                        self.edit(b()?)?.data.push(item);
                    }
                }
                Ok(0)
            }
            (
                "Landroid/app/AlertDialog$Builder;"
                | "Landroid/app/AlertDialog;"
                | "Landroid/app/Dialog;"
                | "Landroid/content/DialogInterface;",
                _,
            ) => self.dialog_method(id, c, n, s, args),
            ("Landroid/view/Menu;", "add") => {
                let item = self.alloc("Landroid/view/MenuItem;")?;
                let key = if args.len() == 5 { b()? } else { 0 };
                let title = *args.last().ok_or(BAD)?;
                let text = if s.contains("CharSequence") {
                    self.text_of(title)?
                } else {
                    self.resource_text(title)?
                };
                self.charge(text.len() + 16)?;
                self.edit(item)?.text = text;
                self.set(item, "itemId", key)?;
                self.edit(id)?.data.push(item);
                Ok(item)
            }
            ("Landroid/view/MenuItem;", "getItemId") => self.field(id, "itemId"),
            ("Landroid/view/MenuItem;", "getTitle") => self.string(&self.text_of(id)?),
            ("Landroid/app/Activity;", "onCreateOptionsMenu" | "onOptionsItemSelected") => Ok(0),
            ("Landroid/widget/SeekBar;", "setOnSeekBarChangeListener") => {
                self.set(id, "seekListener", a()?).map(|_| 0)
            }
            ("Landroid/widget/RadioGroup;", "getCheckedRadioButtonId") => self.field(id, "radio"),

            ("Landroid/widget/ArrayAdapter;", "setDropDownViewResource") => {
                self.set(id, "dropdown", a()?).map(|_| 0)
            }
            ("Landroid/view/LayoutInflater;", "getFactory" | "getFactory2") => {
                self.field(id, "factory")
            }
            ("Landroid/widget/ArrayAdapter;", "<init>")
                if s.ends_with("Ljava/util/List;)V") || s.ends_with("[Ljava/lang/Object;)V") =>
            {
                self.set(id, "items", *args.last().ok_or(BAD)?).map(|_| 0)
            }
            (_, "setAdapter") => {
                let adapter = a()?;
                self.set(id, "adapter", adapter)?;
                self.set(adapter, "owner", id)?;
                self.bind(id, self.field(adapter, "items")?)?;
                Ok(0)
            }
            ("Landroid/widget/ArrayAdapter;", "notifyDataSetChanged") => {
                self.bind(self.field(id, "owner")?, self.field(id, "items")?)?;
                Ok(0)
            }
            (_, "setOnItemClickListener" | "setOnItemSelectedListener") => self
                .set(
                    id,
                    if n == "setOnItemClickListener" {
                        "itemClick"
                    } else {
                        "itemSelected"
                    },
                    a()?,
                )
                .map(|_| 0),
            (_, "getSelectedItemPosition") => {
                Ok(self.obj(id)?.fields.get("selected").copied().unwrap_or(-1))
            }
            (_, "getSelectedItem") => {
                let data = self.field(id, "items")?;
                if data == 0 {
                    Ok(0)
                } else {
                    get(&self.obj(data)?.data, self.field(id, "selected")? as usize)
                }
            }
            (_, "setSelection") if self.obj(id)?.class.ends_with("Spinner;") => {
                self.select(id, a()? as usize)?;
                Ok(0)
            }
            ("Landroid/view/Window;", "getCallback") => Ok(self
                .obj(id)?
                .fields
                .get("callback")
                .copied()
                .unwrap_or(self.ui.activity)),
            ("Landroid/view/Window;", "setCallback") => self.set(id, "callback", a()?).map(|_| 0),
            (_, "obtainStyledAttributes") if s.starts_with("([I)") => {
                let attrs = self.alloc("Landroid/util/AttributeSet;")?;
                let keys = a()?;
                let count = self.obj(keys)?.data.len();
                if count > 4096 {
                    return Err("style limit".into());
                }
                for i in 0..count {
                    let key = get(&self.obj(keys)?.data, i)? as u32;
                    let mut theme = self.field(self.ui.activity, "theme")? as usize;
                    for _ in 0..16 {
                        let Some((_, parent, bag)) = self.apk.res.bags.get(&theme) else {
                            break;
                        };
                        if let Some(v) = bag.get(&(key as usize)).cloned() {
                            let value = if v.0 == 3 {
                                self.string(&v.2)?
                            } else {
                                v.1 as i64
                            };
                            self.set(attrs, &format!("type{key}"), v.0 as i64)?;
                            self.set(attrs, &key.to_string(), value)?;
                            break;
                        }
                        theme = *parent;
                    }
                }
                let array = self.alloc("Landroid/content/res/TypedArray;")?;
                self.set(array, "attrs", attrs)?;
                self.set(array, "keys", keys)?;
                Ok(array)
            }
            (_, "obtainStyledAttributes") if s.starts_with("(Landroid/util/AttributeSet;[I") => {
                let v = self.alloc("Landroid/content/res/TypedArray;")?;
                self.set(v, "attrs", a()?)?;
                self.set(v, "keys", b()?)?;
                Ok(v)
            }
            ("Landroid/content/res/TypedArray;", "recycle") => Ok(0),
            (
                "Landroid/content/res/TypedArray;",
                "getColor"
                | "getDrawable"
                | "getString"
                | "getBoolean"
                | "getInt"
                | "getDimension"
                | "getDimensionPixelSize"
                | "getResourceId"
                | "getFloat"
                | "hasValue",
            ) => {
                let attrs = self.field(id, "attrs")?;
                let key = get(&self.obj(self.field(id, "keys")?)?.data, a()? as usize)? as u32;
                let kind = if attrs == 0 {
                    0
                } else {
                    self.field(attrs, &format!("type{key}"))?
                };
                if n == "hasValue" {
                    return Ok((kind != 0) as i64);
                }
                if kind == 0 {
                    return Ok(args.get(2).copied().unwrap_or(0));
                }
                let val = self.field(attrs, &key.to_string())?;
                if n == "getResourceId" || kind == 3 {
                    return Ok(val);
                }
                let v = self
                    .apk
                    .res
                    .resolve(&Value(kind as u8, val as usize, String::new()))?
                    .clone();
                match n {
                    "getDrawable" => {
                        let obj = self.alloc("Landroid/graphics/drawable/Drawable;")?;
                        self.image(obj, &v.2)?;
                        Ok(obj)
                    }
                    "getString" => self.string(&v.2),
                    "getDimension" => Ok(bits(views::dim(&v, scale)? as f32)),
                    "getDimensionPixelSize" => views::dim(&v, scale),
                    _ => Ok(v.1 as i32 as i64),
                }
            }

            (
                "Landroid/view/animation/DecelerateInterpolator;"
                | "Landroid/view/animation/AccelerateInterpolator;",
                "<init>",
            ) => self
                .set(id, "factor", args.get(1).copied().unwrap_or(bits(1.)))
                .map(|_| 0),
            (
                "Landroid/view/animation/DecelerateInterpolator;"
                | "Landroid/view/animation/AccelerateInterpolator;",
                "getInterpolation",
            ) => {
                let v = float(a()?);
                let exp = 2. * float(self.field(id, "factor")?);
                Ok(bits(if c.contains("Decelerate") {
                    1. - (1. - v).powf(exp)
                } else {
                    v.powf(exp)
                }))
            }
            ("Landroid/app/Activity;", "setTheme") => {
                let mut key = a()? as u32 as usize;
                self.set(id, "theme", key as i64)?;
                for _ in 0..16 {
                    if key == 0 || key >> 24 == 1 {
                        break;
                    }
                    let (_, parent, bag) = self
                        .apk
                        .res
                        .bags
                        .get(&key)
                        .ok_or_else(|| format!("missing style {key:#x}"))?;
                    if let Some(value) = bag.get(&0x01010031) {
                        let color = self.apk.res.resolve(value)?;
                        if (28..=31).contains(&color.0) {
                            self.set(id, "background", color.1 as i64)?;
                        }
                        break;
                    }
                    key = *parent;
                }
                Ok(0)
            }

            ("Landroid/app/Activity;", "getWindow") => {
                let mut v = self.field(id, "window")?;
                if v == 0 {
                    v = self.alloc("Landroid/view/Window;")?;
                    self.set(id, "window", v)?
                }
                Ok(v)
            }
            ("Landroid/view/Window;", "setFlags" | "addFlags" | "clearFlags") => {
                let old = self.field(id, "flags")?;
                let mask = if n == "setFlags" { b()? } else { a()? };
                self.set(
                    id,
                    "flags",
                    (old & !mask) | if n == "clearFlags" { 0 } else { a()? & mask },
                )?;
                Ok(0)
            }
            ("Landroid/content/res/Resources;", "getConfiguration") => {
                let v = self.alloc("Landroid/content/res/Configuration;")?;
                let screen = self.ui.screen;
                for (key, value) in [
                    (
                        "orientation",
                        if screen.width > screen.height { 2 } else { 1 },
                    ),
                    ("uiMode", if screen.dark { 33 } else { 17 }),
                    ("screenWidthDp", screen.width as i64),
                    ("screenHeightDp", screen.height as i64),
                ] {
                    self.set(
                        v,
                        &format!("Landroid/content/res/Configuration;.{key}:I"),
                        value,
                    )?;
                }
                Ok(v)
            }
            ("Landroid/app/Activity;", "requestWindowFeature") if a()? == 1 => {
                self.ui.title.clear();
                Ok(1)
            }
            (
                "Landroid/app/Activity;" | "Landroid/app/Application;",
                "<init>" | "onCreate" | "onStart" | "onResume" | "onPause" | "onStop" | "onDestroy",
            ) => Ok(0),
            ("Landroid/app/Activity;", "finish" | "onBackPressed") => self.finish(),
            ("Landroid/app/Activity;", "setContentView") => {
                let root = if s.starts_with("(I") {
                    self.inflate(a()?)?
                } else {
                    a()?
                };
                self.ui.root = root;
                self.ui.dirty = true;
                Ok(0)
            }
            ("Landroid/app/Activity;", "getIntent") => {
                let mut v = self.field(id, "intent")?;
                if v == 0 {
                    v = self.alloc("Landroid/content/Intent;")?;
                    self.set(id, "intent", v)?
                }
                Ok(v)
            }
            ("Landroid/app/Activity;", "setTitle") => {
                self.ui.title = if s.starts_with("(I") {
                    self.resource_text(a()?)?
                } else {
                    self.text_of(a()?)?
                };
                Ok(0)
            }
            ("Landroid/app/Activity;", "getTitle") => self.string(&self.ui.title.clone()),
            ("Landroid/content/Intent;", "<init>")
                if s == "()V" || s.ends_with("Ljava/lang/Class;)V") =>
            {
                if args.len() > 2 {
                    self.set(id, "target", b()?)?
                }
                Ok(0)
            }
            ("Landroid/content/Intent;", "getAction" | "getData") => self.field(id, n),
            (
                "Landroid/os/Bundle;" | "Landroid/content/Intent;",
                "putString" | "putInt" | "putExtra" | "getString" | "getInt" | "getStringExtra"
                | "getIntExtra",
            ) => {
                let key = format!("extra:{}", self.text_of(a()?)?);
                if n.starts_with("put") {
                    self.set(id, &key, b()?)?;
                    Ok(id)
                } else {
                    Ok(self
                        .obj(id)?
                        .fields
                        .get(&key)
                        .copied()
                        .unwrap_or(args.get(2).copied().unwrap_or(0)))
                }
            }
            (_, "startActivity") => {
                let v = a()?;
                let ty = self.text_of(self.field(v, "target")?)?;
                self.launch(&ty, v)?;
                Ok(0)
            }
            (_, "getApplicationContext" | "getApplication") => Ok(self.ui.application),
            (_, "getContext") => Ok(self.ui.activity),
            (_, "getPackageName") => self.string(&self.apk.info.package.clone()),
            (_, "getResources") => self.alloc("Landroid/content/res/Resources;"),
            (_, "getString" | "getText") if s.starts_with("(I") && args.len() == 2 => {
                self.string(&self.resource_text(a()?)?)
            }
            ("Landroid/content/res/Resources;", "getColor") => {
                Ok(self.resource(a()?)?.1 as i32 as i64)
            }
            ("Landroid/content/res/Resources;", "getDisplayMetrics") => {
                let v = self.alloc("Landroid/util/DisplayMetrics;")?;
                for (k, x) in [
                    ("density:F", bits(scale)),
                    ("scaledDensity:F", bits(scale)),
                    ("widthPixels:I", (self.ui.screen.width * scale) as i64),
                    ("heightPixels:I", (self.ui.screen.height * scale) as i64),
                ] {
                    self.set(v, &format!("Landroid/util/DisplayMetrics;.{k}"), x)?
                }
                Ok(v)
            }
            (_, "getLayoutInflater") | ("Landroid/view/LayoutInflater;", "from") => {
                self.alloc("Landroid/view/LayoutInflater;")
            }
            ("Landroid/view/LayoutInflater;", "inflate") => {
                let v = self.inflate(a()?)?;
                if b()? != 0 && args.get(3) != Some(&0) {
                    self.add(b()?, v)?;
                    Ok(b()?)
                } else {
                    Ok(v)
                }
            }
            (_, "findViewById") => self.find(
                if id == self.ui.activity {
                    self.ui.root
                } else {
                    id
                },
                a()?,
            ),
            (
                "Landroid/os/Handler;"
                | "Landroid/os/Bundle;"
                | "Landroid/graphics/Paint;"
                | "Ljava/util/Timer;"
                | "Ljava/util/TimerTask;",
                "<init>",
            ) => Ok(0),
            ("Landroid/os/Looper;", "getMainLooper" | "myLooper") => {
                if let Some(&v) = self.statics.get("looper") {
                    return Ok(v);
                }
                let v = self.alloc(c)?;
                self.statics.insert("looper".into(), v);
                Ok(v)
            }
            ("Landroid/os/SystemClock;", "elapsedRealtime" | "uptimeMillis") => Ok(self.now),
            (_, "post" | "postDelayed" | "runOnUiThread") => {
                self.schedule(a()?, args.get(2).copied().unwrap_or(0), 0)?;
                Ok(1)
            }
            (_, "removeCallbacks") => {
                let task = a()?;
                self.ui.queue.retain(|_, v| v.0 != task);
                Ok(0)
            }
            ("Ljava/lang/Thread;", "<init>") => {
                if args.len() > 1 {
                    self.set(id, "task", a()?)?
                }
                Ok(0)
            }
            ("Ljava/lang/Thread;", "start") => {
                let task = self.field(id, "task")?;
                self.schedule(if task == 0 { id } else { task }, 0, 0)?;
                Ok(0)
            }
            ("Ljava/util/Timer;", "schedule" | "scheduleAtFixedRate") => {
                self.schedule(a()?, b()?, args.get(4).copied().unwrap_or(0).max(0))?;
                self.set(a()?, "timer", id)?;
                Ok(0)
            }
            ("Landroid/os/CountDownTimer;", "<init>") => {
                self.set(id, "duration", a()?)?;
                self.set(id, "interval", get(args, 3)?.max(1))?;
                Ok(0)
            }
            ("Landroid/os/CountDownTimer;", "start") => {
                self.set(
                    id,
                    "end",
                    self.now.saturating_add(self.field(id, "duration")?),
                )?;
                self.schedule(id, 0, -self.field(id, "interval")?)?;
                Ok(id)
            }
            (
                "Landroid/os/CountDownTimer;" | "Ljava/util/TimerTask;" | "Ljava/util/Timer;",
                "cancel",
            ) => {
                let heap = &self.heap;
                self.ui.queue.retain(|_, v| {
                    v.0 != id
                        && heap.get(v.0 as usize).and_then(|o| o.fields.get("timer")) != Some(&id)
                });
                Ok(1)
            }
            ("Landroid/widget/Toast;", "makeText") => {
                let text = if s.contains(";I") {
                    self.resource_text(a()?)?
                } else {
                    self.text_of(a()?)?
                };
                self.charge(text.len())?;
                let v = self.alloc(c)?;
                self.edit(v)?.text = text;
                Ok(v)
            }
            ("Landroid/widget/Toast;", "show") => {
                self.ui.toast = Some(self.text_of(id)?);
                Ok(0)
            }
            (_, "getSharedPreferences" | "getPreferences" | "getDefaultSharedPreferences") => {
                let key = if n == "getSharedPreferences" {
                    self.text_of(a()?)?
                } else {
                    "default".into()
                };
                self.charge(key.len())?;
                let v = self.alloc("Landroid/content/SharedPreferences;")?;
                self.edit(v)?.text = key;
                Ok(v)
            }
            (
                "Landroid/content/SharedPreferences;"
                | "Landroid/content/SharedPreferences$Editor;",
                _,
            ) => self.preference(id, c, n, s, args),
            (_, "openFileInput" | "openFileOutput") => {
                let key = self.text_of(a()?)?;
                self.charge(key.len() * 2 + 128)?;
                let v = if n == "openFileInput" {
                    if !self.ui.store.files.contains_key(&key) {
                        return {
                            self.exception = self.alloc("Ljava/io/FileNotFoundException;")?;
                            Err("FileNotFoundException".into())
                        };
                    }
                    self.alloc("Ljava/io/FileInputStream;")?
                } else {
                    if b()? & 32768 == 0 {
                        self.ui.store.files.insert(key.clone(), vec![]);
                    }
                    self.alloc("Ljava/io/FileOutputStream;")?
                };
                self.edit(v)?.text = key;
                Ok(v)
            }
            ("Ljava/io/FileInputStream;" | "Ljava/io/FileOutputStream;", _) => {
                let key = self.text_of(id)?;
                match n {
                    "write" => {
                        let data = if s == "(I)V" {
                            vec![a()? as u8]
                        } else if s == "([B)V" {
                            self.obj(a()?)?.data.iter().map(|&v| v as u8).collect()
                        } else {
                            return missing(c, n, s);
                        };
                        self.charge(data.len() * 2)?;
                        self.ui.store.files.entry(key).or_default().extend(data);
                        Ok(0)
                    }
                    "read" if s == "()I" => {
                        let i = self.field(id, "pos")?;
                        let x = self
                            .ui
                            .store
                            .files
                            .get(&key)
                            .and_then(|v| v.get(i as usize))
                            .map_or(-1, |b| *b as i64);
                        self.set(id, "pos", i.saturating_add(1))?;
                        Ok(x)
                    }
                    "close" | "flush" => Ok(0),
                    _ => missing(c, n, s),
                }
            }
            ("Landroid/util/Log;", "d" | "i" | "v" | "w" | "e") => Ok(0),
            ("Landroid/graphics/Color;", "rgb" | "argb") => {
                let mut val = if n == "rgb" { 255u32 } else { 0 };
                for v in args {
                    val = val << 8 | (*v as u32 & 255)
                }
                Ok(val as i32 as i64)
            }
            ("Landroid/graphics/Canvas;", _) => self.canvas(n, s, args),
            ("Landroid/view/MotionEvent;", "getX" | "getY" | "getAction" | "getActionMasked") => {
                self.field(
                    id,
                    match n {
                        "getX" => "x",
                        "getY" => "y",
                        _ => "action",
                    },
                )
            }
            (_, "<init>") if c.ends_with("LayoutParams;") => {
                self.set(id, "layout_width", a()?)?;
                self.set(id, "layout_height", b()?)?;
                Ok(0)
            }
            (_, "<init>")
                if c.starts_with("Landroid/widget/") || c.starts_with("Landroid/view/") =>
            {
                self.view_init(id, c)?;
                Ok(0)
            }
            (_, "addView") => {
                let child = a()?;
                if s.contains("LayoutParams;") {
                    self.params(child, b()?)?
                } else if s.ends_with(";II)V") {
                    self.set(child, "layout_width", b()?)?;
                    self.set(child, "layout_height", get(args, 3)?)?
                }
                self.add(id, child)?;
                Ok(0)
            }
            (_, "setLayoutParams") => {
                self.params(id, a()?)?;
                Ok(0)
            }
            (_, "removeAllViews") => {
                let children = std::mem::take(&mut self.edit(id)?.data);
                for v in children {
                    self.set(v, "parent", 0)?
                }
                self.ui.dirty = true;
                Ok(0)
            }
            (_, "getChildAt") => get(&self.obj(id)?.data, a()? as usize),
            (_, "getChildCount") => Ok(self.obj(id)?.data.len() as i64),
            (_, "setText" | "setHint") => {
                let v = a()?;
                let t = if v == 0 {
                    String::new()
                } else if s.starts_with("(I") {
                    self.resource_text(v)?
                } else {
                    self.text_of(v)?
                };
                self.charge(t.len())?;
                if n == "setText" {
                    self.edit(id)?.text = t
                } else {
                    let v = self.string(&t)?;
                    self.set(id, "hint", v)?
                }
                self.ui.dirty = true;
                Ok(0)
            }
            (_, "getText") => self.string(&self.text_of(id)?),
            (_, "setTextSize") => {
                let size = float(*args.last().ok_or(BAD)?);
                let px = if c == "Landroid/graphics/Paint;" || args.len() == 3 && a()? == 0 {
                    size
                } else {
                    size * scale
                };
                self.set(id, "textSize", px as i64)?;
                self.ui.dirty = true;
                Ok(0)
            }
            (_, "setImageResource") => {
                self.image(id, &self.resource_text(a()?)?)?;
                self.ui.dirty = true;
                Ok(0)
            }
            (_, "setChecked") => {
                self.checked(id, a()?)?;
                Ok(0)
            }
            (
                _,
                "setId"
                | "setOnClickListener"
                | "setOnTouchListener"
                | "setOnCheckedChangeListener"
                | "setOrientation"
                | "setBackgroundColor"
                | "setTextColor"
                | "setVisibility"
                | "setColor"
                | "setStrokeWidth"
                | "setProgress"
                | "setMax"
                | "setTag",
            ) => {
                let key = match n {
                    "setId" => "id",
                    "setOnClickListener" => "click",
                    "setOnTouchListener" => "touch",
                    "setOnCheckedChangeListener" => "change",
                    "setOrientation" => "orientation",
                    "setBackgroundColor" => "background",
                    "setTextColor" => "textColor",
                    "setVisibility" => "visibility",
                    "setColor" => "color",
                    "setStrokeWidth" => "stroke",
                    "setProgress" => "progress",
                    "setMax" => "max",
                    _ => "tag",
                };
                self.set(id, key, a()?)?;
                if c != "Landroid/graphics/Paint;" {
                    self.ui.dirty = true
                }
                Ok(0)
            }
            (
                _,
                "getId" | "getWidth" | "getHeight" | "getVisibility" | "isChecked" | "getProgress"
                | "getMax" | "getTag" | "getColor",
            ) => self.field(
                id,
                match n {
                    "getId" => "id",
                    "getWidth" => "width",
                    "getHeight" => "height",
                    "getVisibility" => "visibility",
                    "isChecked" => "checked",
                    "getProgress" => "progress",
                    "getMax" => "max",
                    "getColor" => "color",
                    _ => "tag",
                },
            ),
            (_, "invalidate" | "postInvalidate" | "requestLayout") => {
                self.ui.dirty = true;
                Ok(0)
            }
            ("Landroid/view/View;", "onDraw" | "onTouchEvent") => Ok(0),
            _ => missing(c, n, s),
        }
    }
    fn params(&mut self, id: i64, p: i64) -> Result<()> {
        for key in ["layout_width", "layout_height"] {
            self.set(id, key, self.field(p, key)?)?
        }
        Ok(())
    }
    fn preference(&mut self, id: i64, c: &str, n: &str, s: &str, args: &[i64]) -> Result<i64> {
        let group = self.text_of(id)?;
        match n {
            "edit" => {
                let v = self.alloc("Landroid/content/SharedPreferences$Editor;")?;
                self.charge(group.len())?;
                self.edit(v)?.text = group;
                Ok(v)
            }
            "apply" | "commit" => {
                for (k, v) in std::mem::take(&mut self.edit(id)?.fields) {
                    let (kind, key) = k.split_once(':').ok_or(BAD)?;
                    self.charge(key.len() + group.len() + 160)?;
                    let pair = (group.clone(), key.into());
                    if kind == "remove" {
                        self.ui.store.prefs.remove(&pair);
                    } else {
                        let stored = if kind == "putString" {
                            let t = self.text_of(v)?;
                            self.charge(t.len())?;
                            Stored::Text(t)
                        } else {
                            Stored::Num(v)
                        };
                        self.ui.store.prefs.insert(pair, stored);
                    }
                }
                Ok(1)
            }
            "putString" | "putInt" | "putBoolean" | "putLong" | "putFloat" | "remove" => {
                let key = self.text_of(get(args, 1)?)?;
                self.set(id, &format!("{n}:{key}"), args.get(2).copied().unwrap_or(0))?;
                Ok(id)
            }
            "getString" | "getInt" | "getBoolean" | "getLong" | "getFloat" | "contains" => {
                let key = self.text_of(get(args, 1)?)?;
                let v = self.ui.store.prefs.get(&(group, key)).cloned();
                if n == "contains" {
                    return Ok(v.is_some() as i64);
                }
                match v {
                    None => get(args, 2),
                    Some(Stored::Num(x)) => Ok(x),
                    Some(Stored::Text(t)) => self.string(&t),
                }
            }
            _ => missing(c, n, s),
        }
    }
    fn canvas(&mut self, n: &str, s: &str, args: &[i64]) -> Result<i64> {
        let area = self.ui.origin;
        let scale = self.ui.screen.density;
        let arg = |i| get(args, i);
        let f = |i| arg(i).map(|v| float(v) / scale);
        match n {
            "getWidth" => return Ok((area.w * scale) as i64),
            "getHeight" => return Ok((area.h * scale) as i64),
            "drawColor" => {
                self.draw(Draw::Rect {
                    x: area.x,
                    y: area.y,
                    w: area.w,
                    h: area.h,
                    radius: 0.,
                    color: arg(1)? as u32,
                })?;
                return Ok(0);
            }
            _ => (),
        }
        if n == "drawBitmap" && s.starts_with("(Landroid/graphics/Bitmap;FF") {
            let picture = self.obj(arg(1)?)?.picture.clone().ok_or("missing bitmap")?;
            self.draw(Draw::Picture {
                x: area.x + f(2)?,
                y: area.y + f(3)?,
                w: picture.width as f32 / scale,
                h: picture.height as f32 / scale,
                picture,
            })?;
            return Ok(0);
        }
        if !matches!(
            n,
            "drawPath" | "drawCircle" | "drawLine" | "drawRect" | "drawText"
        ) {
            return missing("android/graphics/Canvas", n, s);
        }
        let paint = *args.last().ok_or(BAD)?;
        let color = self
            .obj(paint)?
            .fields
            .get("color")
            .copied()
            .unwrap_or(0xff000000) as u32;
        let x = area.x + f(1)?;
        let y = area.y + f(2)?;
        let draw = match n {
            "drawPath" => {
                self.path(
                    arg(1)?,
                    (float(self.field(paint, "stroke")?) / scale).max(1.),
                    color,
                )?;
                return Ok(0);
            }
            "drawCircle" => Draw::Circle {
                x,
                y,
                radius: f(3)?,
                color,
            },
            "drawRect" if args.len() == 6 => Draw::Rect {
                x,
                y,
                w: f(3)? - f(1)?,
                h: f(4)? - f(2)?,
                radius: 0.,
                color,
            },
            "drawLine" => Draw::Line {
                x,
                y,
                x2: area.x + f(3)?,
                y2: area.y + f(4)?,
                width: (float(self.field(paint, "stroke")?) / scale).max(1.),
                color,
            },
            "drawText" if args.len() == 5 => Draw::Text {
                x: area.x + f(2)?,
                baseline: area.y + f(3)?,
                size: self.field(paint, "textSize")?.max(1) as f32 / scale,
                bold: false,
                color,
                text: self.text_of(arg(1)?)?,
            },
            _ => return missing("android/graphics/Canvas", n, s),
        };
        self.draw(draw)?;
        Ok(0)
    }
}
