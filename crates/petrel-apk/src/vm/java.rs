// SPDX-License-Identifier: GPL-3.0-or-later
mod date;
mod json;
mod pattern;
use super::{math::*, *};

pub(super) fn missing<T>(c: &str, n: &str, s: &str) -> Result<T> {
    Err(format!(
        "{}.{n}{s} is not supported",
        c.trim_start_matches('L').trim_end_matches(';')
    ))
}
fn decimal(n: f64) -> String {
    if n.is_finite() && n.fract() == 0.0 {
        format!("{n:.1}")
    } else {
        n.to_string()
    }
}
impl Vm {
    pub(super) fn text_of(&self, id: i64) -> Result<String> {
        if id == 0 {
            return Ok("null".into());
        }
        let o = self.obj(id)?;
        let v = *o.fields.get("value").unwrap_or(&0);
        Ok(match o.class.as_str() {
            "Ljava/lang/Integer;"
            | "Ljava/lang/Long;"
            | "Ljava/lang/Short;"
            | "Ljava/lang/Byte;" => v.to_string(),
            "Ljava/lang/Double;" => decimal(double(v)),
            "Ljava/lang/Float;" => decimal(float(v) as f64),
            "Ljava/lang/Boolean;" => (v != 0).to_string(),
            "Ljava/lang/Character;" => char::from_u32(v as u32).unwrap_or('�').into(),
            _ => o.text.clone(),
        })
    }
    fn show(&self, sig: &str, v: i64) -> Result<String> {
        Ok(match sig.as_bytes().get(1) {
            Some(b'D') => decimal(double(v)),
            Some(b'F') => float(v).to_string(),
            Some(b'Z') => (v != 0).to_string(),
            Some(b'C') => char::from_u32(v as u32).unwrap_or('�').into(),
            Some(b'L' | b'[') => self.text_of(v)?,
            _ => v.to_string(),
        })
    }
    pub(super) fn format_args(&mut self, fmt: i64, arr: i64) -> Result<i64> {
        let pattern = self.text_of(fmt)?;
        let mut chars = pattern.chars();
        let mut i = 0;
        let mut out = String::new();
        while let Some(mut c) = chars.next() {
            if c != '%' {
                out.push(c);
                continue;
            }
            c = chars.next().ok_or(BAD)?;
            if c == '%' {
                out.push('%');
                continue;
            }
            let zero = c == '0';
            let mut width = 0usize;
            while let Some(n) = c.to_digit(10) {
                width = width * 10 + n as usize;
                if width > 1024 {
                    return Err("format width limit".into());
                }
                c = chars.next().ok_or(BAD)?
            }
            if c == '$' {
                i = width.checked_sub(1).ok_or(BAD)?;
                width = 0;
                c = chars.next().ok_or(BAD)?;
            }
            let mut places = 6;
            if c == '.' {
                places = chars.next().and_then(|v| v.to_digit(10)).ok_or(BAD)? as usize;
                c = chars.next().ok_or(BAD)?
            }
            let id = get(&self.obj(arr)?.data, i)?;
            i += 1;
            let s = match c {
                's' | 'd' => self.text_of(id)?,
                'f' => format!("{:.*}", places, double(self.field(id, "value")?)),
                _ => return Err(format!("String.format %{c} unsupported")),
            };
            self.charge(width + s.len())?;
            if zero {
                out.push_str(&format!("{s:0>width$}"))
            } else {
                out.push_str(&format!("{s:>width$}"))
            }
        }
        self.string(&out)
    }
    fn array_tree(&mut self, ty: &str, dims: &[i64]) -> Result<i64> {
        let len = get(dims, 0)? as i32;
        if len < 0 {
            return self.raise("NegativeArraySizeException");
        }
        self.step(len as usize)?;
        self.charge(len as usize * 8)?;
        let out = self.alloc(&format!("{}{ty}", "[".repeat(dims.len())))?;
        let mut data = vec![0; len as usize];
        if dims.len() > 1 {
            for slot in &mut data {
                *slot = self.array_tree(ty, &dims[1..])?;
            }
        }
        self.edit(out)?.data = data;
        Ok(out)
    }
    pub(super) fn java(&mut self, c: &str, n: &str, s: &str, args: &[i64]) -> Result<i64> {
        let arg = |i| get(args, i);
        let id = args.first().copied().unwrap_or(0);
        let a = || arg(1);
        let b = || arg(2);
        match (c, n) {
            ("Ljava/lang/String;", "toCharArray") => {
                let text = self.text_of(id)?;
                self.charge(text.len() * 8)?;
                let v = self.alloc("[C")?;
                self.edit(v)?.data = text.encode_utf16().map(i64::from).collect();
                Ok(v)
            }
            ("Ljava/lang/String;", "<init>") if s == "([C)V" => {
                self.charge(self.obj(a()?)?.data.len() * 3)?;
                let units: Vec<_> = self.obj(a()?)?.data.iter().map(|&v| v as u16).collect();
                self.edit(id)?.text = String::from_utf16_lossy(&units);
                Ok(0)
            }
            ("Ljava/lang/Character;", "isLetter") => {
                Ok(char::from_u32(id as u32).is_some_and(char::is_alphabetic) as i64)
            }
            ("Lorg/json/JSONArray;", _) => self.json_array(n, s, args),
            ("Ljava/util/GregorianCalendar;", _) => self.dates("Ljava/util/Calendar;", n, s, args),
            (
                "Ljava/io/BufferedReader;"
                | "Ljava/io/InputStreamReader;"
                | "Ljava/io/InputStream;",
                _,
            ) => self.reader(c, n, s, args),
            ("Ljava/lang/System;", "getProperty") if self.text_of(id)? == "line.separator" => {
                self.string("\n")
            }
            ("Ljava/lang/reflect/Array;", "newInstance")
                if s.ends_with(";[I)Ljava/lang/Object;") =>
            {
                let dims = &self.obj(a()?)?.data;
                if dims.len() > 8 {
                    return Err("array dimensions limit".into());
                }
                self.array_tree(&self.text_of(id)?, &dims.clone())
            }
            (_, "clone") if c.starts_with('[') => {
                self.charge(self.obj(id)?.data.len() * 8)?;
                let out = self.alloc(c)?;
                self.edit(out)?.data = self.obj(id)?.data.clone();
                Ok(out)
            }
            ("Ljava/util/Random;", "nextGaussian") => {
                let u = float(self.java(c, "nextFloat", "()F", args)?) as f64;
                let v = float(self.java(c, "nextFloat", "()F", args)?) as f64;
                Ok(wide(
                    (-2. * (1. - u).ln()).sqrt() * (std::f64::consts::TAU * v).cos(),
                ))
            }
            ("Ljava/util/StringTokenizer;", "<init>") if args.len() == 3 => {
                let text = self.text_of(a()?)?;
                let sep = self.text_of(b()?)?;
                self.step(text.len().saturating_mul(sep.len().max(1)))?;
                for part in text.split(|c| sep.contains(c)).filter(|x| !x.is_empty()) {
                    self.charge(16)?;
                    let v = self.string(part)?;
                    self.edit(id)?.data.push(v);
                }
                Ok(0)
            }
            ("Ljava/util/StringTokenizer;", "hasMoreElements" | "nextToken") => {
                let pos = self.field(id, "pos")? as usize;
                let data = &self.obj(id)?.data;
                if n == "hasMoreElements" {
                    return Ok((pos < data.len()) as i64);
                }
                let v = get(data, pos)?;
                self.set(id, "pos", pos as i64 + 1)?;
                Ok(v)
            }
            ("Ljava/lang/Double;", "isNaN") => Ok(double(id).is_nan() as i64),
            ("Ljava/util/Collections;" | "Ljava/util/Arrays;", "sort")
                if args.len() == 1 || s.contains("Comparator;") && args.len() == 2 =>
            {
                self.sort(id, args.get(1).copied().unwrap_or(0))
            }
            ("Ljava/util/List;" | "Ljava/util/ArrayList;", "sort") => self.sort(id, a()?),
            ("Ljava/util/regex/Pattern;" | "Ljava/util/regex/Matcher;", _) => {
                self.regex(c, n, s, args)
            }
            ("Ljava/util/Objects;", "requireNonNull") => {
                if id == 0 {
                    self.raise("NullPointerException")
                } else {
                    Ok(id)
                }
            }
            ("Ljava/lang/Enum;", "<init>") => {
                self.set(id, "name", a()?)?;
                self.set(id, "ordinal", b()?)?;
                Ok(0)
            }
            ("Ljava/lang/Enum;", "ordinal" | "name") => self.field(id, n),
            ("Ljava/lang/ref/WeakReference;", "<init>") => self.set(id, "target", a()?).map(|_| 0),
            ("Ljava/lang/ref/WeakReference;" | "Ljava/lang/ref/Reference;", "get") => {
                self.field(id, "target")
            }
            ("Ljava/lang/Object;", "hashCode") => Ok(id),
            ("Ljava/lang/Object;", "getClass") => {
                let ty = self.obj(id)?.class.clone();
                let k = self.alloc("Ljava/lang/Class;")?;
                self.charge(ty.len())?;
                self.edit(k)?.text = ty;
                Ok(k)
            }
            ("Ljava/lang/Class;", "getName" | "getSimpleName") => {
                let t = self.text_of(id)?;
                let t = t
                    .trim_start_matches('L')
                    .trim_end_matches(';')
                    .replace('/', ".");
                self.string(if n == "getName" {
                    &t
                } else {
                    t.rsplit('.').next().ok_or(BAD)?
                })
            }
            ("Ljava/lang/String;", "format") => {
                let i = usize::from(s.starts_with("(Ljava/util/Locale;"));
                self.format_args(arg(i)?, arg(i + 1)?)
            }
            ("Ljava/lang/String;", "valueOf") => self.string(&self.show(s, id)?),
            (
                "Ljava/lang/String;" | "Ljava/lang/StringBuilder;" | "Ljava/lang/StringBuffer;",
                "<init>",
            ) => {
                if s.starts_with("(L") {
                    let t = self.text_of(a()?)?;
                    self.charge(t.len())?;
                    self.edit(id)?.text = t
                } else if s != "()V" && s != "(I)V" {
                    return missing(c, n, s);
                }
                Ok(0)
            }
            ("Ljava/lang/StringBuilder;" | "Ljava/lang/StringBuffer;", "append") => {
                let t = self.show(s, a()?)?;
                self.charge(t.len() * 2)?;
                self.edit(id)?.text.push_str(&t);
                Ok(id)
            }
            (
                "Ljava/lang/String;"
                | "Ljava/lang/StringBuilder;"
                | "Ljava/lang/CharSequence;"
                | "Ljava/lang/StringBuffer;",
                _,
            ) => {
                let t = self.text_of(id)?;
                self.step(t.len() / 64)?;
                match n {
                    "toString" => {
                        if c == "Ljava/lang/String;" {
                            Ok(id)
                        } else {
                            self.string(&t)
                        }
                    }
                    "length" => Ok(t.encode_utf16().count() as i64),
                    "isEmpty" => Ok(t.is_empty() as i64),
                    "charAt" => Ok(t.encode_utf16().nth(a()? as usize).ok_or(BAD)? as i64),
                    "substring" | "subSequence" => {
                        let v = t.encode_utf16().collect::<Vec<_>>();
                        let end = if args.len() > 2 {
                            b()? as usize
                        } else {
                            v.len()
                        };
                        self.string(&String::from_utf16_lossy(
                            v.get(a()? as usize..end).ok_or(BAD)?,
                        ))
                    }
                    "trim" => self.string(t.trim()),
                    "toLowerCase" => self.string(&t.to_lowercase()),
                    "toUpperCase" => self.string(&t.to_uppercase()),
                    "equals" => Ok((a()? != 0
                        && self.obj(a()?)?.class == c
                        && t == self.text_of(a()?)?) as i64),
                    "equalsIgnoreCase" => Ok(t.eq_ignore_ascii_case(&self.text_of(a()?)?) as i64),
                    "startsWith" => Ok(t.starts_with(&self.text_of(a()?)?) as i64),
                    "endsWith" => Ok(t.ends_with(&self.text_of(a()?)?) as i64),
                    "contains" => Ok(t.contains(&self.text_of(a()?)?) as i64),
                    "indexOf" => Ok(t
                        .find(&self.text_of(a()?)?)
                        .map_or(-1, |i| t[..i].encode_utf16().count() as i64)),
                    "concat" => self.string(&(t + &self.text_of(a()?)?)),
                    "hashCode" => Ok(t
                        .encode_utf16()
                        .fold(0i32, |h, u| h.wrapping_mul(31).wrapping_add(u as i32))
                        as i64),
                    "compareTo" => Ok(t.cmp(&self.text_of(a()?)?) as i64),
                    "matches" => self.regex(c, n, s, args),
                    _ => missing(c, n, s),
                }
            }
            (
                "Ljava/lang/Integer;"
                | "Ljava/lang/Long;"
                | "Ljava/lang/Double;"
                | "Ljava/lang/Float;"
                | "Ljava/lang/Boolean;"
                | "Ljava/lang/Byte;"
                | "Ljava/lang/Short;"
                | "Ljava/lang/Character;"
                | "Ljava/lang/Number;",
                _,
            ) => {
                let parse = |vm: &mut Self, v| -> Result<i64> {
                    let text = vm.text_of(v)?;
                    let value = match c {
                        "Ljava/lang/Integer;" => text.parse::<i32>().ok().map(i64::from),
                        "Ljava/lang/Long;" => text.parse::<i64>().ok(),
                        "Ljava/lang/Double;" => text.trim().parse::<f64>().ok().map(wide),
                        "Ljava/lang/Float;" => text.trim().parse::<f32>().ok().map(bits),
                        "Ljava/lang/Boolean;" => Some(text.eq_ignore_ascii_case("true") as i64),
                        _ => return missing(c, n, s),
                    };
                    match value {
                        Some(x) => Ok(x),
                        None => vm.raise("NumberFormatException"),
                    }
                };
                match n {
                    "compareTo" if c == "Ljava/lang/Integer;" => {
                        Ok(self.field(id, "value")?.cmp(&self.field(a()?, "value")?) as i64)
                    }
                    "parseInt" | "parseLong" | "parseDouble" | "parseFloat" | "parseBoolean"
                        if args.len() == 1 =>
                    {
                        parse(self, id)
                    }
                    "valueOf" | "<init>" => {
                        let v = if n == "valueOf" { id } else { a()? };
                        let v = if s.starts_with("(L") {
                            parse(self, v)?
                        } else {
                            v
                        };
                        let obj = if n == "valueOf" { self.alloc(c)? } else { id };
                        self.set(obj, "value", v)?;
                        Ok(obj)
                    }
                    "toString" => self.string(&if args.len() == 1 && s.starts_with("()") {
                        self.text_of(id)?
                    } else {
                        self.show(s, id)?
                    }),
                    "intValue" | "longValue" | "doubleValue" | "floatValue" | "booleanValue"
                    | "charValue" | "byteValue" | "shortValue" => self.field(id, "value"),
                    "compare" => Ok(id.cmp(&a()?) as i64),
                    _ => missing(c, n, s),
                }
            }
            ("Ljava/lang/Math;" | "Ljava/lang/StrictMath;", _) => {
                if s.starts_with("(D") || s.starts_with("(F") {
                    let f = s.starts_with("(F");
                    let real = |v| if f { float(v) as f64 } else { double(v) };
                    let v = real(id);
                    let w = || arg(if f { 1 } else { 2 }).map(real);
                    let out = match n {
                        "abs" => v.abs(),
                        "sqrt" => v.sqrt(),
                        "hypot" => v.hypot(w()?),
                        "pow" => v.powf(w()?),
                        "sin" => v.sin(),
                        "cos" => v.cos(),
                        "tan" => v.tan(),
                        "log" => v.ln(),
                        "log10" => v.log10(),
                        "floor" => v.floor(),
                        "ceil" => v.ceil(),
                        "round" => return Ok((v + 0.5).floor() as i64),
                        "min" => v.min(w()?),
                        "max" => v.max(w()?),
                        _ => return missing(c, n, s),
                    };
                    Ok(if f { bits(out as f32) } else { wide(out) })
                } else {
                    let w = || arg(if s.starts_with("(J") { 2 } else { 1 });
                    match n {
                        "abs" => Ok(id.wrapping_abs()),
                        "min" => Ok(id.min(w()?)),
                        "max" => Ok(id.max(w()?)),
                        _ => missing(c, n, s),
                    }
                }
            }
            ("Ljava/lang/System;", "currentTimeMillis") => Ok(self.now),
            ("Ljava/lang/System;", "nanoTime") => Ok(self.now.wrapping_mul(1000000)),
            ("Ljava/lang/System;", "arraycopy") => {
                let len = arg(4)? as usize;
                self.step(len)?;
                let i = a()? as usize;
                let j = arg(3)? as usize;
                let src = self
                    .obj(id)?
                    .data
                    .get(i..i.checked_add(len).ok_or(BAD)?)
                    .ok_or(BAD)?
                    .to_vec();
                self.edit(b()?)?
                    .data
                    .get_mut(j..j.checked_add(len).ok_or(BAD)?)
                    .ok_or(BAD)?
                    .copy_from_slice(&src);
                Ok(0)
            }
            ("Ljava/util/Random;", "<init>") => self
                .set(
                    id,
                    "seed",
                    (args.get(1).copied().unwrap_or(self.now) ^ 0x5deece66d) & 0xffffffffffff,
                )
                .map(|_| 0),
            ("Ljava/util/Random;", "nextInt" | "nextFloat" | "nextBoolean") => {
                let seed = self
                    .field(id, "seed")?
                    .wrapping_mul(0x5deece66d)
                    .wrapping_add(11)
                    & 0xffffffffffff;
                self.set(id, "seed", seed)?;
                match n {
                    "nextFloat" => Ok(bits((seed >> 24) as f32 / 16777216.0)),
                    "nextBoolean" => Ok(seed >> 47),
                    _ if args.len() == 1 => Ok((seed >> 16) as i32 as i64),
                    _ => {
                        let limit = a()? as i32;
                        if limit <= 0 {
                            return self.raise("IllegalArgumentException");
                        }
                        Ok((seed >> 17) % limit as i64)
                    }
                }
            }
            (
                "Ljava/util/Date;"
                | "Ljava/util/Calendar;"
                | "Ljava/text/SimpleDateFormat;"
                | "Ljava/text/DateFormat;",
                _,
            ) => self.dates(c, n, s, args),
            ("Ljava/util/Locale;", "getDefault") => self.alloc(c),
            ("Ljava/util/Locale;", "getLanguage") => self.string("en"),
            ("Ljava/util/Arrays;", "asList") => {
                let obj = self.alloc("Ljava/util/ArrayList;")?;
                self.charge(self.obj(id)?.data.len() * 8)?;
                self.edit(obj)?.data = self.obj(id)?.data.clone();
                Ok(obj)
            }
            ("Ljava/util/Arrays;", "fill") if args.len() == 2 => {
                self.step(self.obj(id)?.data.len())?;
                self.edit(id)?.data.fill(a()?);
                Ok(0)
            }
            ("Ljava/util/Collections;", "reverse") => {
                self.step(self.obj(id)?.data.len())?;
                self.edit(id)?.data.reverse();
                Ok(0)
            }
            (
                "Ljava/util/ArrayDeque;"
                | "Ljava/util/concurrent/ConcurrentSkipListMap;"
                | "Ljava/util/concurrent/ConcurrentNavigableMap;"
                | "Ljava/util/concurrent/LinkedBlockingDeque;"
                | "Ljava/util/Deque;"
                | "Ljava/util/NavigableSet;"
                | "Ljava/util/ArrayList;"
                | "Ljava/util/LinkedList;"
                | "Ljava/util/concurrent/CopyOnWriteArrayList;"
                | "Ljava/util/List;"
                | "Ljava/util/Collection;"
                | "Ljava/util/HashSet;"
                | "Ljava/util/Set;"
                | "Ljava/util/HashMap;"
                | "Ljava/util/WeakHashMap;"
                | "Ljava/util/LinkedHashMap;"
                | "Ljava/util/TreeMap;"
                | "Ljava/util/Map;"
                | "Ljava/util/Iterator;"
                | "Ljava/lang/Iterable;",
                _,
            ) => self.collection(id, c, n, s, args),
            (_, "<init>") if c.starts_with("Ljava/lang/") && c.ends_with("Exception;") => {
                if args.len() > 1 {
                    self.set(id, "message", a()?)?
                }
                Ok(0)
            }
            (_, "equals") if c == "Ljava/lang/Object;" => Ok((id == a()?) as i64),
            _ => missing(c, n, s),
        }
    }
    fn collection(&mut self, id: i64, c: &str, n: &str, s: &str, args: &[i64]) -> Result<i64> {
        let a = || get(args, 1);
        let b = || get(args, 2);
        let class = &self.obj(id)?.class;
        let map = class.ends_with("Map;");
        let set = class.ends_with("Set;");
        let stride = if map { 2 } else { 1 };
        let len = self.obj(id)?.data.len();
        let mut index = None;
        if matches!(n, "put" | "contains" | "containsKey" | "indexOf")
            || map && n == "get"
            || set && n == "add"
            || n == "remove" && !s.starts_with("(I")
        {
            let key = a()?;
            for i in (0..len).step_by(stride) {
                self.step(1)?;
                let other = get(&self.obj(id)?.data, i)?;
                if key == other
                    || key != 0
                        && other != 0
                        && self.obj(key)?.class == self.obj(other)?.class
                        && matches!(
                            self.obj(key)?.class.as_str(),
                            "Ljava/lang/String;" | "Ljava/lang/Integer;" | "Ljava/lang/Long;"
                        )
                        && self.text_of(key)? == self.text_of(other)?
                {
                    index = Some(i);
                    break;
                }
            }
        }
        match n {
            "<init>" if s == "(Ljava/util/Collection;)V" => {
                self.charge(self.obj(a()?)?.data.len() * 8)?;
                self.edit(id)?.data = self.obj(a()?)?.data.clone();
                Ok(0)
            }
            "<init>" if s == "()V" || s == "(I)V" => Ok(0),
            "addAll" => {
                let source = a()?;
                let n = self.obj(source)?.data.len();
                self.charge(n * 16)?;
                self.step(n)?;
                let values = self.obj(source)?.data.clone();
                self.edit(id)?.data.extend(values);
                Ok((n != 0) as i64)
            }
            "push" | "addFirst" => {
                self.step(len)?;
                self.charge(16)?;
                self.edit(id)?.data.insert(0, a()?);
                Ok(0)
            }
            "peek" if len == 0 => Ok(0),
            "peek" => get(&self.obj(id)?.data, 0),
            "pop" | "removeFirst" | "removeLast" | "getLast" | "peekFirst" => {
                if len == 0 && n == "peekFirst" {
                    return Ok(0);
                }
                let i = if n == "pop" || n.ends_with("First") {
                    0
                } else {
                    len.saturating_sub(1)
                };
                let val = get(&self.obj(id)?.data, i)?;
                if n == "pop" || n.starts_with("remove") {
                    self.step(len - i)?;
                    self.edit(id)?.data.remove(i);
                }
                Ok(val)
            }
            "toArray" if args.len() == 2 => {
                self.charge(8 * len)?;
                let ty = self.obj(a()?)?.class.clone();
                let result = if self.obj(a()?)?.data.len() >= len {
                    a()?
                } else {
                    self.alloc(&ty)?
                };
                let data = self.obj(id)?.data.clone();
                let dst = &mut self.edit(result)?.data;
                if dst.len() > len {
                    dst[..len].copy_from_slice(&data);
                    dst[len] = 0;
                } else {
                    *dst = data
                }
                Ok(result)
            }
            "ceilingKey" | "navigableKeySet" | "descendingKeySet" | "values" if map => {
                self.step(len.saturating_mul(16))?;
                self.charge(len * 16)?;
                let mut entries = vec![];
                for pair in self.obj(id)?.data.chunks_exact(2) {
                    entries.push((self.field(pair[0], "value")?, pair[0], pair[1]));
                }
                entries.sort_unstable();
                if n == "ceilingKey" {
                    let k = self.field(a()?, "value")?;
                    return Ok(entries.into_iter().find(|p| p.0 >= k).map_or(0, |p| p.1));
                }
                if n == "descendingKeySet" {
                    entries.reverse()
                }
                let v = self.alloc(if n == "values" {
                    "Ljava/util/Collection;"
                } else {
                    "Ljava/util/NavigableSet;"
                })?;
                self.edit(v)?.data = entries
                    .into_iter()
                    .map(|p| if n == "values" { p.2 } else { p.1 })
                    .collect();
                Ok(v)
            }
            "size" => Ok((len / stride) as i64),
            "isEmpty" => Ok((len == 0) as i64),
            "clear" => {
                self.edit(id)?.data.clear();
                Ok(0)
            }
            "add" | "addLast" if !map && args.len() == 2 => {
                if index.is_some() {
                    return Ok(0);
                }
                self.charge(32)?;
                self.edit(id)?.data.push(a()?);
                Ok(1)
            }
            "put" if map => {
                if let Some(i) = index {
                    let old = get(&self.obj(id)?.data, i + 1)?;
                    put(&mut self.edit(id)?.data, i + 1, b()?)?;
                    Ok(old)
                } else {
                    self.charge(48)?;
                    self.edit(id)?.data.extend([a()?, b()?]);
                    Ok(0)
                }
            }
            "get" if map => index.map_or(Ok(0), |i| get(&self.obj(id)?.data, i + 1)),
            "get" => get(&self.obj(id)?.data, a()? as usize),
            "set" => {
                let i = a()? as usize;
                let old = get(&self.obj(id)?.data, i)?;
                put(&mut self.edit(id)?.data, i, b()?)?;
                Ok(old)
            }
            "contains" | "containsKey" => Ok(index.is_some() as i64),
            "indexOf" => Ok(index.map_or(-1, |i| i as i64)),
            "remove" => {
                let by_index = s.starts_with("(I");
                let Some(i) = (if by_index { Some(a()? as usize) } else { index }) else {
                    return Ok(0);
                };
                self.step(len)?;
                let v = get(&self.obj(id)?.data, i)?;
                self.edit(id)?.data.remove(i);
                if map {
                    get(&self.obj(id)?.data, i)?;
                    Ok(self.edit(id)?.data.remove(i))
                } else if by_index {
                    Ok(v)
                } else {
                    Ok(1)
                }
            }
            "iterator" => {
                let it = self.alloc("Ljava/util/Iterator;")?;
                self.set(it, "list", id)?;
                Ok(it)
            }
            "hasNext" | "next" => {
                let list = self.field(id, "list")?;
                let i = self.field(id, "index")? as usize;
                if n == "hasNext" {
                    return Ok((i < self.obj(list)?.data.len()) as i64);
                }
                let value = get(&self.obj(list)?.data, i)?;
                self.set(id, "index", i as i64 + 1)?;
                Ok(value)
            }
            _ => missing(c, n, s),
        }
    }
}
impl Vm {
    // Sorting a snapshot keeps a comparator callback from invalidating the indices.
    fn sort(&mut self, id: i64, comparator: i64) -> Result<i64> {
        let len = self.obj(id)?.data.len();
        self.step(len)?;
        let mut values = self.obj(id)?.data.clone();
        let primitive = matches!(
            self.obj(id)?.class.as_str(),
            "[I" | "[J" | "[B" | "[S" | "[C"
        );
        for i in 1..len {
            let mut j = i;
            while j > 0 {
                self.step(1)?;
                let (a, b) = (values[j - 1], values[j]);
                let swap = if comparator != 0 {
                    self.call(
                        "Ljava/util/Comparator;",
                        "compare",
                        "(Ljava/lang/Object;Ljava/lang/Object;)I",
                        &[comparator, a, b],
                        true,
                    )? > 0
                } else if primitive {
                    a > b
                } else {
                    match self.obj(a)?.class.as_str() {
                        "Ljava/lang/String;" => self.obj(a)?.text > self.obj(b)?.text,
                        "Ljava/lang/Integer;" | "Ljava/lang/Long;" => {
                            self.field(a, "value")? > self.field(b, "value")?
                        }
                        _ => {
                            self.call(
                                "Ljava/lang/Comparable;",
                                "compareTo",
                                "(Ljava/lang/Object;)I",
                                &[a, b],
                                true,
                            )? > 0
                        }
                    }
                };
                if !swap {
                    break;
                }
                values.swap(j - 1, j);
                j -= 1;
            }
        }
        if self.obj(id)?.data.len() != len {
            return self.raise("ConcurrentModificationException");
        }
        self.edit(id)?.data = values;
        Ok(0)
    }
}
