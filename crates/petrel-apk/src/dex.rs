// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
pub(super) trait At<T> {
    fn at(&self, i: usize) -> Result<&T>;
}
impl<T> At<T> for [T] {
    fn at(&self, i: usize) -> Result<&T> {
        self.get(i).ok_or_else(|| BAD.into())
    }
}
type Name = Arc<str>;
#[derive(Clone)]
pub(super) struct Method {
    pub class: Name,
    pub name: Name,
    pub sig: Name,
}
impl Method {
    pub fn key(&self, class: &str) -> String {
        format!("{class}.{}{}", self.name, self.sig)
    }
}
pub(super) struct Catch {
    pub start: usize,
    pub end: usize,
    pub handlers: Vec<(Name, usize)>,
}
pub(super) struct Code {
    pub file: usize,
    pub regs: usize,
    pub ins: usize,
    pub words: Vec<usize>,
    pub catches: Vec<Catch>,
}
#[derive(Default)]
pub(super) struct Dex {
    pub strings: Vec<Name>,
    pub types: Vec<Name>,
    pub fields: Vec<Name>,
    pub slots: Vec<Option<usize>>,
    pub methods: Vec<Method>,
}
#[derive(Default)]
pub(super) struct Program {
    declared: Map<Name>,
    pub files: Vec<Dex>,
    pub supers: Map<String>,
    pub interfaces: Map<Vec<Name>>,
    pub code: Map<Arc<Code>>,
    pub constants: Map<(i64, Option<Name>)>,
    left: usize,
}
fn leb(b: &[u8], p: &mut usize, signed: bool) -> Result<usize> {
    let mut x = 0u32;
    for shift in (0..35).step_by(7) {
        let a = b.byte(*p)?;
        *p += 1;
        x |= ((a & 127) as u32) << shift;
        if a < 128 {
            if signed && a & 64 != 0 && shift < 28 {
                x |= u32::MAX << (shift + 7)
            }
            return Ok(x as usize);
        }
    }
    Err(BAD.into())
}
fn indices(b: &[u8], p: usize, size: usize) -> Result<impl Iterator<Item = usize>> {
    let n = b.int(p)?;
    let start = b.int(p + 4)?;
    b.part(start, n * size)?;
    Ok((0..n).map(move |i| start + i * size))
}
fn list(b: &[u8], p: usize, types: &[Name]) -> Result<Vec<Name>> {
    let mut out = vec![];
    if p != 0 {
        let n = b.int(p)?;
        if n > 1024 {
            return Err(BAD.into());
        }
        for i in 0..n {
            out.push(types.at(b.word(p + 4 + i * 2)?)?.clone())
        }
    }
    Ok(out)
}
impl Program {
    pub fn read(files: &Map<Vec<u8>>) -> Result<Self> {
        let mut prog = Self {
            left: 96 << 20,
            ..Self::default()
        };
        for (name, b) in files {
            if let Some(s) = name
                .strip_prefix("classes")
                .and_then(|s| s.strip_suffix(".dex"))
                && s.bytes().all(|c| c.is_ascii_digit())
            {
                prog.parse(b).map_err(|e| format!("{name}: {e}"))?;
            }
        }
        let slots: BTreeMap<_, _> = prog
            .declared
            .keys()
            .enumerate()
            .map(|(i, k)| (k.as_str(), i))
            .collect();
        for d in &mut prog.files {
            for f in &mut d.fields {
                let (mut c, suffix) = f.split_once('.').ok_or(BAD)?;
                for _ in 0..64 {
                    if let Some(field) = prog.declared.get(&format!("{c}.{suffix}")) {
                        *f = field.clone();
                        break;
                    }
                    let Some(parent) = prog.supers.get(c) else {
                        break;
                    };
                    c = parent;
                }
                d.slots.push(slots.get(f.as_ref()).copied());
            }
        }
        Ok(prog)
    }
    fn spend(&mut self, n: usize) -> Result<()> {
        self.left = self.left.checked_sub(n).ok_or("DEX metadata limit")?;
        Ok(())
    }
    fn parse(&mut self, b: &[u8]) -> Result<()> {
        if b.part(0, 4)? != b"dex\n"
            || !matches!(
                b.part(4, 4)?,
                b"035\0" | b"036\0" | b"037\0" | b"038\0" | b"039\0" | b"040\0"
            )
            || b.int(32)? != b.len()
            || b.int(36)? != 112
            || b.int(40)? != 0x12345678
        {
            return Err("bad DEX header".into());
        }
        let mut d = Dex::default();
        for i in indices(b, 56, 4)? {
            let mut p = b.int(i)?;
            let n = leb(b, &mut p, false)?;
            if n > 1 << 20 {
                return Err(BAD.into());
            }
            self.spend(48 + n * 4)?;
            let mut units = Vec::new();
            for _ in 0..n {
                let a = b.byte(p)?;
                p += 1;
                let mut u = match a {
                    1..=127 => a,
                    192..=223 => a & 31,
                    224..=239 => a & 15,
                    _ => return Err(BAD.into()),
                } as u16;
                for _ in 0..usize::from(a >= 192) + usize::from(a >= 224) {
                    let t = b.byte(p)?;
                    p += 1;
                    if t & 192 != 128 {
                        return Err(BAD.into());
                    }
                    u = (u << 6) | (t & 63) as u16
                }
                units.push(u)
            }
            if b.byte(p)? != 0 {
                return Err(BAD.into());
            }
            d.strings.push(String::from_utf16_lossy(&units).into());
        }
        for i in indices(b, 64, 4)? {
            let t = d.strings.at(b.int(i)?)?;
            if t.len() > 1024 || t.is_empty() {
                return Err(BAD.into());
            }
            self.spend(32)?;
            d.types.push(t.clone())
        }
        let mut protos: Vec<Name> = vec![];
        for i in indices(b, 72, 12)? {
            d.strings.at(b.int(i)?)?;
            let mut s = String::from("(");
            for ty in list(b, b.int(i + 8)?, &d.types)? {
                s.push_str(&ty);
                if s.len() > 4096 {
                    return Err(BAD.into());
                }
            }
            s.push(')');
            s.push_str(d.types.at(b.int(i + 4)?)?);
            self.spend(48 + s.len())?;
            protos.push(s.into())
        }
        for i in indices(b, 80, 8)? {
            let c = d.types.at(b.word(i)?)?;
            let t = d.types.at(b.word(i + 2)?)?;
            let n = d.strings.at(b.int(i + 4)?)?;
            if n.len() > 1024 {
                return Err(BAD.into());
            }
            self.spend(64 + c.len() + t.len() + n.len())?;
            d.fields.push(format!("{c}.{n}:{t}").into())
        }
        for i in indices(b, 88, 8)? {
            let name = d.strings.at(b.int(i + 4)?)?.clone();
            if name.len() > 1024 {
                return Err(BAD.into());
            }
            self.spend(80)?;
            d.methods.push(Method {
                class: d.types.at(b.word(i)?)?.clone(),
                name,
                sig: protos.at(b.word(i + 2)?)?.clone(),
            })
        }
        for i in indices(b, 96, 32)? {
            let class = d.types.at(b.int(i)?)?;
            let sup = b.int(i + 8)?;
            let parent = if sup == u32::MAX as usize {
                ""
            } else {
                d.types.at(sup)?
            };
            let interfaces = list(b, b.int(i + 12)?, &d.types)?;
            self.spend(256 + class.len() * 2 + parent.len() + interfaces.len() * 16)?;
            if self
                .supers
                .insert(class.to_string(), parent.into())
                .is_some()
            {
                return Err("duplicate class".into());
            }
            self.interfaces.insert(class.to_string(), interfaces);
            let mut p = b.int(i + 24)?;
            if p == 0 {
                continue;
            }
            let mut counts = [0; 4];
            for n in &mut counts {
                *n = leb(b, &mut p, false)?
            }
            let mut v = b.int(i + 28)?;
            let values = if v == 0 { 0 } else { leb(b, &mut v, false)? };
            if values > counts[0] {
                return Err(BAD.into());
            }
            for (kind, count) in counts.into_iter().enumerate() {
                let mut idx = 0usize;
                for j in 0..count {
                    idx = idx.checked_add(leb(b, &mut p, false)?).ok_or(BAD)?;
                    leb(b, &mut p, false)?;
                    if kind < 2 {
                        let f = d.fields.at(idx)?;
                        self.spend(128 + f.len())?;
                        self.declared.insert(f.to_string(), f.clone());
                        if kind == 0 && j < values {
                            let h = b.byte(v)?;
                            v += 1;
                            let ty = h & 31;
                            let width = 1 + (h >> 5);
                            let mut x = 0i64;
                            let mut s = None;
                            if ty == 31 {
                                x = (h >> 5) as i64
                            } else if ty != 30 {
                                for k in 0..width {
                                    x |= (b.byte(v)? as i64) << (8 * k);
                                    v += 1
                                }
                                let shift = 64 - 8 * width;
                                match ty {
                                    0 | 2 | 4 | 6 => x = x << shift >> shift,
                                    3 => (),
                                    16 if width <= 4 => x <<= shift - 32,
                                    17 => x <<= shift,
                                    23 => s = Some(d.strings.at(x as usize)?.clone()),
                                    _ => return Err(format!("unsupported encoded value {ty}")),
                                }
                            }
                            self.spend(96 + f.len())?;
                            self.constants.insert(f.to_string(), (x, s));
                        }
                    } else {
                        let m = d.methods.at(idx)?;
                        let off = leb(b, &mut p, false)?;
                        if off != 0 {
                            let key = m.key(class);
                            self.spend(160 + key.len())?;
                            let code = self.body(b, off, &d)?;
                            self.code.insert(key, Arc::new(code));
                        }
                    }
                }
            }
        }
        self.files.push(d);
        Ok(())
    }
    fn body(&mut self, b: &[u8], p: usize, d: &Dex) -> Result<Code> {
        let regs = b.word(p)?;
        let ins = b.word(p + 2)?;
        let tries = b.word(p + 6)?;
        let n = b.int(p + 12)?;
        if ins > regs || regs > 8192 || n == 0 || n > 1 << 20 {
            return Err(BAD.into());
        }
        self.spend(n * 8 + tries * 64)?;
        let words: Vec<usize> = b
            .part(p + 16, n * 2)?
            .chunks_exact(2)
            .map(|a| u16::from_le_bytes([a[0], a[1]]) as usize)
            .collect();
        let start = p + 16 + 2 * (n + n % 2);
        let mut catches = vec![];
        for i in 0..tries {
            let q = start + 8 * i;
            let lo = b.int(q)?;
            let end = lo + b.word(q + 4)?;
            if end > n {
                return Err(BAD.into());
            }
            let mut h = start + 8 * tries + b.word(q + 6)?;
            let count = leb(b, &mut h, true)? as i32;
            let num = count.unsigned_abs() as usize;
            self.spend(32 * (num + 1))?;
            let mut handlers = vec![];
            for k in 0..num + usize::from(count <= 0) {
                let ty = if k == num {
                    "".into()
                } else {
                    d.types.at(leb(b, &mut h, false)?)?.clone()
                };
                let addr = leb(b, &mut h, false)?;
                if addr >= n {
                    return Err(BAD.into());
                }
                handlers.push((ty, addr))
            }
            catches.push(Catch {
                start: lo,
                end,
                handlers,
            })
        }
        verify(&words, &catches, d)?;
        Ok(Code {
            file: self.files.len(),
            regs,
            ins,
            words,
            catches,
        })
    }
}

