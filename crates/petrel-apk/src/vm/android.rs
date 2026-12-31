// SPDX-License-Identifier: GPL-3.0-or-later
use super::{java::missing, math::*, *};
mod bitmap;
mod framework;
mod graphics;
mod heap;
mod layout;
mod paint;
mod popup;
mod services;
mod store;
mod surface;
mod text;
mod vector;
mod views;
#[derive(Clone, Copy, Debug, Default)]
pub struct Screen {
    pub width: f32,
    pub height: f32,
    pub density: f32,
    pub dark: bool,
}
pub trait Measure {
    fn width(&self, text: &str, size: f32, bold: bool) -> f32;
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Touch {
    Down,
    Move,
    Up,
    Cancel,
}
#[derive(Clone, Debug)]
pub enum Draw {
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        color: u32,
    },
    Outline {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        radius: f32,
        width: f32,
        color: u32,
    },
    Text {
        x: f32,
        baseline: f32,
        size: f32,
        bold: bool,
        color: u32,
        text: String,
    },
    Picture {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        picture: Picture,
    },
    Clip {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    Pop,
    Line {
        x: f32,
        y: f32,
        x2: f32,
        y2: f32,
        width: f32,
        color: u32,
    },
    Circle {
        x: f32,
        y: f32,
        radius: f32,
        color: u32,
    },
}
#[derive(Clone, Default)]
pub struct Store {
    prefs: BTreeMap<(String, String), Stored>,
    files: Map<Vec<u8>>,
}
#[derive(Clone)]
enum Stored {
    Num(i64),
    Text(String),
}
#[derive(Clone, Copy, Default)]
struct Area {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
}
impl Area {
    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
}
#[derive(Default)]
pub(super) struct Ui {
    screen: Screen,
    measure: Option<Box<dyn Measure + Send>>,
    store: Store,
    title: String,
    activity: i64,
    application: i64,
    root: i64,
    stack: Vec<(i64, i64, String)>,
    /// Each view with its place, and the part of that which can be touched.
    hits: Vec<(i64, Area, Area)>,
    sizes: layout::Sizes,
    pressed: Option<(i64, Area)>,
    /// The view right under the finger, for scrolling.
    touched: i64,
    press_time: i64,
    fling: Option<(i64, f32, i64)>,
    drag: Option<(i64, bool, f32, f32, bool)>,
    focus: i64,
    popup: i64,
    locked: i64,
    pending: Vec<Draw>,
    posted: Vec<Draw>,
    pending_bytes: usize,
    surface_area: Area,
    frame: Vec<Draw>,
    dirty: bool,
    paused: bool,
    finished: bool,
    toast: Option<String>,
    vibrator: Option<Box<dyn FnMut(u64) + Send>>,
    queue: BTreeMap<(i64, u64), (i64, i64)>,
    serial: u64,
    origin: Area,
    clips: usize,
    canvas: i64,
    event: i64,
    frame_bytes: usize,
}
pub struct App(Vm);
impl App {
    pub fn start(
        apk: Apk,
        screen: Screen,
        store: Store,
        measure: Box<dyn Measure + Send>,
    ) -> Result<Self> {
        if ![screen.width, screen.height, screen.density]
            .iter()
            .all(|v| v.is_finite() && *v > 0.0 && *v <= 32768.)
        {
            return Err("invalid screen".into());
        }
        let mut vm = Vm::new(apk)?;
        for ((group, key), value) in &store.prefs {
            let size = match value {
                Stored::Text(t) => t.len(),
                Stored::Num(_) => 8,
            };
            vm.charge(160 + group.len() + key.len() + size)?;
        }
        for (name, data) in &store.files {
            vm.charge(128 + name.len() + data.len())?
        }
        if let Some(b) = vm.apk.files.get("resources.arsc") {
            vm.apk.res = Resources::read(b, (screen.density * 160.) as i32)?
        }
        vm.ui = Ui {
            screen,
            store,
            measure: Some(measure),
            title: vm.apk.info.label.clone(),
            ..Ui::default()
        };
        vm.ui.canvas = vm.alloc("Landroid/graphics/Canvas;")?;
        vm.ui.event = vm.alloc("Landroid/view/MotionEvent;")?;
        if !vm.apk.application.is_empty() {
            let name = descriptor(&vm.apk.application);
            let id = vm.create(&name)?;
            vm.ui.application = id;
            vm.callback(id, "onCreate", "()V", &[])?;
        } else {
            vm.ui.application = vm.alloc("Landroid/app/Application;")?
        }
        if vm.apk.info.main_activity.is_empty() {
            return Err("missing launcher activity".into());
        }
        vm.launch(&descriptor(&vm.apk.info.main_activity), 0)?;
        vm.render()?;
        Ok(Self(vm))
    }
    pub fn frame(&self) -> &[Draw] {
        &self.0.ui.frame
    }
    pub fn title(&self) -> &str {
        &self.0.ui.title
    }
    pub fn problems(&self) -> &[String] {
        &self.0.apk.problems
    }
    pub fn finished(&self) -> bool {
        self.0.ui.finished
    }
    /// Deliver app vibration requests to the host in milliseconds.
    pub fn set_vibrator(&mut self, handler: Box<dyn FnMut(u64) + Send>) {
        self.0.ui.vibrator = Some(handler);
    }
    pub fn toast(&mut self) -> Option<String> {
        self.0.ui.toast.take()
    }
    pub fn store(&self) -> Store {
        self.0.ui.store.clone()
    }
    pub fn wants_keyboard(&self) -> bool {
        self.0.ui.focus != 0
    }
    pub fn next_wake(&self) -> Option<u64> {
        let ui = &self.0.ui;
        if ui.paused || ui.finished {
            return None;
        }
        if ui.fling.is_some() {
            return Some(self.0.now.saturating_add(16) as u64);
        }
        if ui.dirty {
            return Some(self.0.now as u64);
        }
        ui.queue
            .keys()
            .next()
            .map(|k| k.0 as u64)
            .into_iter()
            .chain(self.0.work.wake(self.0.now))
            .min()
    }
    pub fn set_step_budget(&mut self, steps: usize) {
        self.0.budget = steps.clamp(1, 10_000_000);
    }
    pub fn instructions(&self) -> u64 {
        self.0.instructions
    }
    fn event(&mut self, f: impl FnOnce(&mut Vm) -> Result<()>) -> bool {
        let vm = &mut self.0;
        if vm.ui.finished {
            return false;
        }
        vm.steps = vm.budget;
        vm.exception = 0;
        let mut changed = false;
        let activity = vm.ui.activity;
        if let Err(e) = vm.collect().and_then(|_| f(vm)).and_then(|_| {
            if vm.ui.dirty && !vm.ui.paused {
                vm.render()?;
                changed = true
            }
            Ok(())
        }) {
            let recover = (e.contains("not supported") && vm.exception == 0
                || e.starts_with("AudioTrack.build"))
                && activity == vm.ui.activity;
            vm.ui.finished |= !recover;
            vm.ui.locked = 0;
            vm.ui.pressed = None;
            vm.ui.drag = None;
            vm.ui.dirty = false;
            vm.ui.toast = Some(e.clone());
            if vm.apk.problems.len() < 128 && !vm.apk.problems.contains(&e) {
                vm.apk.problems.push(e)
            }
        }
        changed
    }
    pub fn touch(&mut self, t: Touch, x: f32, y: f32) {
        self.event(|v| v.touch(t, x, y));
    }
    pub fn text(&mut self, text: &str) {
        self.event(|v| v.input(Some(text)));
    }
    pub fn backspace(&mut self) {
        self.event(|v| v.input(None));
    }
    pub fn back(&mut self) -> bool {
        self.event(|v| {
            if v.ui.popup != 0 {
                v.dismiss();
                Ok(())
            } else if v.ui.focus != 0 {
                v.ui.focus = 0;
                v.ui.dirty = true;
                Ok(())
            } else {
                v.callback(v.ui.activity, "onBackPressed", "()V", &[])
                    .map(|_| ())
            }
        });
        !self.finished()
    }
    pub fn pause(&mut self) {
        self.event(|v| {
            if !v.ui.paused {
                v.ui.paused = true;
                v.callback(v.ui.activity, "onPause", "()V", &[])?;
            }
            Ok(())
        });
    }
    pub fn resume(&mut self) {
        self.event(|v| {
            if v.ui.paused {
                v.ui.paused = false;
                v.callback(v.ui.activity, "onResume", "()V", &[])?;
                v.ui.dirty = true
            }
            Ok(())
        });
    }
    pub fn tick(&mut self, now_ms: u64) -> bool {
        self.event(|v| {
            if v.ui.paused {
                return Ok(());
            }
            v.now = v.now.max(now_ms.min(i64::MAX as u64) as i64);
            if let Some((id, speed, time)) = v.ui.fling {
                let dt = (v.now - time).min(100) as f32;
                let extent = float(v.field(id, "extent")?).max(0.);
                let pos = (float(v.field(id, "scroll")?) + speed * dt).clamp(0., extent);
                v.set(id, "scroll", bits(pos))?;
                let speed = speed * (-dt / 230.).exp();
                v.ui.fling =
                    (speed.abs() > 0.02 && pos > 0. && pos < extent).then_some((id, speed, v.now));
                v.ui.dirty = true;
            }
            v.workers()?;
            while let Some((&(time, _), _)) = v.ui.queue.first_key_value() {
                if time > v.now {
                    break;
                }
                v.step(1)?;
                let (_, (id, period)) = v.ui.queue.pop_first().ok_or(BAD)?;
                if period < 0 {
                    let left = v.field(id, "end")?.saturating_sub(v.now);
                    if left <= 0 {
                        v.callback(id, "onFinish", "()V", &[])?;
                    } else {
                        v.schedule(id, left.min(-period), period)?;
                        v.callback(id, "onTick", "(J)V", &[left, 0])?;
                    }
                } else {
                    if period > 0 {
                        v.schedule(id, period, period)?
                    }
                    v.callback(id, "run", "()V", &[])?;
                }
            }
            Ok(())
        })
    }
}
fn descriptor(name: &str) -> String {
    format!("L{};", name.replace('.', "/"))
}
impl Vm {
    fn create(&mut self, c: &str) -> Result<i64> {
        if !self.apk.program.supers.contains_key(c) {
            return Err(format!("missing class {c}"));
        }
        self.ensure(c)?;
        let id = self.alloc(c)?;
        self.call(c, "<init>", "()V", &[id], false)?;
        Ok(id)
    }
    pub(super) fn callback(&mut self, id: i64, n: &str, s: &str, tail: &[i64]) -> Result<i64> {
        let c = self.obj(id)?.class.clone();
        let mut args = vec![id];
        args.extend_from_slice(tail);
        self.call(&c, n, s, &args, true)
    }
    fn launch(&mut self, c: &str, intent: i64) -> Result<()> {
        if self.ui.stack.len() >= 24 {
            return Err("activity limit".into());
        }
        if self.ui.activity != 0 {
            self.callback(self.ui.activity, "onPause", "()V", &[])?;
            self.ui.stack.push((
                self.ui.activity,
                self.ui.root,
                std::mem::take(&mut self.ui.title),
            ));
        }
        let id = self.create(c)?;
        self.ui.activity = id;
        self.ui.root = 0;
        self.ui.focus = 0;
        self.set(id, "intent", intent)?;
        self.set(
            id,
            "theme",
            self.apk
                .activity_themes
                .get(c)
                .copied()
                .unwrap_or(self.apk.theme) as i64,
        )?;
        self.callback(id, "onCreate", "(Landroid/os/Bundle;)V", &[0])?;
        self.menu(id)?;
        self.callback(id, "onStart", "()V", &[])?;
        self.callback(id, "onResume", "()V", &[])?;
        self.ui.dirty = true;
        Ok(())
    }
    fn finish(&mut self) -> Result<i64> {
        let id = self.ui.activity;
        for n in ["onPause", "onStop", "onDestroy"] {
            self.callback(id, n, "()V", &[])?;
        }
        if let Some((old, root, title)) = self.ui.stack.pop() {
            self.ui.activity = old;
            self.ui.root = root;
            self.ui.title = title;
            self.ui.focus = 0;
            if let Some(&request) = self.obj(id)?.fields.get("requestCode")
                && request >= 0
            {
                self.callback(
                    old,
                    "onActivityResult",
                    "(IILandroid/content/Intent;)V",
                    &[
                        request,
                        self.field(id, "resultCode")?,
                        self.field(id, "resultData")?,
                    ],
                )?;
            }
            self.callback(old, "onResume", "()V", &[])?;
            self.ui.dirty = true;
        } else {
            self.ui.finished = true
        }
        Ok(0)
    }
    fn schedule(&mut self, id: i64, delay: i64, period: i64) -> Result<()> {
        if self.ui.queue.len() >= 4096 {
            return Err("timer queue limit".into());
        }
        self.ui.serial = self.ui.serial.wrapping_add(1);
        self.ui.queue.insert(
            (self.now.saturating_add(delay.max(0)), self.ui.serial),
            (id, period),
        );
        Ok(())
    }
    fn input(&mut self, t: Option<&str>) -> Result<()> {
        let id = self.ui.focus;
        if id == 0 {
            return Ok(());
        }
        let watcher = self.field(id, "addTextChangedListener")?;
        let old = self.obj(id)?.text.encode_utf16().count() as i64;
        let before = if t.is_none() {
            self.obj(id)?
                .text
                .chars()
                .next_back()
                .map_or(0, |c| c.len_utf16() as i64)
        } else {
            0
        };
        let count = t.map_or(0, |s| s.encode_utf16().count() as i64);
        if watcher != 0 {
            let value = self.string(&self.text_of(id)?)?;
            self.callback(
                watcher,
                "beforeTextChanged",
                "(Ljava/lang/CharSequence;III)V",
                &[value, old - before, before, count],
            )?;
        }
        if let Some(s) = t {
            self.charge(s.len() * 2)?;
            self.edit(id)?.text.push_str(s)
        } else {
            self.edit(id)?.text.pop();
        }
        if watcher != 0 {
            let value = self.string(&self.text_of(id)?)?;
            self.callback(
                watcher,
                "onTextChanged",
                "(Ljava/lang/CharSequence;III)V",
                &[value, old - before, before, count],
            )?;
            self.callback(
                watcher,
                "afterTextChanged",
                "(Landroid/text/Editable;)V",
                &[value],
            )?;
        }
        let listener = self.field(id, "query")?;
        if listener != 0 {
            let value = self.string(&self.text_of(id)?)?;
            self.callback(
                listener,
                "onQueryTextChange",
                "(Ljava/lang/String;)Z",
                &[value],
            )?;
        }
        self.ui.dirty = true;
        Ok(())
    }
    fn touch(&mut self, t: Touch, x: f32, y: f32) -> Result<()> {
        if self.ui.paused {
            return Ok(());
        }
        if t == Touch::Down {
            self.ui.fling = None;
            self.ui.press_time = self.now;
            let mut found = None;
            let mut top = 0;
            for &(id, area, visible) in self.ui.hits.iter().rev() {
                if !visible.contains(x, y) {
                    continue;
                }
                if top == 0 {
                    top = id;
                    found = Some((id, area));
                }
                // Text in a row that can be pressed belongs to the row.
                if self.presses(id)? {
                    found = Some((id, area));
                    break;
                }
            }
            if found.is_none() && self.ui.popup != 0 {
                self.dismiss();
                return Ok(());
            }
            self.ui.pressed = found;
            self.ui.touched = top;
        }
        let Some((id, area)) = self.ui.pressed else {
            return Ok(());
        };
        if self.field(id, "disabled")? != 0 {
            return Ok(());
        }
        if t != Touch::Move {
            self.ui.dirty = true;
        }
        if t == Touch::Down {
            self.ui.drag = None;
            let mut ancestor = self.ui.touched;
            for _ in 0..48 {
                if ancestor == 0 {
                    break;
                }
                let class = self.obj(ancestor)?.class.as_str();
                if class.ends_with("ScrollView;") || class == "Landroid/widget/ListView;" {
                    let horizontal = class.ends_with("HorizontalScrollView;");
                    self.ui.drag = Some((
                        ancestor,
                        horizontal,
                        if horizontal { x } else { y },
                        float(self.field(ancestor, "scroll")?),
                        false,
                    ));
                    break;
                }
                ancestor = self.field(ancestor, "parent")?;
            }
        } else if let Some((container, horizontal, start, offset, moved)) = self.ui.drag {
            let delta = start - if horizontal { x } else { y };
            let max = float(self.field(container, "extent")?).max(0.);
            let dragging = moved || max > 0. && delta.abs() > 6.;
            self.ui.drag =
                (t == Touch::Move).then_some((container, horizontal, start, offset, dragging));
            if dragging {
                if t != Touch::Cancel {
                    self.set(container, "scroll", bits((offset + delta).clamp(0., max)))?;
                    self.ui.dirty = true;
                }
                if t == Touch::Up {
                    let speed =
                        (delta / (self.now - self.ui.press_time).max(16) as f32).clamp(-3., 3.);
                    if speed.abs() > 0.1 {
                        self.ui.fling = Some((container, speed, self.now));
                    }
                }
                if t != Touch::Move {
                    self.ui.pressed = None
                }
                return Ok(());
            }
        }
        if self.obj(id)?.class == "Landroid/widget/SeekBar;" && t != Touch::Cancel {
            let max = self.field(id, "max")?.max(0);
            let along = (x - area.x - paint::SEEK) / (area.w - 2. * paint::SEEK).max(1.);
            let value = (along.clamp(0., 1.) * max as f32).round() as i64;
            self.set(id, "progress", value)?;
            self.ui.dirty = true;
            let l = self.field(id, "seekListener")?;
            if l != 0 {
                if t == Touch::Down {
                    self.callback(
                        l,
                        "onStartTrackingTouch",
                        "(Landroid/widget/SeekBar;)V",
                        &[id],
                    )?;
                }
                self.callback(
                    l,
                    "onProgressChanged",
                    "(Landroid/widget/SeekBar;IZ)V",
                    &[id, value, 1],
                )?;
                if t == Touch::Up {
                    self.callback(
                        l,
                        "onStopTrackingTouch",
                        "(Landroid/widget/SeekBar;)V",
                        &[id],
                    )?;
                }
            }
        }
        if t == Touch::Cancel || t == Touch::Up {
            self.ui.pressed = None
        }
        if self.field(id, "custom")? != 0 || self.field(id, "touch")? != 0 {
            let event = self.ui.event;
            let scale = self.ui.screen.density;
            self.set(event, "x", bits((x - area.x) * scale))?;
            self.set(event, "y", bits((y - area.y) * scale))?;
            self.set(
                event,
                "action",
                match t {
                    Touch::Down => 0,
                    Touch::Up => 1,
                    Touch::Move => 2,
                    Touch::Cancel => 3,
                },
            )?;
            let l = self.field(id, "touch")?;
            if l != 0 {
                self.callback(
                    l,
                    "onTouch",
                    "(Landroid/view/View;Landroid/view/MotionEvent;)Z",
                    &[id, event],
                )?;
            } else {
                self.callback(
                    id,
                    "onTouchEvent",
                    "(Landroid/view/MotionEvent;)Z",
                    &[event],
                )?;
            }
        }
        if t == Touch::Up && area.contains(x, y) {
            let long = self.field(id, "longClick")?;
            if self.now - self.ui.press_time >= 500
                && long != 0
                && self.callback(long, "onLongClick", "(Landroid/view/View;)Z", &[id])? != 0
            {
                return Ok(());
            }
            self.popup_click(id)?;
            if self.field(id, "items")? != 0 && self.obj(id)?.class.ends_with("Spinner;") {
                self.choices(id)?;
            }
            let row = self.field(id, "row")?;
            if row > 0 {
                let parent = self.field(id, "parent")?;
                self.set(parent, "checkedRow", row)?;
                let l = self.field(parent, "itemClick")?;
                if l != 0 {
                    self.callback(
                        l,
                        "onItemClick",
                        "(Landroid/widget/AdapterView;Landroid/view/View;IJ)V",
                        &[parent, id, row - 1, row - 1, 0],
                    )?;
                }
            }
            if self.field(id, "edit")? != 0 {
                self.ui.focus = id;
                self.ui.dirty = true
            }
            if self.obj(id)?.class == "Landroid/widget/RadioButton;"
                && self.field(id, "parent")? != 0
            {
                let parent = self.field(id, "parent")?;
                if self.obj(parent)?.data.len() > 8192 {
                    return Err("radio group limit".into());
                }
                for sibling in self.obj(parent)?.data.clone() {
                    if self.obj(sibling)?.class == "Landroid/widget/RadioButton;" {
                        self.checked(sibling, (sibling == id) as i64)?
                    }
                }
                self.set(parent, "radio", self.field(id, "id")?)?;
            } else if self.field(id, "toggle")? != 0 {
                self.checked(id, (self.field(id, "checked")? == 0) as i64)?;
            }
            let method = self.field(id, "onClick")?;
            if method != 0 {
                self.callback(
                    self.ui.activity,
                    &self.text_of(method)?,
                    "(Landroid/view/View;)V",
                    &[id],
                )?;
            }
            let listener = self.field(id, "click")?;
            if listener != 0 {
                self.callback(listener, "onClick", "(Landroid/view/View;)V", &[id])?;
            }
        }
        Ok(())
    }
    /// Whether a view does something when it is pressed.
    fn presses(&self, id: i64) -> Result<bool> {
        const KEYS: [&str; 16] = [
            "click",
            "longClick",
            "touch",
            "onClick",
            "custom",
            "button",
            "edit",
            "toggle",
            "items",
            "row",
            "menuItem",
            "menu",
            "dialog",
            "choice",
            "disabled",
            "progressBar",
        ];
        let class = self.obj(id)?.class.as_str();
        if class.ends_with("ListView;") {
            return Ok(false);
        }
        let fields = &self.obj(id)?.fields;
        Ok(KEYS
            .iter()
            .any(|key| fields.get(*key).is_some_and(|v| *v != 0)))
    }
    fn checked(&mut self, id: i64, v: i64) -> Result<()> {
        if self.field(id, "checked")? != v {
            self.set(id, "checked", v)?;
            self.ui.dirty = true;
            let l = self.field(id, "change")?;
            if l != 0 {
                self.callback(
                    l,
                    "onCheckedChanged",
                    "(Landroid/widget/CompoundButton;Z)V",
                    &[id, v],
                )?;
            }
        }
        Ok(())
    }
}
