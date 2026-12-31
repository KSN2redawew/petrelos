// SPDX-License-Identifier: GPL-3.0-or-later
#![forbid(unsafe_code)]
mod dex;
mod vm;
use std::{collections::BTreeMap, sync::Arc};
pub use vm::android::{App, Draw, Measure, Screen, Store, Touch};
pub type Error = String;
type Result<T> = std::result::Result<T, Error>;
type Map<T> = BTreeMap<String, T>;
const BAD: &str = "invalid or truncated input";
trait Read {
    fn part(&self, i: usize, n: usize) -> Result<&[u8]>;
    fn byte(&self, i: usize) -> Result<u8> {
        Ok(self.part(i, 1)?[0])
    }
    fn word(&self, i: usize) -> Result<usize> {
        Ok(u16::from_le_bytes(self.part(i, 2)?.try_into().map_err(|_| BAD)?) as usize)
    }
    fn int(&self, i: usize) -> Result<usize> {
        Ok(u32::from_le_bytes(self.part(i, 4)?.try_into().map_err(|_| BAD)?) as usize)
    }
}
impl Read for [u8] {
    fn part(&self, i: usize, n: usize) -> Result<&[u8]> {
        self.get(i..i.checked_add(n).ok_or(BAD)?)
            .ok_or_else(|| BAD.into())
    }
}
fn crc32(bytes: &[u8]) -> u32 {
    const TABLE: [u32; 256] = {
        let mut table = [0; 256];
        let mut i = 0;
        while i < 256 {
            let mut crc = i as u32;
            let mut j = 0;
            while j < 8 {
                crc = if crc & 1 == 0 {
                    crc >> 1
                } else {
                    (crc >> 1) ^ 0xedb88320
                };
                j += 1
            }
            table[i] = crc;
            i += 1;
        }
        table
    };
    !bytes.iter().fold(u32::MAX, |crc, b| {
        (crc >> 8) ^ TABLE[(crc as u8 ^ b) as usize]
    })
}
fn zip(b: &[u8]) -> Result<Map<Vec<u8>>> {
    let end = (b.len().saturating_sub(65557)..b.len().saturating_sub(21))
        .rev()
        .find(|&p| b.int(p) == Ok(0x06054b50) && b.word(p + 20) == Ok(b.len() - p - 22))
        .ok_or("missing ZIP directory")?;
    let mut p = b.int(end + 16)?;
    if b.int(end + 4)? != 0 || b.word(end + 8)? != b.word(end + 10)? || p + b.int(end + 12)? != end
    {
        return Err("invalid or split ZIP directory".into());
    }
    let mut files = Map::new();
    let mut left = 128usize << 20;
    for _ in 0..b.word(end + 10)? {
        if b.int(p)? != 0x02014b50 || b.word(p + 8)? & 1 != 0 {
            return Err("invalid or encrypted ZIP".into());
        }
        let n = b.word(p + 28)?;
        let name = std::str::from_utf8(b.part(p + 46, n)?).map_err(|_| BAD)?;
        let q = b.int(p + 42)?;
        if b.int(q)? != 0x04034b50
            || b.word(q + 8)? != b.word(p + 10)?
            || b.part(q + 30, b.word(q + 26)?)? != name.as_bytes()
        {
            return Err(BAD.into());
        }
        let size = b.int(p + 24)?;
        let compressed = b.int(p + 20)?;
        left = left
            .checked_sub(size + compressed + n)
            .ok_or("APK too large")?;
        let data = b.part(q + 30 + b.word(q + 26)? + b.word(q + 28)?, compressed)?;
        let out = match b.word(p + 10)? {
            0 => data.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(data, size)
                .map_err(|_| "invalid deflate")?,
            m => return Err(format!("ZIP method {m} unsupported")),
        };
        if crc32(&out) != b.int(p + 16)? as u32 {
            return Err(format!("bad ZIP checksum for {name}"));
        }
        if size != out.len() || files.insert(name.into(), out).is_some() {
            return Err(BAD.into());
        }
        p += 46 + n + b.word(p + 30)? + b.word(p + 32)?;
    }
    if p != end {
        return Err(BAD.into());
    }
    Ok(files)
}
#[derive(Clone, Debug)]
pub struct Picture {
    pub identity: u64,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<[u8]>,
}
fn picture_id() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}
fn picture(data: &[u8]) -> Result<Picture> {
    let mut d = png::Decoder::new(std::io::Cursor::new(data));
    d.set_transformations(png::Transformations::normalize_to_color8());
    let mut r = d.read_info().map_err(|e| e.to_string())?;
    let (w, h) = r.info().size();
    if w as u64 * h as u64 > 4194304 {
        return Err("image too large".into());
    }
    let mut buf = vec![0; r.output_buffer_size().ok_or("PNG size overflow")?];
    let info = r.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let mut rgba = Vec::new();
    for p in buf.chunks_exact(info.color_type.samples()) {
        use png::ColorType::*;
        rgba.extend_from_slice(&match info.color_type {
            Rgb => [p[0], p[1], p[2], 255],
            Rgba => [p[0], p[1], p[2], p[3]],
            Grayscale => [p[0], p[0], p[0], 255],
            GrayscaleAlpha => [p[0], p[0], p[0], p[1]],
            _ => return Err("indexed PNG".into()),
        })
    }
    Ok(Picture {
        identity: picture_id(),
        width: w,
        height: h,
        rgba: rgba.into(),
    })
}
fn chunk(b: &[u8], p: usize) -> Result<&[u8]> {
    let h = b.word(p + 2)?;
    let n = b.int(p + 4)?;
    if h < 8 || h > n {
        return Err(BAD.into());
    }
    b.part(p, n)
}
fn string(pool: &[u8], i: usize) -> Result<String> {
    if i >= pool.int(8)? {
        return Err(BAD.into());
    }
    let mut p = pool.int(20)? + pool.int(pool.word(2)? + 4 * i)?;
    if pool.int(16)? & 256 != 0 {
        let mut len = 0;
        for _ in 0..2 {
            len = pool.byte(p)? as usize;
            p += 1;
            if len >= 128 {
                len = ((len & 127) << 8) + pool.byte(p)? as usize;
                p += 1
            }
        }
        Ok(std::str::from_utf8(pool.part(p, len)?)
            .map_err(|_| BAD)?
            .into())
    } else {
        let mut n = pool.word(p)?;
        p += 2;
        if n >= 32768 {
            n = ((n & 32767) << 16) + pool.word(p)?;
            p += 2
        }
        if n > 65535 {
            return Err(BAD.into());
        }
        String::from_utf16(
            &pool
                .part(p, n * 2)?
                .chunks_exact(2)
                .map(|a| u16::from_le_bytes([a[0], a[1]]))
                .collect::<Vec<_>>(),
        )
        .map_err(|_| BAD.into())
    }
}
#[derive(Clone, Default)]
struct Value(u8, usize, String);
fn value(b: &[u8], p: usize, pool: &[u8]) -> Result<Value> {
    let t = b.byte(p + 3)?;
    let v = b.int(p + 4)?;
    Ok(Value(
        t,
        v,
        if t == 3 {
            string(pool, v)?
        } else {
            String::new()
        },
    ))
}
struct Tag {
    name: String,
    ids: Map<usize>,
    attrs: Map<Value>,
    depth: usize,
}
fn xml(b: &[u8]) -> Result<Vec<Tag>> {
    let b = chunk(b, 0)?;
    let mut pool = &[][..];
    let mut ids_table = &[][..];
    let mut tags = vec![];
    let mut p = b.word(2)?;
    let mut depth = 0usize;
    let mut left = 8usize << 20;
    while p < b.len() {
        let c = chunk(b, p)?;
        p += c.len();
        match c.word(0)? {
            1 => pool = c,
            384 => ids_table = c,
            258 => {
                let name = string(pool, c.int(20)?)?;
                left = left.checked_sub(name.len() + 128).ok_or(BAD)?;
                let mut ids = Map::new();
                let mut attrs = Map::new();
                let size = c.word(26)?;
                if size < 20 {
                    return Err(BAD.into());
                }
                for i in 0..c.word(28)? {
                    let q = 16 + c.word(24)? + size * i;
                    let key = string(pool, c.int(q + 4)?)?;
                    let v = value(c, q + 12, pool)?;
                    left = left.checked_sub(key.len() + v.2.len() + 128).ok_or(BAD)?;
                    if let Ok(rid) = ids_table.int(8 + 4 * c.int(q + 4)?) {
                        ids.insert(key.clone(), rid);
                    }
                    attrs.insert(key, v);
                }
                tags.push(Tag {
                    name,
                    ids,
                    attrs,
                    depth,
                });
                depth += 1;
            }
            259 => depth = depth.checked_sub(1).ok_or(BAD)?,
            _ => (),
        }
    }
    if depth != 0 {
        return Err(BAD.into());
    }
    Ok(tags)
}
#[derive(Default)]
struct Resources {
    named: Map<i64>,
    bags: BTreeMap<usize, (i32, usize, BTreeMap<usize, Value>)>,
    entries: BTreeMap<usize, (i32, Value)>,
}
impl Resources {
    fn read(b: &[u8], density: i32) -> Result<Self> {
        let b = chunk(b, 0)?;
        let mut p = b.word(2)?;
        let pool = chunk(b, p)?;
        let mut res = Self::default();
        for (rid, color) in [
            (0x106000b, 0xffffffff),
            (0x106000c, 0xff000000),
            (0x106000d, 0),
        ] {
            res.entries
                .insert(rid, (0, Value(28, color, String::new())));
        }
        let mut left = 32usize << 20;
        while p < b.len() {
            let pkg = chunk(b, p)?;
            p += pkg.len();
            if pkg.word(0)? != 512 {
                continue;
            }
            let id = pkg.int(8)? << 24;
            let types = chunk(pkg, pkg.int(268)?)?;
            let names = chunk(pkg, pkg.int(276)?)?;
            let mut seen = std::collections::BTreeSet::new();
            let mut q = pkg.word(2)?;
            while q < pkg.len() {
                let c = chunk(pkg, q)?;
                q += c.len();
                if c.word(0)? != 513 {
                    continue;
                }
                let ty = (c.byte(8)? as usize) << 16;
                let flags = c.byte(9)?;
                let kind = string(types, (ty >> 16).checked_sub(1).ok_or(BAD)?)?;
                let locale = match c.word(28)? {
                    0x6e65 => 300000,
                    0 => 200000,
                    _ => 0,
                };
                let score = locale - (c.word(34)? as i32 - density).abs();
                let start = c.int(16)?;
                for i in 0..c.int(12)? {
                    let h = c.word(2)?;
                    let (idx, off) = if flags & 1 != 0 {
                        (c.word(h + 4 * i)?, 4 * c.word(h + 4 * i + 2)?)
                    } else if flags & 2 != 0 {
                        let a = c.word(h + 2 * i)?;
                        if a == 65535 {
                            continue;
                        }
                        (i, a * 4)
                    } else {
                        let a = c.int(h + 4 * i)?;
                        if a == u32::MAX as usize {
                            continue;
                        }
                        (i, a)
                    };
                    let e = start + off;
                    let f = c.word(e + 2)?;
                    let key = id | ty | idx;
                    if seen.insert(key) {
                        let name = string(
                            names,
                            if f & 8 != 0 {
                                c.word(e)?
                            } else {
                                c.int(e + 4)?
                            },
                        )?;
                        left = left
                            .checked_sub(128 + kind.len() + name.len())
                            .ok_or("resource limit")?;
                        res.named
                            .insert(format!("{kind}/{name}"), key as i32 as i64);
                    }
                    if f & 1 != 0 {
                        if res.bags.get(&key).is_some_and(|x| x.0 >= score) {
                            continue;
                        }
                        let mut bag = BTreeMap::new();
                        let parent = c.int(e + 8)?;
                        left = left.checked_sub(128).ok_or("resource limit")?;
                        for j in 0..c.int(e + 12)? {
                            let pos = e + c.word(e)? + j * 12;
                            let v = value(c, pos + 4, pool)?;
                            left = left.checked_sub(96 + v.2.len()).ok_or("resource limit")?;
                            bag.insert(c.int(pos)?, v);
                        }
                        res.bags.insert(key, (score, parent, bag));
                        continue;
                    }
                    if res.entries.get(&key).is_some_and(|x| x.0 >= score) {
                        continue;
                    }
                    let v = if f & 8 != 0 {
                        let mut a = [0; 8];
                        a[3] = (f >> 8) as u8;
                        a[4..].copy_from_slice(c.part(e + 4, 4)?);
                        value(&a, 0, pool)?
                    } else {
                        value(c, e + c.word(e)?, pool)?
                    };
                    left = left.checked_sub(96 + v.2.len()).ok_or("resource limit")?;
                    res.entries.insert(key, (score, v));
                }
            }
        }
        Ok(res)
    }
    fn resolve<'a>(&'a self, mut v: &'a Value) -> Result<&'a Value> {
        for _ in 0..32 {
            if v.0 != 1 || v.1 == 0 {
                return Ok(v);
            }
            v = &self
                .entries
                .get(&v.1)
                .ok_or_else(|| format!("resource {:#x} unsupported or missing", v.1))?
                .1
        }
        Err("resource reference cycle".into())
    }
}
#[derive(Clone, Debug, Default)]
pub struct Info {
    pub package: String,
    pub label: String,
    pub version_name: String,
    pub min_sdk: u32,
    pub permissions: Vec<String>,
    pub main_activity: String,
    pub icon: Option<Picture>,
}
pub struct Apk {
    program: dex::Program,
    info: Info,
    files: Map<Vec<u8>>,
    res: Resources,
    application: String,
    theme: usize,
    activity_themes: Map<usize>,
    problems: Vec<String>,
}
impl Apk {
    pub fn info(&self) -> Info {
        self.info.clone()
    }
    pub fn problems(&self) -> &[String] {
        &self.problems
    }
    pub fn read(bytes: Vec<u8>) -> Result<Self> {
        let files = zip(&bytes)?;
        let mut apk = Self {
            program: dex::Program::read(&files)?,
            info: Info {
                min_sdk: 1,
                ..Info::default()
            },
            files,
            res: Resources::default(),
            application: String::new(),
            theme: 0,
            activity_themes: Map::new(),
            problems: vec![],
        };
        if let Some(b) = apk.files.get("resources.arsc") {
            apk.res = Resources::read(b, 320)?
        }
        let tags = xml(apk
            .files
            .get("AndroidManifest.xml")
            .ok_or("missing manifest")?)?;
        let info = &mut apk.info;
        let mut activity = String::new();
        let mut main = false;
        let mut launcher = false;
        let mut application_seen = false;
        let mut metadata_left = 4usize << 20;
        for t in tags {
            let attr = |k: &str| t.attrs.get(k).map(|v| apk.res.resolve(v)).transpose();
            let s = |k: &str| -> Result<String> {
                Ok(attr(k)?.map(|v| v.2.clone()).unwrap_or_default())
            };
            let class = |name: String| {
                if name.starts_with('.') {
                    format!("{}{name}", info.package)
                } else if !name.is_empty() && !name.contains('.') {
                    format!("{}.{name}", info.package)
                } else {
                    name
                }
            };
            if t.depth <= 2 {
                activity.clear()
            }
            match t.name.as_str() {
                "manifest" => {
                    info.package = s("package")?;
                    info.version_name = s("versionName")?
                }
                "uses-sdk" => {
                    if let Some(v) = attr("minSdkVersion")? {
                        info.min_sdk = v.1 as u32
                    }
                }
                "uses-permission" => {
                    let perm = s("name")?;
                    metadata_left = metadata_left
                        .checked_sub(perm.len() + 32)
                        .ok_or("permission limit")?;
                    info.permissions.push(perm)
                }
                "application" => {
                    if application_seen {
                        return Err("duplicate application".into());
                    }
                    application_seen = true;
                    apk.theme = t.attrs.get("theme").map_or(0, |v| v.1);
                    apk.application = class(s("name")?);
                    match s("label") {
                        Ok(l) => info.label = l,
                        Err(e) => apk.problems.push(e),
                    }
                    match attr("icon") {
                        Ok(Some(v)) => match apk
                            .files
                            .get(&v.2)
                            .ok_or_else(|| format!("missing icon {}", v.2))
                            .and_then(|b| picture(b))
                        {
                            Ok(i) => info.icon = Some(i),
                            Err(e) => apk.problems.push(format!("icon {}: {e}", v.2)),
                        },
                        Err(e) => apk.problems.push(e),
                        _ => (),
                    }
                }
                "activity" => {
                    activity = class(s("name")?);
                    if let Some(theme) = t.attrs.get("theme") {
                        metadata_left = metadata_left
                            .checked_sub(activity.len() + 128)
                            .ok_or("activity metadata limit")?;
                        apk.activity_themes
                            .insert(format!("L{};", activity.replace('.', "/")), theme.1);
                    }
                }
                "activity-alias" => activity = class(s("targetActivity")?),
                "intent-filter" => {
                    main = false;
                    launcher = false
                }
                "action" => main |= s("name")? == "android.intent.action.MAIN",
                "category" => launcher |= s("name")? == "android.intent.category.LAUNCHER",
                _ => (),
            }
            if launcher && main && t.depth >= 4 && info.main_activity.is_empty() {
                info.main_activity = activity.clone()
            }
        }
        if info.package.is_empty() {
            return Err("missing package".into());
        }
        if info.label.is_empty() {
            info.label = info.package.clone()
        }
        Ok(apk)
    }
}
#[test]
fn truncated() {
    for n in 0..256 {
        assert!(Apk::read(vec![0; n]).is_err());
        assert!(xml(&vec![255; n]).is_err())
    }
}
#[test]
fn manifest() {
    let apk = Apk::read(include_bytes!("../tests/apps/Sample.apk").to_vec()).unwrap();
    assert_eq!(apk.info().main_activity, "test.Sample");
    assert_eq!(apk.info().label, "Sample");
}
#[test]
fn damaged_zip() {
    let data = include_bytes!("../tests/apps/Sample.apk");
    for i in 0..data.len() {
        assert!(zip(&data[..i]).is_err());
    }
    let mut bad = data.to_vec();
    let q = 30 + bad.word(26).unwrap() + bad.word(28).unwrap();
    bad[q + 3] ^= 0x40;
    assert!(zip(&bad).is_err());
}
#[test]
fn malformed_chunks() {
    let files = zip(include_bytes!("../tests/apps/Sample.apk")).unwrap();
    let mut data = files["AndroidManifest.xml"].clone();
    for i in (0..data.len()).step_by(2) {
        let saved = data[i];
        data[i] = 0xff;
        let _ = xml(&data);
        let _ = Resources::read(&data, 320);
        data[i] = saved;
    }
}
#[test]
fn resource_cycle() {
    let mut r = Resources::default();
    r.entries.insert(1, (0, Value(1, 2, String::new())));
    r.entries.insert(2, (0, Value(1, 1, String::new())));
    assert!(r.resolve(&Value(1, 1, String::new())).is_err());
}