// Validate boundaries before execution, including dead branches and switch tables.
fn verify(words: &[usize], catches: &[Catch], d: &Dex) -> Result<()> {
    let mut starts = vec![false; words.len()];
    let mut p = 0;
    let mut targets = vec![];
    let mut left = words.len().saturating_mul(4);
    while p < words.len() {
        let head = words[p];
        let op = head & 255;
        let second = || words.at(p + 1).copied();
        let wide = |i| -> Result<usize> { Ok(words.at(i)? | (words.at(i + 1)? << 16)) };
        let width = match op {
            0 if head != 0 => match head {
                256 => 4 + 2 * second()?,
                512 => 2 + 4 * second()?,
                768 if matches!(second()?, 1 | 2 | 4 | 8) => {
                    4 + (second()? * wide(p + 2)?).div_ceil(2)
                }
                _ => return Err("invalid DEX payload".into()),
            },
            0 | 1 | 4 | 7 | 10..=18 | 29 | 30 | 33 | 39 | 40 | 123..=143 | 176..=207 => 1,
            2
            | 5
            | 8
            | 19
            | 21
            | 22
            | 25
            | 26
            | 28
            | 31
            | 32
            | 34
            | 35
            | 41
            | 45..=61
            | 68..=109
            | 144..=175
            | 208..=226
            | 254
            | 255 => 2,
            3 | 6 | 9 | 20 | 23 | 27 | 36..=38 | 42..=44 | 110..=114 | 116..=120 | 252 | 253 => 3,
            250 | 251 => 4,
            24 => 5,
            _ => return Err(format!("invalid DEX opcode {op:#x}")),
        };
        if width > words.len() - p {
            return Err(BAD.into());
        }
        starts[p] = op != 0 || head == 0;
        let branch = |delta: i32| p.checked_add_signed(delta as isize).ok_or(BAD);
        match op {
            26 => {
                d.strings.at(second()?)?;
            }
            27 => {
                d.strings.at(wide(p + 1)?)?;
            }
            28 | 31 | 32 | 34..=37 => {
                d.types.at(second()?)?;
            }
            82..=109 => {
                d.fields.at(second()?)?;
            }
            110..=114 | 116..=120 | 250 | 251 => {
                d.methods.at(second()?)?;
            }
            40 => targets.push(branch((head >> 8) as i8 as i32)?),
            41 | 50..=61 => targets.push(branch(second()? as i16 as i32)?),
            42 => targets.push(branch(wide(p + 1)? as i32)?),
            38 | 43 | 44 => {
                let q = branch(wide(p + 1)? as i32)?;
                let expected = match op {
                    38 => 768,
                    43 => 256,
                    _ => 512,
                };
                if *words.at(q)? != expected || q % 2 != 0 {
                    return Err("wrong DEX payload".into());
                }
                if op != 38 {
                    let count = *words.at(q + 1)?;
                    left = left.checked_sub(count).ok_or("DEX switch limit")?;
                    let base = if op == 43 { q + 4 } else { q + 2 + count * 2 };
                    for i in 0..count {
                        targets.push(branch(wide(base + 2 * i)? as i32)?)
                    }
                }
            }
            _ => (),
        }
        p += width;
    }
    for t in catches {
        targets.push(t.start);
        if t.end != words.len() {
            targets.push(t.end)
        }
        targets.extend(t.handlers.iter().map(|h| h.1));
    }
    if targets.iter().any(|&i| starts.get(i) != Some(&true)) {
        return Err("invalid DEX branch".into());
    }
    Ok(())
}
#[test]
fn instruction_bounds() {
    let d = Dex::default();
    for code in [
        &[0x18, 1, 2][..],
        &[0x0228, 0x13, 0x000e],
        &[0x2b, 3, 0, 0x0100],
        &[0x71, 0, 0],
        &[0x00ff],
        &[0x0300, 8, 65535, 65535],
    ] {
        assert!(verify(code, &[], &d).is_err());
    }
}
#[test]
fn damaged_tables() {
    let mut files = zip(include_bytes!("../tests/apps/Engine.apk")).unwrap();
    let mut bytes = files.remove("classes.dex").unwrap();
    for i in (32..112).step_by(4) {
        let saved = bytes[i..i + 4].to_vec();
        bytes[i..i + 4].fill(0xff);
        let mut p = Program {
            left: 16 << 20,
            ..Program::default()
        };
        let _ = p.parse(&bytes);
        bytes[i..i + 4].copy_from_slice(&saved)
    }
}
#[test]
fn mutations() {
    let mut state = 1234567u32;
    for fixture in [
        include_bytes!("../tests/apps/Target.apk").as_slice(),
        include_bytes!("../tests/apps/Counter.apk").as_slice(),
    ] {
        let dex = zip(fixture).unwrap().remove("classes.dex").unwrap();
        for i in 0..1500 {
            state = state.wrapping_mul(1664525).wrapping_add(1013904223);
            let mut data = if i % 2 == 0 {
                fixture.to_vec()
            } else {
                dex.clone()
            };
            let pos = state as usize % data.len();
            data[pos] ^= 1 << (state >> 29);
            if i % 2 == 0 {
                let _ = Apk::read(data);
            } else {
                let mut p = Program {
                    left: 16 << 20,
                    ..Program::default()
                };
                let _ = p.parse(&data);
            }
        }
    }
}
