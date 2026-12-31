// SPDX-License-Identifier: GPL-3.0-or-later
use super::{dex::*, *};
pub(super) mod android;
mod cache;
mod java;
mod math;
mod scan;
mod work;
#[derive(Default)]
struct Obj {
    picture: Option<Picture>,
    class: String,
    fields: Map<i64>,
    slots: BTreeMap<usize, i64>,
    data: Vec<i64>,
    text: String,
}
pub struct Vm {
    cache: cache::Cache,
    work: work::Workers,
    ui: android::Ui,
    apk: Apk,
    heap: Vec<Obj>,
    free: Vec<usize>,
    collect_at: usize,
    budget: usize,
    instructions: u64,
    left: usize,
    steps: usize,
    now: i64,
    depth: usize,
    statics: Map<i64>,
    intern: Map<i64>,
    initialized: Map<bool>,
    exception: i64,
}
fn get(v: &[i64], i: usize) -> Result<i64> {
    Ok(*v.at(i)?)
}
fn put(v: &mut [i64], i: usize, x: i64) -> Result<()> {
    *v.get_mut(i).ok_or(BAD)? = x;
    Ok(())
}
fn jump(p: usize, off: i32) -> Result<usize> {
    p.checked_add_signed(off as isize).ok_or_else(|| BAD.into())
}
fn pair(w: &[usize], p: usize) -> Result<i32> {
    Ok((*w.at(p)? | (*w.at(p + 1)? << 16)) as i32)
}
fn arguments(w: &[usize], p: usize, r: &[i64], range: bool) -> Result<Vec<i64>> {
    let head = *w.at(p)?;
    let regs = *w.at(p + 2)?;
    if range {
        return Ok(r.get(regs..regs + (head >> 8)).ok_or(BAD)?.to_vec());
    }
    let n = head >> 12;
    if n > 5 {
        return Err(BAD.into());
    }
    let all = regs | ((head & 0xf00) << 8);
    (0..n).map(|i| get(r, (all >> (4 * i)) & 15)).collect()
}
impl Vm {
    pub fn new(apk: Apk) -> Result<Self> {
        let mut vm = Self {
            cache: cache::Cache::default(),
            work: work::Workers::default(),
            ui: android::Ui::default(),
            apk,
            heap: vec![Obj::default()],
            free: vec![],
            collect_at: 60 << 20,
            budget: 4000000,
            instructions: 0,
            left: 64 << 20,
            steps: 4000000,
            now: 0,
            depth: 0,
            statics: Map::new(),
            intern: Map::new(),
            initialized: Map::new(),
            exception: 0,
        };
        for (k, (x, s)) in std::mem::take(&mut vm.apk.program.constants) {
            vm.charge(k.len() + 128)?;
            let value = if let Some(s) = s { vm.literal(&s)? } else { x };
            vm.statics.insert(k, value);
        }
        Ok(vm)
    }
    fn charge(&mut self, n: usize) -> Result<()> {
        self.left = self.left.checked_sub(n).ok_or("heap limit")?;
        Ok(())
    }
    fn step(&mut self, n: usize) -> Result<()> {
        self.steps = self.steps.checked_sub(n).ok_or("step limit")?;
        Ok(())
    }
    fn alloc(&mut self, class: &str) -> Result<i64> {
        self.charge(320 + class.len())?;
        let object = Obj {
            class: class.into(),
            ..Obj::default()
        };
        if let Some(i) = self.free.pop() {
            self.heap[i] = object;
            return Ok(i as i64);
        }
        self.heap.push(object);
        Ok((self.heap.len() - 1) as i64)
    }
    fn obj(&self, id: i64) -> Result<&Obj> {
        if id == 0 {
            return Err("null receiver".into());
        }
        self.heap.at(id as usize)
    }
    fn edit(&mut self, id: i64) -> Result<&mut Obj> {
        if id == 0 {
            return Err("null receiver".into());
        }
        self.heap.get_mut(id as usize).ok_or_else(|| BAD.into())
    }
    fn set(&mut self, id: i64, k: &str, v: i64) -> Result<()> {
        if !self.obj(id)?.fields.contains_key(k) {
            self.charge(k.len() + 128)?
        }
        self.edit(id)?.fields.insert(k.into(), v);
        Ok(())
    }
    fn field(&self, id: i64, k: &str) -> Result<i64> {
        Ok(*self.obj(id)?.fields.get(k).unwrap_or(&0))
    }
    fn string(&mut self, s: &str) -> Result<i64> {
        self.charge(s.len())?;
        let id = self.alloc("Ljava/lang/String;")?;
        self.edit(id)?.text = s.into();
        Ok(id)
    }
    fn literal(&mut self, s: &str) -> Result<i64> {
        if let Some(&v) = self.intern.get(s) {
            return Ok(v);
        }
        self.charge(128 + s.len())?;
        let v = self.string(s)?;
        self.intern.insert(s.into(), v);
        Ok(v)
    }
    fn parent<'a>(&'a self, c: &str) -> &'a str {
        if let Some(p) = self.apk.program.supers.get(c) {
            return p;
        }
        match c {
            "Landroid/widget/CheckBox;"
            | "Landroid/widget/RadioButton;"
            | "Landroid/widget/Switch;" => "Landroid/widget/CompoundButton;",
            "Landroid/widget/CompoundButton;" => "Landroid/widget/Button;",
            "Landroid/widget/Button;" | "Landroid/widget/EditText;" => "Landroid/widget/TextView;",
            "Landroid/widget/RadioGroup;"
            | "Landroid/widget/TableLayout;"
            | "Landroid/widget/TableRow;" => "Landroid/widget/LinearLayout;",
            "Landroid/widget/ScrollView;" | "Landroid/widget/HorizontalScrollView;" => {
                "Landroid/widget/FrameLayout;"
            }
            "Landroid/widget/LinearLayout;"
            | "Landroid/widget/FrameLayout;"
            | "Landroid/widget/RelativeLayout;" => "Landroid/view/ViewGroup;",
            "Landroid/view/SurfaceView;"
            | "Landroid/view/ViewGroup;"
            | "Landroid/widget/TextView;"
            | "Landroid/widget/ImageView;" => "Landroid/view/View;",
            "Landroid/app/Activity;" | "Landroid/app/Application;" => "Landroid/content/Context;",
            "Ljava/lang/String;" | "Ljava/lang/StringBuilder;" => "Ljava/lang/CharSequence;",
            "Ljava/util/ArrayList;" | "Ljava/util/LinkedList;" => "Ljava/util/List;",
            "Ljava/util/HashMap;" | "Ljava/util/LinkedHashMap;" | "Ljava/util/TreeMap;" => {
                "Ljava/util/Map;"
            }
            "Ljava/io/FileNotFoundException;" => "Ljava/io/IOException;",
            "Ljava/io/IOException;" => "Ljava/lang/Exception;",
            "Ljava/lang/RuntimeException;" => "Ljava/lang/Exception;",
            "Ljava/lang/Exception;" => "Ljava/lang/Throwable;",
            _ if c.ends_with("Exception;") => "Ljava/lang/RuntimeException;",
            _ => "",
        }
    }
    fn is(&self, id: i64, ty: &str) -> Result<bool> {
        if id == 0 {
            return Ok(false);
        }
        let mut c = self.obj(id)?.class.as_str();
        for _ in 0..64 {
            if c.is_empty() {
                return Ok(false);
            }
            if c == ty
                || ty == "Ljava/lang/Object;"
                || self
                    .apk
                    .program
                    .interfaces
                    .get(c)
                    .is_some_and(|v| v.iter().any(|t| &**t == ty))
            {
                return Ok(true);
            }
            c = self.parent(c);
        }
        Err("class hierarchy limit".into())
    }
    fn raise<T>(&mut self, ty: &str) -> Result<T> {
        self.exception = self.alloc(&format!("Ljava/lang/{ty};"))?;
        Err(ty.into())
    }
    fn init(&mut self, c: &str) -> Result<()> {
        if self.initialized.contains_key(c) {
            return Ok(());
        }
        self.charge(c.len() + 128)?;
        self.initialized.insert(c.into(), true);
        let p = self.parent(c).to_string();
        if !p.is_empty() {
            self.ensure(&p)?;
        }
        Ok(())
    }
    #[cfg(test)]
    pub fn invoke(&mut self, c: &str, name: &str, sig: &str, args: &[i64]) -> Result<i64> {
        self.steps = 4000000;
        self.exception = 0;
        self.ensure(c)?;
        self.call(c, name, sig, args, false)
    }
    fn call(&mut self, c: &str, name: &str, sig: &str, args: &[i64], virt: bool) -> Result<i64> {
        self.step(1)?;
        if self.depth >= 24 {
            return Err("stack depth limit".into());
        }
        self.depth += 1;
        let res = self.dispatch(c, name, sig, args, virt);
        self.depth -= 1;
        res
    }
    fn dispatch(
        &mut self,
        c: &str,
        name: &str,
        sig: &str,
        args: &[i64],
        virt: bool,
    ) -> Result<i64> {
        if name == "<clinit>" {
            self.init(c)?;
        }
        let target = if virt {
            self.obj(get(args, 0)?)?.class.as_str()
        } else {
            c
        };
        if let Some(code) = self.resolve_method(target, name, sig, virt) {
            return self.run(&code, args);
        }
        self.native(c, name, sig, args, virt)
    }
    fn resolve_method<'a>(
        &'a self,
        mut target: &'a str,
        name: &str,
        sig: &str,
        virt: bool,
    ) -> Option<Arc<Code>> {
        if target == "Landroid/support/v4/widget/DrawerLayout;" {
            return None;
        }
        for _ in 0..64 {
            if let Some(code) = self
                .apk
                .program
                .code
                .get(&format!("{target}.{name}{sig}"))
                .cloned()
            {
                return Some(code);
            }
            if !virt {
                break;
            }
            target = self.parent(target);
            if target.is_empty() {
                break;
            }
        }
        None
    }
    fn native(&mut self, c: &str, name: &str, sig: &str, args: &[i64], virt: bool) -> Result<i64> {
        if name == "<clinit>" || c == "Ljava/lang/Object;" && name == "<init>" {
            return Ok(0);
        }
        if c == "Ljava/lang/Object;" && matches!(name, "wait" | "notify" | "notifyAll") {
            return self.park(get(args, 0)?, name, args.get(1).copied().unwrap_or(0));
        }
        if c == "Landroid/support/v4/widget/DrawerLayout;" {
            return self.android(c, name, sig, args);
        }
        let mut base = if virt && c == "Ljava/lang/Object;" {
            self.obj(get(args, 0)?)?.class.as_str()
        } else {
            c
        };
        for _ in 0..64 {
            if !self.apk.program.supers.contains_key(base) {
                break;
            }
            base = self.parent(base);
        }
        let base = base.to_string();
        if base.starts_with("Landroid/")
            || base.starts_with("Ljava/util/concurrent/")
                && (base.contains("Executor") || base.contains("ThreadPool"))
            || matches!(
                base.as_str(),
                "Ljava/lang/Thread;"
                    | "Ljava/util/Timer;"
                    | "Ljava/util/TimerTask;"
                    | "Ljava/io/FileInputStream;"
                    | "Ljava/io/FileOutputStream;"
            )
        {
            return self.android(&base, name, sig, args);
        }
        self.java(&base, name, sig, args)
    }
    fn run(&mut self, code: &Arc<Code>, args: &[i64]) -> Result<i64> {
        if args.len() != code.ins {
            return Err("argument count".into());
        }
        let mut r = vec![0; code.regs];
        r[code.regs - code.ins..].copy_from_slice(args);
        self.execute(work::Frame {
            code: code.clone(),
            regs: r,
            pc: 0,
            result: 0,
        })
    }
    fn execute(&mut self, frame: work::Frame) -> Result<i64> {
        let work::Frame {
            code,
            regs: mut r,
            pc: mut p,
            mut result,
        } = frame;
        loop {
            if self.work.active() && (self.work.suspended || self.instructions >= self.work.until) {
                self.work.suspended = true;
                self.work.save(work::Frame {
                    code,
                    regs: r,
                    pc: p,
                    result,
                });
                return Err("worker suspended".into());
            }
            if let Some(n) = self.fast_ops(&code, &mut r, &mut p) {
                self.steps -= n;
                self.instructions = self.instructions.saturating_add(n as u64);
                continue;
            }
            self.step(1)?;
            self.instructions = self.instructions.saturating_add(1);
            let here = p;
            match self.instruction(&code, &mut r, &mut p, &mut result) {
                Ok(Some(x)) => return Ok(x),
                Ok(None) => (),
                Err(_) if self.work.suspended => continue,
                Err(e) => {
                    if self.exception == 0 {
                        return Err(e);
                    }
                    let mut caught = false;
                    'search: for t in &code.catches {
                        if (t.start..t.end).contains(&here) {
                            for (ty, addr) in &t.handlers {
                                self.step(1)?;
                                if ty.is_empty() || self.is(self.exception, ty)? {
                                    result = std::mem::take(&mut self.exception);
                                    p = *addr;
                                    caught = true;
                                    break 'search;
                                }
                            }
                        }
                    }
                    if !caught {
                        return Err(e);
                    }
                }
            }
        }
    }
    fn instruction(
        &mut self,
        code: &Code,
        r: &mut [i64],
        pc: &mut usize,
        result: &mut i64,
    ) -> Result<Option<i64>> {
        let w = &code.words;
        let d = self.apk.program.files.at(code.file)?;
        let p = *pc;
        let head = *w.at(p)?;
        let op = head & 255;
        let a = head >> 8;
        let x = a & 15;
        let y = a >> 4;
        let next = || w.at(p + 1).copied();
        let third = || w.at(p + 2).copied();
        *pc += 1;
        match op {
            0 if head == 0 => (),
            1 | 4 | 7 => put(r, x, get(r, y)?)?,
            2 | 5 | 8 => {
                put(r, a, get(r, next()?)?)?;
                *pc += 1
            }
            3 | 6 | 9 => {
                put(r, next()?, get(r, third()?)?)?;
                *pc += 2
            }
            10..=13 => put(r, a, *result)?,
            14 => return Ok(Some(0)),
            15..=17 => return Ok(Some(get(r, a)?)),
            18 => put(r, x, (head as i16 >> 12) as i64)?,
            19 | 22 => {
                put(r, a, next()? as i16 as i64)?;
                *pc += 1
            }
            20 | 23 => {
                put(r, a, pair(w, p + 1)? as i64)?;
                *pc += 2
            }
            21 | 25 => {
                put(
                    r,
                    a,
                    (next()? as i16 as i64) << if op == 21 { 16 } else { 48 },
                )?;
                *pc += 1
            }
            24 => {
                put(
                    r,
                    a,
                    (pair(w, p + 1)? as u32 as i64) | ((pair(w, p + 3)? as i64) << 32),
                )?;
                *pc += 4
            }
            26 | 27 => {
                let i = if op == 26 {
                    next()?
                } else {
                    pair(w, p + 1)? as u32 as usize
                };
                let key = (code.file, i);
                let value = if let Some(&v) = self.cache.literals.get(&key) {
                    v
                } else {
                    let s = d.strings.at(i)?.clone();
                    let v = self.literal(&s)?;
                    self.charge(64)?;
                    self.cache.literals.insert(key, v);
                    v
                };
                put(r, a, value)?;
                *pc += op - 25
            }
            28 => {
                let ty = d.types.at(next()?)?.clone();
                let id = self.class_object(&ty)?;
                put(r, a, id)?;
                *pc += 1
            }
            29 | 30 => {
                let id = get(r, a)?;
                if id == 0 {
                    return self.raise("NullPointerException");
                }
                if !self.work.monitor(id, op == 29)? {
                    *pc = p;
                }
            }
            31 | 32 => {
                let ty = d.types.at(next()?)?;
                let id = get(r, if op == 31 { a } else { y })?;
                let ok = self.is(id, ty)?;
                if op == 32 {
                    put(r, x, ok as i64)?
                } else if !ok && id != 0 {
                    let msg = format!("ClassCastException: {} to {ty}", self.obj(id)?.class);
                    self.exception = self.alloc("Ljava/lang/ClassCastException;")?;
                    return Err(msg);
                }
                *pc += 1
            }
            33 => {
                let id = get(r, y)?;
                if id == 0 {
                    return self.raise("NullPointerException");
                }
                put(r, x, self.obj(id)?.data.len() as i64)?
            }
            34 => {
                let ty = d.types.at(next()?)?.clone();
                self.ensure(&ty)?;
                put(r, a, self.alloc(&ty)?)?;
                *pc += 1
            }
            35..=37 => {
                let ty = d.types.at(next()?)?.clone();
                let mut data = if op == 35 {
                    vec![]
                } else {
                    arguments(w, p, r, op == 37)?
                };
                let n = if op == 35 {
                    get(r, y)? as i32
                } else {
                    data.len() as i32
                };
                if n < 0 {
                    return self.raise("NegativeArraySizeException");
                }
                self.charge(n as usize * 8)?;
                data.resize(n as usize, 0);
                let id = self.alloc(&ty)?;
                self.edit(id)?.data = data;
                if op == 35 {
                    put(r, x, id)?;
                    *pc += 1
                } else {
                    *result = id;
                    *pc += 2
                }
            }
            38 => {
                let q = jump(p, pair(w, p + 1)?)?;
                if *w.at(q)? != 0x300 {
                    return Err(BAD.into());
                }
                let width = *w.at(q + 1)?;
                let n = pair(w, q + 2)? as u32 as usize;
                if !matches!(width, 1 | 2 | 4 | 8) {
                    return Err(BAD.into());
                }
                self.step(n)?;
                let data = self.edit(get(r, a)?)?.data.get_mut(..n).ok_or(BAD)?;
                for (i, v) in data.iter_mut().enumerate() {
                    let mut val = 0i64;
                    for j in 0..width {
                        let k = i * width + j;
                        val |= ((w.at(q + 4 + k / 2)? >> (8 * (k % 2)) & 255) as i64) << (8 * j)
                    }
                    let shift = 64 - width * 8;
                    *v = val << shift >> shift
                }
                *pc += 2
            }
            39 => {
                let id = get(r, a)?;
                if id == 0 {
                    return self.raise("NullPointerException");
                }
                let e = self.obj(id)?.class.clone();
                self.exception = id;
                return Err(e);
            }
            40..=42 => {
                *pc = jump(
                    p,
                    match op {
                        40 => a as i8 as i32,
                        41 => next()? as i16 as i32,
                        _ => pair(w, p + 1)?,
                    },
                )?
            }
            43 | 44 => {
                let q = jump(p, pair(w, p + 1)?)?;
                let key = get(r, a)? as i32;
                let n = *w.at(q + 1)?;
                if *w.at(q)? != (op - 42) * 256 {
                    return Err(BAD.into());
                }
                *pc += 2;
                if op == 43 {
                    let i = key.wrapping_sub(pair(w, q + 2)?) as u32 as usize;
                    if i < n {
                        *pc = jump(p, pair(w, q + 4 + 2 * i)?)?
                    }
                } else {
                    for i in 0..n {
                        self.step(1)?;
                        if key == pair(w, q + 2 + 2 * i)? {
                            *pc = jump(p, pair(w, q + 2 + 2 * n + 2 * i)?)?;
                            break;
                        }
                    }
                }
            }
            45..=49 => {
                let b = next()?;
                let u = get(r, b & 255)?;
                let v = get(r, b >> 8)?;
                let ord = match op {
                    45 | 46 => math::float(u).partial_cmp(&math::float(v)),
                    47 | 48 => math::double(u).partial_cmp(&math::double(v)),
                    _ => Some(u.cmp(&v)),
                };
                put(
                    r,
                    a,
                    ord.map_or(if op % 2 == 1 { -1 } else { 1 }, |o| o as i64),
                )?;
                *pc += 1
            }
            50..=61 => {
                let (u, v) = if op < 56 {
                    (get(r, x)?, get(r, y)?)
                } else {
                    (get(r, a)?, 0)
                };
                let (u, v) = (u as i32, v as i32);
                if match (op - 50) % 6 {
                    0 => u == v,
                    1 => u != v,
                    2 => u < v,
                    3 => u >= v,
                    4 => u > v,
                    _ => u <= v,
                } {
                    *pc = jump(p, next()? as i16 as i32)?
                } else {
                    *pc += 1
                }
            }
            68..=81 => {
                let b = next()?;
                let id = get(r, b & 255)?;
                let i = get(r, b >> 8)? as usize;
                if id == 0 {
                    return self.raise("NullPointerException");
                }
                if i >= self.obj(id)?.data.len() {
                    return self.raise("ArrayIndexOutOfBoundsException");
                }
                if op < 75 {
                    put(r, a, self.obj(id)?.data[i])?
                } else {
                    self.edit(id)?.data[i] = get(r, a)?
                }
                *pc += 1
            }
            82..=95 => {
                let id = get(r, y)?;
                if id == 0 {
                    return self.raise("NullPointerException");
                }
                if let Some(slot) = *d.slots.at(next()?)? {
                    if op < 89 {
                        put(r, x, self.obj(id)?.slots.get(&slot).copied().unwrap_or(0))?
                    } else {
                        if !self.obj(id)?.slots.contains_key(&slot) {
                            self.charge(64)?
                        }
                        self.edit(id)?.slots.insert(slot, get(r, x)?);
                    }
                } else if op < 89 {
                    put(r, x, self.field(id, d.fields.at(next()?)?)?)?
                } else {
                    let f = d.fields.at(next()?)?.clone();
                    self.set(id, &f, get(r, x)?)?
                }
                *pc += 1
            }
            96..=109 => {
                let f = d.fields.at(next()?)?.clone();
                let c = f.split_once('.').ok_or(BAD)?.0;
                self.ensure(c)?;
                if op < 103 {
                    put(r, a, self.static_get(&f)?)?
                } else {
                    if !self.statics.contains_key(&*f) {
                        self.charge(128 + f.len())?
                    }
                    self.statics.insert(f.to_string(), get(r, a)?);
                }
                *pc += 1
            }
            110..=114 | 116..=120 => {
                let m = d.methods.at(next()?)?.clone();
                let args = arguments(w, p, r, op >= 116)?;
                let kind = if op >= 116 { op - 6 } else { op };
                if kind == 113 {
                    self.ensure(&m.class)?
                } else if get(&args, 0)? == 0 {
                    return self.raise("NullPointerException");
                }
                *pc += 2;
                *result =
                    self.indexed_call((code.file, next()?), &m, &args, kind == 110 || kind == 114)?;
            }
            123..=143 => put(r, x, math::unary(op, get(r, y)?))?,
            144..=226 => {
                let (dest, kind, l, h) = match op {
                    144..=175 => {
                        let b = next()?;
                        *pc += 1;
                        (a, op, get(r, b & 255)?, get(r, b >> 8)?)
                    }
                    176..=207 => (x, op - 32, get(r, x)?, get(r, y)?),
                    208..=215 => {
                        *pc += 1;
                        (x, op - 64, get(r, y)?, next()? as i16 as i64)
                    }
                    _ => {
                        *pc += 1;
                        (
                            a,
                            op - 72,
                            get(r, next()? & 255)?,
                            (next()? as i16 >> 8) as i64,
                        )
                    }
                };
                if (matches!(kind, 147 | 148) && h as i32 == 0)
                    || (matches!(kind, 158 | 159) && h == 0)
                {
                    return self.raise("ArithmeticException");
                }
                put(
                    r,
                    dest,
                    if matches!(op, 209 | 217) {
                        math::binary(kind, h, l)
                    } else {
                        math::binary(kind, l, h)
                    },
                )?
            }
            _ => return Err(format!("DEX opcode {op:#x} is not supported")),
        }
        Ok(None)
    }
    fn ensure(&mut self, c: &str) -> Result<()> {
        if !self.initialized.contains_key(c) {
            self.call(c, "<clinit>", "()V", &[], false)?;
        }
        Ok(())
    }
    fn static_get(&mut self, f: &str) -> Result<i64> {
        if let Some(&x) = self.statics.get(f) {
            return Ok(x);
        }
        if f == "Ljava/lang/Integer;.TYPE:Ljava/lang/Class;" {
            return self.class_object("I");
        }
        if f.starts_with("Landroid/graphics/Paint$Align;.LEFT:")
            || f.starts_with("Landroid/graphics/Paint$Style;.FILL_AND_STROKE:")
            || f.starts_with("Landroid/graphics/Shader$TileMode;.CLAMP:")
            || f.starts_with("Landroid/graphics/Shader$TileMode;.REPEAT:")
            || f.starts_with("Landroid/graphics/Paint$Align;.RIGHT:")
            || f.starts_with("Landroid/graphics/Paint$Align;.CENTER:")
            || f.starts_with("Landroid/graphics/Paint$Style;.FILL:")
            || f.starts_with("Landroid/graphics/Bitmap$Config;.RGB_565:")
            || f.starts_with("Landroid/graphics/Bitmap$Config;.ARGB_8888:")
            || f.starts_with("Landroid/graphics/Paint$Style;.STROKE:")
        {
            let (ty, name) = f.split_once('.').ok_or(BAD)?;
            let id = self.alloc(ty)?;
            self.edit(id)?.text = name.split_once(':').ok_or(BAD)?.0.into();
            self.statics.insert(f.into(), id);
            return Ok(id);
        }
        if f == "Landroid/os/Build$VERSION;.SDK_INT:I" {
            return Ok(21);
        }
        if f.starts_with("Ljava/util/concurrent/TimeUnit;.MILLISECONDS:") {
            let v = self.alloc("Ljava/util/concurrent/TimeUnit;")?;
            self.statics.insert(f.into(), v);
            return Ok(v);
        }
        if self
            .apk
            .program
            .supers
            .contains_key(f.split_once('.').ok_or(BAD)?.0)
        {
            return Ok(0);
        }
        Err(format!("{f} is not supported"))
    }
}
#[cfg(test)]
fn engine() -> Vm {
    Vm::new(Apk::read(include_bytes!("../tests/apps/Engine.apk").to_vec()).unwrap()).unwrap()
}
#[test]
fn engine_control() {
    let mut vm = engine();
    for (x, v) in [(1, 11), (0, -9), (10, 23), (1, 14)] {
        assert_eq!(vm.invoke("Ltest/Engine;", "run", "(I)J", &[x]), Ok(v))
    }
}
#[test]
fn limits() {
    for (name, limit) in [("array", "heap"), ("loop", "step"), ("recurse", "stack")] {
        assert!(
            engine()
                .invoke("Ltest/Engine;", name, "()I", &[])
                .unwrap_err()
                .contains(limit)
        )
    }
}
#[test]
fn java_core() {
    let mut vm = engine();
    let id = vm
        .invoke("Ltest/Core;", "run", "()Ljava/lang/String;", &[])
        .unwrap();
    assert_eq!(vm.text_of(id).unwrap(), "total 030");
}
