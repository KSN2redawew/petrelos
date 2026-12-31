// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

impl Vm {
    pub(super) fn json_array(&mut self, n: &str, s: &str, args: &[i64]) -> Result<i64> {
        let id = get(args, 0)?;
        let a = || get(args, 1);
        match n {
            "<init>" if s == "(Ljava/util/Collection;)V" => {
                let src = a()?;
                self.charge(self.obj(src)?.data.len() * 8)?;
                self.edit(id)?.data = self.obj(src)?.data.clone();
                Ok(0)
            }
            "<init>" if s == "(Ljava/lang/String;)V" => {
                let text = self.text_of(a()?)?;
                if text.len() > 1 << 20 {
                    return Err("JSONArray input limit".into());
                }
                let values: Vec<serde_json::Value> = match serde_json::from_str(&text) {
                    Ok(v) => v,
                    Err(_) => {
                        self.exception = self.alloc("Lorg/json/JSONException;")?;
                        return Err("JSONArray.<init> invalid JSON".into());
                    }
                };
                self.charge(values.len() * 16)?;
                for value in values {
                    let v = if let Some(text) = value.as_str() {
                        self.string(text)?
                    } else if let Some(num) = value.as_f64() {
                        let v = self.alloc("Ljava/lang/Double;")?;
                        self.set(v, "value", wide(num))?;
                        v
                    } else {
                        return Err("JSONArray element is not supported".into());
                    };
                    self.edit(id)?.data.push(v)
                }
                Ok(0)
            }
            "length" => Ok(self.obj(id)?.data.len() as i64),
            "getDouble" => {
                let v = get(&self.obj(id)?.data, a()? as usize)?;
                if self.obj(v)?.class == "Ljava/lang/Double;" {
                    self.field(v, "value")
                } else {
                    self.text_of(v)?
                        .parse()
                        .map(wide)
                        .map_err(|_| "invalid JSONArray number".into())
                }
            }
            "isNull" => {
                Ok((self.obj(id)?.data.get(a()? as usize).copied().unwrap_or(0) == 0) as i64)
            }
            "getString" => get(&self.obj(id)?.data, a()? as usize),
            "toString" if args.len() == 1 => {
                let mut out = String::from("[");
                for &v in &self.obj(id)?.data {
                    if out.len() > 1 {
                        out.push(',');
                    }
                    if self.obj(v)?.class == "Ljava/lang/Double;" {
                        let num = double(self.field(v, "value")?);
                        if !num.is_finite() || out.len() > 1 << 20 {
                            return Err("JSONArray number limit".into());
                        }
                        out.push_str(&num.to_string());
                        continue;
                    }
                    let value = &self.obj(v)?.text;
                    if out.len() + value.len() > 1 << 20 {
                        return Err("JSONArray output limit".into());
                    }
                    out.push_str(&serde_json::to_string(value).map_err(|e| e.to_string())?);
                }
                out.push(']');
                self.string(&out)
            }
            _ => missing("org/json/JSONArray", n, s),
        }
    }
}
