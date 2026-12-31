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
            (_, "setOnFocusChangeListener") => self.set(id, "focusChange", a()?).map(|_| 0),
            (_, "setInputType") => self.set(id, "inputType", a()?).map(|_| 0),
            (_, "setGravity") => {
                self.ui.dirty = true;
                self.set(id, "gravity", a()?).map(|_| 0)
            }
            (_, "setPadding" | "setMargins") => {
                let prefix = if n == "setPadding" {
                    "padding"
                } else {
                    "layout_margin"
                };
                for (i, key) in ["Left", "Top", "Right", "Bottom"].iter().enumerate() {
                    self.set(id, &format!("{prefix}{key}"), get(args, i + 1)?)?;
                }
                self.ui.dirty = true;
                Ok(0)
            }
            (_, "setOnLongClickListener") => self.set(id, "longClick", a()?).map(|_| 0),
            ("Landroid/graphics/Paint;", "setShader") => {
                self.set(id, "shader", a()?).map(|_| args[1])
            }
            ("Landroid/graphics/Paint;", "setTextScaleX" | "setTextAlign") => {
                self.set(id, n, a()?).map(|_| 0)
            }
            ("Landroid/graphics/BitmapShader;" | "Landroid/graphics/LinearGradient;", "<init>") => {
                self.charge(8 * args.len())?;
                self.edit(id)?.data = args.get(1..).ok_or(BAD)?.to_vec();
                Ok(0)
            }
            (
                "Landroid/graphics/BitmapShader;" | "Landroid/graphics/LinearGradient;",
                "setLocalMatrix",
            ) => self.set(id, "matrix", a()?).map(|_| 0),
            ("Landroid/webkit/WebSettings;", "setJavaScriptEnabled") => {
                if a()? != 0 {
                    self.ui.toast = Some(
                        "WebSettings.setJavaScriptEnabled unavailable. Scripts stay off.".into(),
                    );
                }
                self.set(id, "scriptRequested", a()?).map(|_| 0)
            }
            ("Landroid/view/MenuItem;", "setIcon") if s.starts_with("(I") => {
                self.image(id, &self.resource_text(a()?)?)?;
                Ok(id)
            }
            ("Landroid/os/Handler;", "getLooper") => self.android(
                "Landroid/os/Looper;",
                "getMainLooper",
                "()Landroid/os/Looper;",
                &[],
            ),
            ("Landroid/webkit/WebView;", "<init>") => self.set(id, "view", 1).map(|_| 0),
            ("Landroid/webkit/WebViewClient;", "<init>") => Ok(0),
            ("Landroid/webkit/WebView;", "getSettings") => {
                let mut v = self.field(id, "settings")?;
                if v == 0 {
                    v = self.alloc("Landroid/webkit/WebSettings;")?;
                    self.set(id, "settings", v)?
                }
                Ok(v)
            }
            ("Landroid/webkit/WebView;", "setWebViewClient") => {
                self.set(id, "client", a()?).map(|_| 0)
            }
            (
                "Landroid/webkit/WebSettings;",
                "setDisplayZoomControls" | "setBuiltInZoomControls",
            ) => self.set(id, n, a()?).map(|_| 0),
            ("Landroid/webkit/WebView;", "canGoBack") => Ok((self.obj(id)?.data.len() > 1) as i64),
            ("Landroid/webkit/WebView;", "clearHistory") => {
                self.edit(id)?.data.clear();
                Ok(0)
            }
            ("Landroid/widget/ViewSwitcher;", "setDisplayedChild") => {
                self.ui.dirty = true;
                self.set(id, "displayed", a()?).map(|_| 0)
            }
            ("Landroid/app/Activity;", "getLastNonConfigurationInstance") => {
                self.field(id, "lastInstance")
            }
            ("Landroid/app/Activity;", "getFragmentManager")
            | (
                "Landroid/app/FragmentManager;"
                | "Landroid/app/FragmentTransaction;"
                | "Landroid/app/Fragment;",
                _,
            ) => self.fragments(c, n, s, args),
            (_, "getCurrentFocus") => Ok(self.ui.focus),
            (_, "focusSearch") => {
                let mut next = false;
                for &(view, ..) in &self.ui.hits {
                    if next && self.field(view, "edit")? != 0 {
                        return Ok(view);
                    }
                    if view == id {
                        next = true
                    }
                }
                Ok(0)
            }
            (_, "length") if self.is(id, "Landroid/widget/TextView;")? => {
                Ok(self.obj(id)?.text.encode_utf16().count() as i64)
            }
            (_, "removeTextChangedListener") => {
                self.set(id, "addTextChangedListener", 0).map(|_| 0)
            }
            (_, "setCompoundDrawablesWithIntrinsicBounds")
                if s.starts_with("(Landroid/graphics/drawable/Drawable;") =>
            {
                for i in 1..5 {
                    let drawable = get(args, i)?;
                    if drawable != 0 {
                        self.edit(id)?.picture = self.obj(drawable)?.picture.clone();
                        break;
                    }
                }
                self.ui.dirty = true;
                Ok(0)
            }
            ("Landroid/content/Intent;", "hasExtra" | "removeExtra") => {
                let key = format!("extra:{}", self.text_of(a()?)?);
                if n == "removeExtra" {
                    self.edit(id)?.fields.remove(&key);
                    Ok(0)
                } else {
                    Ok(self.obj(id)?.fields.contains_key(&key) as i64)
                }
            }
            ("Landroid/telephony/PhoneStateListener;", "<init>") => Ok(0),
            ("Landroid/telephony/TelephonyManager;", "listen") => {
                self.set(id, "listener", a()?)?;
                self.set(id, "events", b()?)?;
                Ok(0)
            }
            ("Landroid/content/res/Resources;", "openRawResource") => self.raw_text(a()?),
            ("Landroid/text/Html;", "fromHtml") => self.html(id),
            ("Landroid/text/method/LinkMovementMethod;", "getInstance") => self.alloc(c),
            (_, "setMovementMethod") => self.set(id, "movement", a()?).map(|_| 0),
            ("Landroid/text/SpannableStringBuilder;", "replace") => self.replace_text(id, args),
            (_, "setOnEditorActionListener" | "addTextChangedListener") => {
                self.set(id, n, a()?).map(|_| 0)
            }
            ("Landroid/app/Activity;", "getComponentName") => {
                let obj = self.alloc("Landroid/content/ComponentName;")?;
                self.set(obj, "activity", id)?;
                Ok(obj)
            }
            ("Landroid/content/pm/PackageManager;", "getActivityInfo") => {
                let activity = self.field(a()?, "activity")?;
                let obj = self.alloc("Landroid/content/pm/ActivityInfo;")?;
                let name = self.string(&self.obj(activity)?.class.clone())?;
                self.set(
                    obj,
                    "Landroid/content/pm/ActivityInfo;.name:Ljava/lang/String;",
                    name,
                )?;
                Ok(obj)
            }
            ("Landroid/app/Activity;", "getParentActivityIntent") => self.field(id, "parentIntent"),
            ("Landroid/view/MenuItem;", "getActionView") => {
                let view = self.field(id, "actionView")?;
                if view != 0 {
                    return Ok(view);
                }
                let v = self.alloc("Landroid/widget/SearchView;")?;
                self.view_init(v, "Landroid/widget/EditText;")?;
                self.set(id, "actionView", v)?;
                self.set(self.ui.activity, "searchItem", id)?;
                Ok(v)
            }
            ("Landroid/view/MenuItem;", "isActionViewExpanded") => {
                Ok((self.field(id, "actionView")? != 0
                    && self.field(id, "actionView")? == self.ui.focus) as i64)
            }
            ("Landroid/view/MenuItem;", "collapseActionView") => {
                self.ui.focus = 0;
                Ok(1)
            }
            ("Landroid/widget/SearchView;", "setQueryHint") => {
                self.set(id, "hint", a()?).map(|_| 0)
            }
            ("Landroid/widget/SearchView;", "setOnQueryTextListener") => {
                self.set(id, "query", a()?).map(|_| 0)
            }
            ("Landroid/widget/ArrayAdapter;", "getFilter") => {
                let v = self.alloc("Landroid/widget/Filter;")?;
                self.set(v, "adapter", id)?;
                Ok(v)
            }
            ("Landroid/widget/Filter;", "filter") => self.filter_list(id, a()?),
            _ if c.starts_with("Landroid/media/Audio") => self.audio(c, n, s, args),
            (_, "getPackageManager") => self.alloc("Landroid/content/pm/PackageManager;"),
            ("Landroid/content/pm/PackageManager;", "getApplicationIcon") => {
                let pkg = self.text_of(a()?)?;
                if pkg != self.apk.info.package {
                    return Err(format!(
                        "This needs another app ({pkg}). PackageManager.getApplicationIcon is not supported for external apps."
                    ));
                }
                let obj = self.alloc("Landroid/graphics/drawable/BitmapDrawable;")?;
                self.edit(obj)?.picture =
                    Some(self.apk.info.icon.clone().ok_or("missing app icon")?);
                Ok(obj)
            }
            ("Landroid/app/Activity;", "recreate") => self.recreate(),
            ("Landroid/app/Activity;", "setResult") => {
                self.set(id, "resultCode", a()?)?;
                self.set(id, "resultData", args.get(2).copied().unwrap_or(0))?;
                Ok(0)
            }
            ("Landroid/app/Activity;", "getActionBar") => {
                let obj = self.field(id, "bar")?;
                if obj != 0 {
                    return Ok(obj);
                }
                let obj = self.alloc("Landroid/app/ActionBar;")?;
                self.set(id, "bar", obj)?;
                Ok(obj)
            }
            (
                "Landroid/app/ActionBar;",
                "setDisplayHomeAsUpEnabled" | "setDisplayShowCustomEnabled",
            ) => self.set(id, n, a()?).map(|_| 0),
            ("Landroid/app/ActionBar;", "setCustomView") => {
                let v = if s.starts_with("(I") {
                    self.inflate(a()?)?
                } else {
                    a()?
                };
                self.set(id, "custom", v)?;
                self.set(self.ui.activity, "barCustom", v)?;
                Ok(0)
            }
            ("Landroid/app/ActionBar;", "getCustomView") => self.field(id, "custom"),
            ("Landroid/widget/Toolbar;", "setNavigationIcon") => {
                self.image(id, &self.resource_text(a()?)?)?;
                Ok(0)
            }
            ("Landroid/widget/Toolbar;", "setNavigationOnClickListener") => {
                self.set(id, "click", a()?).map(|_| 0)
            }
            ("Landroid/view/LayoutInflater;", "setFactory2") => {
                self.set(id, "factory", a()?).map(|_| 0)
            }
            ("Landroid/os/PowerManager;", "newWakeLock") => {
                let lock = self.alloc("Landroid/os/PowerManager$WakeLock;")?;
                self.set(lock, "flags", a()?)?;
                self.set(lock, "tag", b()?)?;
                Ok(lock)
            }
            ("Landroid/os/PowerManager$WakeLock;", "acquire") => {
                self.set(id, "deadline", self.now.saturating_add(a()?))?;
                self.ui.toast = Some("PowerManager cannot keep the host awake".into());
                Ok(0)
            }
            ("Landroid/os/PowerManager$WakeLock;", "release") => {
                self.set(id, "deadline", 0).map(|_| 0)
            }
            ("Landroid/content/res/Resources;", "getStringArray") => self.entries(a()? as usize),
            ("Landroid/view/Menu;", "findItem") => {
                for &item in &self.obj(id)?.data {
                    if self.field(item, "itemId")? == a()? {
                        return Ok(item);
                    }
                }
                Ok(0)
            }
            ("Landroid/view/MenuItem;", "setVisible" | "setChecked") => self
                .set(
                    id,
                    if n == "setVisible" {
                        "hidden"
                    } else {
                        "checked"
                    },
                    if n == "setVisible" {
                        (a()? == 0) as i64
                    } else {
                        a()?
                    },
                )
                .map(|_| id),
            (_, "setEnabled") => self.set(id, "disabled", (a()? == 0) as i64).map(|_| 0),
            (_, "requestFocus") => {
                if self.field(id, "edit")? != 0 {
                    self.ui.focus = id;
                }
                Ok(1)
            }
            (_, "getItemAtPosition") => {
                get(&self.obj(self.field(id, "items")?)?.data, a()? as usize)
            }
            (_, "getCheckedItemPosition") => Ok(self.field(id, "checkedRow")? - 1),
            (_, "getCheckedItemCount") => Ok((self.field(id, "checkedRow")? != 0) as i64),
            (_, "findViewById") if a()? == 0x0102ffff => self.toolbar(),
            (_, "getString") if s.starts_with("(I[Ljava/lang/Object;") => {
                let fmt = self.string(&self.resource_text(a()?)?)?;
                self.format_args(fmt, b()?)
            }
            (
                "Landroid/text/SpannableStringBuilder;" | "Landroid/text/SpannableString;",
                "<init>" | "append" | "valueOf",
            ) => {
                let (v, t) = if n == "valueOf" {
                    (self.alloc(c)?, id)
                } else {
                    (id, args.get(1).copied().unwrap_or(0))
                };
                if t != 0 {
                    let text = self.text_of(t)?;
                    self.charge(2 * text.len())?;
                    self.edit(v)?.text.push_str(&text);
                }
                Ok(v)
            }
            ("Landroid/text/SpannableString;", "length") => {
                Ok(self.obj(id)?.text.encode_utf16().count() as i64)
            }
            ("Landroid/text/style/ForegroundColorSpan;", "<init>") => {
                self.set(id, "color", a()?).map(|_| 0)
            }
            ("Landroid/text/SpannableString;", "setSpan") => {
                self.charge(64)?;
                self.edit(id)?
                    .data
                    .extend_from_slice(args.get(1..5).ok_or(BAD)?);
                Ok(0)
            }
            ("Landroid/graphics/PointF;", "<init>" | "set") => {
                if args.len() > 1 {
                    self.set(id, "Landroid/graphics/PointF;.x:F", a()?)?;
                    self.set(id, "Landroid/graphics/PointF;.y:F", b()?)?;
                }
                Ok(0)
            }
            ("Landroid/graphics/Color;", "HSVToColor") if args.len() == 1 => self.hsv(id),
            ("Landroid/graphics/Color;", "parseColor") => {
                let name = self.text_of(id)?;
                let hex = name
                    .strip_prefix('#')
                    .ok_or("Color.parseColor name is not supported")?;
                let color = u32::from_str_radix(hex, 16).map_err(|_| "invalid color")?;
                Ok((if hex.len() == 6 {
                    color | 0xff000000
                } else {
                    color
                }) as i32 as i64)
            }
            ("Landroid/graphics/Paint;", "<init>") if s == "(Landroid/graphics/Paint;)V" => {
                for k in ["color", "stroke", "textSize", "setStyle", "setAntiAlias"] {
                    if let Some(&v) = self.obj(a()?)?.fields.get(k) {
                        self.set(id, k, v)?;
                    }
                }
                Ok(0)
            }
            ("Landroid/graphics/Paint;", "setARGB") => {
                let color = i32::from_be_bytes([
                    a()? as u8,
                    b()? as u8,
                    get(args, 3)? as u8,
                    get(args, 4)? as u8,
                ]);
                self.set(id, "color", color as i64).map(|_| 0)
            }
            ("Landroid/graphics/Paint;", "setStyle" | "setAntiAlias") => {
                self.set(id, n, a()?).map(|_| 0)
            }
            ("Landroid/graphics/Canvas;", "<init>") if s == "(Landroid/graphics/Bitmap;)V" => {
                self.set(id, "bitmap", a()?).map(|_| 0)
            }
            ("Landroid/widget/ArrayAdapter;", "createFromResource") => {
                let items = self.entries(a()? as usize)?;
                let adapter = self.alloc(c)?;
                self.set(adapter, "items", items)?;
                Ok(adapter)
            }
            (surface::DRAWER, _) => self.drawer(id, n, args.get(1).copied().unwrap_or(0)),
            ("Landroid/view/SurfaceView;", "getHolder") | ("Landroid/view/SurfaceHolder;", _) => {
                self.holder(id, n, args.get(1).copied().unwrap_or(0))
            }
            ("Ljava/lang/Thread;", "sleep") => self.park(0, n, id),
            ("Ljava/lang/Thread;", "join") if args.len() == 1 => self.park(id, n, 0),
            (
                "Ljava/util/concurrent/Executors;",
                "newFixedThreadPool" | "newCachedThreadPool" | "newSingleThreadExecutor",
            ) => self.alloc("Ljava/util/concurrent/ExecutorService;"),
            ("Ljava/util/concurrent/ScheduledThreadPoolExecutor;", "<init>") => {
                self.set(id, "size", a()?).map(|_| 0)
            }
            (
                "Ljava/util/concurrent/ScheduledThreadPoolExecutor;",
                "schedule" | "scheduleAtFixedRate",
            ) => {
                let period = if n == "schedule" {
                    0
                } else {
                    get(args, 4)?.max(1)
                };
                self.spawn(id, a()?, b()?, period, None)?;
                let future = self.alloc("Ljava/util/concurrent/ScheduledFuture;")?;
                self.set(future, "task", a()?)?;
                Ok(future)
            }
            (
                "Ljava/util/concurrent/Executor;" | "Ljava/util/concurrent/ExecutorService;",
                "execute",
            ) => self.spawn(id, a()?, 0, 0, None).map(|_| 0),
            (
                "Ljava/util/concurrent/ExecutorService;"
                | "Ljava/util/concurrent/ScheduledThreadPoolExecutor;",
                "shutdown",
            ) => {
                self.work.cancel(id);
                self.set(id, "shutdown", 1).map(|_| 0)
            }
            ("Landroid/os/AsyncTask;", "<init>" | "onPostExecute" | "onPreExecute") => Ok(0),
            ("Landroid/os/AsyncTask;", "execute") => {
                self.callback(id, "onPreExecute", "()V", &[])?;
                self.spawn(id, id, 0, 0, Some(a()?))?;
                Ok(id)
            }
            ("Landroid/view/Window;", "setSoftInputMode") => {
                self.set(id, "softInput", a()?).map(|_| 0)
            }
            ("Landroid/content/Intent;", "getExtras") => {
                let extras: Vec<_> = self
                    .obj(id)?
                    .fields
                    .iter()
                    .filter(|(k, _)| k.starts_with("extra:"))
                    .map(|(k, v)| (k.clone(), *v))
                    .collect();
                if extras.is_empty() {
                    return Ok(0);
                }
                let obj = self.alloc("Landroid/os/Bundle;")?;
                for (k, v) in extras {
                    self.set(obj, &k, v)?;
                }
                Ok(obj)
            }
            ("Landroid/os/Vibrator;", "hasVibrator") => Ok(self.ui.vibrator.is_some() as i64),
            ("Landroid/os/Vibrator;", "vibrate") if s == "(J)V" => {
                let duration = a()?.clamp(0, 10000) as u64;
                if let Some(handler) = &mut self.ui.vibrator {
                    handler(duration)
                } else {
                    let message = "Vibrator.vibrate is unavailable on this host".to_string();
                    if self.apk.problems.len() < 128 && !self.apk.problems.contains(&message) {
                        self.apk.problems.push(message.clone());
                    }
                    self.ui.toast = Some(message);
                }
                Ok(0)
            }
            (_, "getSystemService") if s.starts_with("(Ljava/lang/String;") => {
                let service = self.text_of(a()?)?;
                if service == "phone" {
                    return self.alloc("Landroid/telephony/TelephonyManager;");
                }
                if service == "power" {
                    return self.alloc("Landroid/os/PowerManager;");
                }
                if service == "vibrator" {
                    return self.alloc("Landroid/os/Vibrator;");
                }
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
                if pkg == "android" && key == "id/action_bar" {
                    return Ok(0x0102ffff);
                }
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
            (_, "setBackgroundDrawable" | "setBackground") => {
                let back = a()?;
                self.edit(id)?.fields.remove("background");
                self.set(id, "backgroundPicture", 0)?;
                if back != 0 {
                    if self.obj(back)?.picture.is_some() {
                        self.set(id, "backgroundPicture", back)?;
                    } else if self.has(back, "background")? {
                        self.set(id, "background", self.field(back, "background")?)?;
                    }
                }
                self.ui.dirty = true;
                Ok(0)
            }
            (_, "setImageDrawable") => {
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

            ("Landroid/widget/PopupMenu;", _) => match n {
                "<init>" => {
                    let menu = self.alloc("Landroid/view/Menu;")?;
                    self.set(menu, "owner", id)?;
                    self.set(id, "menu", menu).map(|_| 0)
                }
                "getMenu" => self.field(id, "menu"),
                "getMenuInflater" => self.alloc("Landroid/view/MenuInflater;"),
                "inflate" => {
                    let inflater = self.alloc("Landroid/view/MenuInflater;")?;
                    let menu = self.field(id, "menu")?;
                    self.android(
                        "Landroid/view/MenuInflater;",
                        "inflate",
                        "(ILandroid/view/Menu;)V",
                        &[inflater, a()?, menu],
                    )
                }
                "setOnMenuItemClickListener" => self.set(id, "chosen", a()?).map(|_| 0),
                "setOnDismissListener" => Ok(0),
                "show" => {
                    self.popup(self.field(id, "menu")?)?;
                    Ok(0)
                }
                "dismiss" => {
                    self.dismiss();
                    Ok(0)
                }
                _ => missing(c, n, s),
            },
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
            (_, "startActivity" | "startActivityForResult") => {
                let v = a()?;
                let ty = self.text_of(self.field(v, "target")?)?;
                if !self.apk.program.supers.contains_key(&ty) {
                    return Err(format!(
                        "This needs another app. External {n} is not supported."
                    ));
                }
                self.launch(&ty, v)?;
                if n == "startActivityForResult" {
                    self.set(self.ui.activity, "requestCode", b()?)?;
                }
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
                self.spawn(id, if task == 0 { id } else { task }, 0, 0, None)?;
                Ok(0)
            }
            ("Ljava/util/Timer;", "schedule" | "scheduleAtFixedRate") => {
                self.spawn(
                    id,
                    a()?,
                    b()?,
                    args.get(4).copied().unwrap_or(0).max(0),
                    None,
                )?;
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
                self.work.cancel(id);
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
                if s.starts_with("(II") {
                    self.set(id, "layout_width", a()?)?;
                    self.set(id, "layout_height", b()?)?;
                    match s {
                        "(IIF)V" => self.set(id, "layout_weight", get(args, 3)?)?,
                        "(III)V" => self.set(id, "layout_gravity", get(args, 3)?)?,
                        _ => (),
                    }
                } else if s == "(II)V" || args.len() == 1 {
                    // A row of a table, which chooses by itself.
                } else {
                    // A copy of others.
                    self.params(id, a()?)?;
                }
                Ok(0)
            }
            (_, "addRule") if c.ends_with("RelativeLayout$LayoutParams;") => {
                const RULES: [&str; 22] = [
                    "layout_toLeftOf",
                    "layout_toRightOf",
                    "layout_above",
                    "layout_below",
                    "layout_alignBaseline",
                    "layout_alignLeft",
                    "layout_alignTop",
                    "layout_alignRight",
                    "layout_alignBottom",
                    "layout_alignParentLeft",
                    "layout_alignParentTop",
                    "layout_alignParentRight",
                    "layout_alignParentBottom",
                    "layout_centerInParent",
                    "layout_centerHorizontal",
                    "layout_centerVertical",
                    "layout_toStartOf",
                    "layout_toEndOf",
                    "layout_alignStart",
                    "layout_alignEnd",
                    "layout_alignParentStart",
                    "layout_alignParentEnd",
                ];
                let rule = RULES.get(a()? as usize).ok_or("unknown layout rule")?;
                let anchor = if s == "(I)V" { -1 } else { b()? };
                self.set(id, rule, anchor).map(|_| 0)
            }
            (_, "setMeasuredDimension") => {
                self.set(id, "measuredWidth", a()?)?;
                self.set(id, "measuredHeight", b()?)?;
                Ok(0)
            }
            (_, "onMeasure") => {
                // A view that says nothing takes all it can get.
                for (key, spec) in [("measuredWidth", a()?), ("measuredHeight", b()?)] {
                    let spec = spec as i32 as u32;
                    let size = if spec >> 30 == 0 {
                        0
                    } else {
                        spec & 0x3fff_ffff
                    };
                    self.set(id, key, size as i64)?;
                }
                Ok(0)
            }
            (_, "getMeasuredWidth" | "getMeasuredHeight") => {
                let (own, laid) = if n.ends_with("Width") {
                    ("measuredWidth", "width")
                } else {
                    ("measuredHeight", "height")
                };
                self.field(id, if self.has(id, own)? { own } else { laid })
            }
            ("Landroid/view/View$MeasureSpec;", "getSize") => {
                Ok((args[0] as i32 as u32 & 0x3fff_ffff) as i64)
            }
            ("Landroid/view/View$MeasureSpec;", "getMode") => {
                Ok((args[0] as i32 as u32 & 0xc000_0000) as i32 as i64)
            }
            ("Landroid/view/View$MeasureSpec;", "makeMeasureSpec") => {
                Ok((args[0] as i32 as u32 & 0x3fff_ffff | a()? as i32 as u32) as i32 as i64)
            }
            (_, "setMinimumWidth" | "setMinimumHeight" | "setMinWidth" | "setMinHeight") => {
                let key = if n.ends_with("Width") {
                    "minWidth"
                } else {
                    "minHeight"
                };
                self.ui.dirty = true;
                self.set(id, key, a()?).map(|_| 0)
            }
            (_, "setSingleLine") => {
                let one = if s == "()V" { 1 } else { a()? };
                self.ui.dirty = true;
                self.set(id, "singleLine", one).map(|_| 0)
            }
            (_, "setMaxLines" | "setLines") => {
                self.ui.dirty = true;
                self.set(id, "maxLines", a()?).map(|_| 0)
            }
            (_, "setAdjustViewBounds") => self.set(id, "adjustViewBounds", a()?).map(|_| 0),
            (_, "setScaleType") => {
                let name = self.text_of(a()?)?;
                let types = [
                    "MATRIX",
                    "FIT_XY",
                    "FIT_START",
                    "FIT_CENTER",
                    "FIT_END",
                    "CENTER",
                    "CENTER_CROP",
                    "CENTER_INSIDE",
                ];
                let number = types.iter().position(|t| *t == name).unwrap_or(3);
                self.ui.dirty = true;
                self.set(id, "scaleType", number as i64).map(|_| 0)
            }
            (_, "setBackgroundResource") => {
                self.edit(id)?.fields.remove("background");
                if a()? == 0 {
                    self.set(id, "backgroundPicture", 0)?;
                } else {
                    let v = self.resource(a()?)?;
                    if v.0 == 3 {
                        self.backdrop(id, &v.2)?;
                    } else {
                        self.set(id, "background", v.1 as i32 as i64)?;
                    }
                }
                self.ui.dirty = true;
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
    /// Takes over the layout parameters that a program has set up.
    fn params(&mut self, id: i64, p: i64) -> Result<()> {
        let own: Vec<_> = self
            .obj(p)?
            .fields
            .iter()
            .filter(|(key, _)| key.starts_with("layout_"))
            .map(|(key, v)| (key.clone(), *v))
            .collect();
        for (key, v) in own {
            self.set(id, &key, v)?;
        }
        // Programs also write to its fields, under the name of any class that has them.
        const FIELDS: [(&str, &str); 8] = [
            ("width:I", "layout_width"),
            ("height:I", "layout_height"),
            ("weight:F", "layout_weight"),
            ("gravity:I", "layout_gravity"),
            ("leftMargin:I", "layout_marginLeft"),
            ("topMargin:I", "layout_marginTop"),
            ("rightMargin:I", "layout_marginRight"),
            ("bottomMargin:I", "layout_marginBottom"),
        ];
        let class = self.obj(p)?.class.clone();
        for class in [
            "Landroid/view/ViewGroup$LayoutParams;",
            "Landroid/view/ViewGroup$MarginLayoutParams;",
            &class,
        ] {
            for (name, key) in FIELDS {
                let v = self.field(p, &format!("{class}.{name}"))?;
                if v != 0 {
                    self.set(id, key, v)?;
                }
            }
        }
        self.ui.dirty = true;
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
        let bitmap = self.field(get(args, 0)?, "bitmap")?;
        if bitmap != 0 {
            return self.raster(bitmap, n, args);
        }
        let area = self.ui.origin;
        let scale = self.ui.screen.density;
        let arg = |i| get(args, i);
        let f = |i| arg(i).map(|v| float(v) / scale);
        match n {
            "translate" => {
                self.ui.origin.x += f(1)?;
                self.ui.origin.y += f(2)?;
                return Ok(0);
            }
            "clipRect" if args.len() == 2 => {
                let coord = |k| {
                    self.field(arg(1)?, &format!("Landroid/graphics/Rect;.{k}:I"))
                        .map(|v| v as f32 / scale)
                };
                let x = coord("left")?;
                let y = coord("top")?;
                let w = coord("right")? - x;
                let h = coord("bottom")? - y;
                self.draw(Draw::Clip {
                    x: area.x + x,
                    y: area.y + y,
                    w,
                    h,
                })?;
                self.ui.clips += 1;
                return Ok((w > 0. && h > 0.) as i64);
            }
            "drawRoundRect" if args.len() == 5 => {
                let coord = |k| {
                    self.field(arg(1)?, &format!("Landroid/graphics/RectF;.{k}:F"))
                        .map(|v| float(v) / scale)
                };
                let x = coord("left")?;
                let y = coord("top")?;
                let w = coord("right")? - x;
                let h = coord("bottom")? - y;
                let paint = arg(4)?;
                self.draw(Draw::Rect {
                    x: area.x + x,
                    y: area.y + y,
                    w,
                    h,
                    radius: f(2)?,
                    color: self.field(paint, "color")? as u32,
                })?;
                return Ok(0);
            }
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
        if n == "drawBitmap" && s.contains("Matrix;") {
            let picture = self.obj(arg(1)?)?.picture.clone().ok_or("missing bitmap")?;
            let m = arg(2)?;
            let transform = |k| self.field(m, k).map(float);
            self.draw(Draw::Picture {
                x: area.x + transform("tx")? / scale,
                y: area.y + transform("ty")? / scale,
                w: picture.width as f32 * transform("sx")? / scale,
                h: picture.height as f32 * transform("sy")? / scale,
                picture,
            })?;
            return Ok(0);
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
            "drawCircle" | "drawRect" if self.is_outline(paint)? => {
                let width = (float(self.field(paint, "stroke")?) / scale).max(1. / scale);
                // Half of the line is outside of the shape.
                let (left, top, w, h) = if n == "drawCircle" {
                    let r = f(3)?;
                    (x - r, y - r, r * 2., r * 2.)
                } else {
                    (x, y, f(3)? - f(1)?, f(4)? - f(2)?)
                };
                let round = if n == "drawCircle" {
                    w / 2. + width / 2.
                } else {
                    0.
                };
                Draw::Outline {
                    x: left - width / 2.,
                    y: top - width / 2.,
                    w: w + width,
                    h: h + width,
                    radius: round,
                    width,
                    color,
                }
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
