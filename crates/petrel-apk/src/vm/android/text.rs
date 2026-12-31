// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

fn plain_html(html: &str) -> String {
    let mut out = String::new();
    for (i, piece) in html.split('<').enumerate() {
        if i == 0 {
            out.push_str(piece);
            continue;
        }
        let Some((tag, body)) = piece.split_once('>') else {
            break;
        };
        match tag.split_ascii_whitespace().next() {
            Some("p" | "/p" | "br" | "br/" | "/li" | "/h1" | "/h2" | "/h3") => out.push('\n'),
            Some("li") => out.push_str("• "),
            _ => (),
        }
        out.push_str(body);
    }
    out.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&nbsp;", " ")
        .replace("&amp;", "&")
}

impl Vm {
    pub(super) fn raw_text(&mut self, rid: i64) -> Result<i64> {
        let name = self.resource_text(rid)?;
        let len = self
            .apk
            .files
            .get(&name)
            .ok_or("openRawResource missing file")?
            .len();
        self.charge(len)?;
        let v = self.alloc("Ljava/io/InputStream;")?;
        let text = std::str::from_utf8(self.apk.files.get(&name).ok_or(BAD)?)
            .map_err(|_| "openRawResource binary input is not supported")?
            .to_owned();
        self.edit(v)?.text = text;
        Ok(v)
    }
    pub(in crate::vm) fn reader(&mut self, c: &str, n: &str, s: &str, args: &[i64]) -> Result<i64> {
        let id = get(args, 0)?;
        match n {
            "<init>" => {
                let src = get(args, 1)?;
                let target = if c.ends_with("BufferedReader;") {
                    self.field(src, "stream")?
                } else {
                    src
                };
                self.set(id, "stream", target)?;
                Ok(0)
            }
            "readLine" => {
                let src = self.field(id, "stream")?;
                let start = self.field(src, "offset")? as usize;
                let input = self.obj(src)?.text.get(start..).ok_or(BAD)?;
                if input.is_empty() {
                    return Ok(0);
                }
                let line = input.split_inclusive('\n').next().ok_or(BAD)?;
                let end = start + line.len();
                let text = line.trim_end_matches(['\r', '\n']).to_owned();
                self.set(src, "offset", end as i64)?;
                self.string(&text)
            }
            "close" => self.set(id, "closed", 1).map(|_| 0),
            _ => missing(c, n, s),
        }
    }
    pub(super) fn replace_text(&mut self, id: i64, args: &[i64]) -> Result<i64> {
        let mut units: Vec<_> = self.obj(id)?.text.encode_utf16().collect();
        let a = get(args, 1)? as usize;
        let b = get(args, 2)? as usize;
        units.get(a..b).ok_or(BAD)?;
        let text = self.text_of(get(args, 3)?)?;
        self.charge(text.len() + units.len() * 3)?;
        units.splice(a..b, text.encode_utf16());
        self.edit(id)?.text = String::from_utf16_lossy(&units);
        Ok(id)
    }
    pub(super) fn html(&mut self, id: i64) -> Result<i64> {
        let text = self.text_of(id)?;
        self.step(text.len() / 16)?;
        self.string(&plain_html(&text))
    }
    pub(super) fn filter_list(&mut self, filter: i64, query: i64) -> Result<i64> {
        let adapter = self.field(filter, "adapter")?;
        let src = self.field(adapter, "items")?;
        let result = self.alloc("Ljava/util/ArrayList;")?;
        let query = self.text_of(query)?.to_lowercase();
        let len = self.obj(src)?.data.len();
        self.charge(16 * len)?;
        for i in 0..len {
            let v = get(&self.obj(src)?.data, i)?;
            let text = self.text_of(v)?;
            self.step(1 + text.len())?;
            if query.is_empty()
                || text
                    .to_lowercase()
                    .split_whitespace()
                    .any(|w| w.starts_with(&query))
            {
                self.edit(result)?.data.push(v)
            }
        }
        self.bind(self.field(adapter, "owner")?, result)?;
        Ok(0)
    }
}
