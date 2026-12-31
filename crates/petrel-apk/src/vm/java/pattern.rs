// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;
enum Atom {
    Literal(char),
    Digit,
    Word,
    Space,
    Any,
}
struct Token {
    atom: Atom,
    optional: bool,
    repeat: bool,
}
struct Pattern {
    tokens: Vec<Token>,
    start: bool,
    end: bool,
}
impl Pattern {
    fn parse(s: &str) -> Result<Self> {
        if s.len() > 1024 {
            return Err("Pattern size limit".into());
        }
        let start = s.starts_with('^');
        let end = s.ends_with('$') && !s.ends_with("\\$");
        let mut chars = s.trim_start_matches('^').chars().peekable();
        let mut tokens = vec![];
        while let Some(c) = chars.next() {
            if c == '$' && chars.peek().is_none() {
                break;
            }
            let atom = match c {
                '.' => Atom::Any,
                '\\' => match chars.next().ok_or("truncated regex escape")? {
                    'd' => Atom::Digit,
                    'w' => Atom::Word,
                    's' => Atom::Space,
                    'n' => Atom::Literal('\n'),
                    't' => Atom::Literal('\t'),
                    x if !x.is_alphanumeric() => Atom::Literal(x),
                    x => return Err(format!("Pattern escape {x} unsupported")),
                },
                '[' => {
                    if !chars.by_ref().take(4).eq("0-9]".chars()) {
                        return Err("Pattern character class unsupported".into());
                    }
                    Atom::Digit
                }
                '(' | ')' | '|' | '*' | '+' | '?' | '{' | '}' | '$' | '^' => {
                    return Err(format!("Pattern operator {c} unsupported"));
                }
                c => Atom::Literal(c),
            };
            let quant = chars.next_if(|q| matches!(q, '*' | '+' | '?'));
            tokens.push(Token {
                atom,
                optional: matches!(quant, Some('*' | '?')),
                repeat: matches!(quant, Some('+' | '*')),
            });
        }
        Ok(Self { tokens, start, end })
    }
    // Each state carries the earliest starting byte of a matching prefix.
    fn search(&self, text: &str, offset: usize, full: bool) -> Option<(usize, usize)> {
        let n = self.tokens.len();
        let mut active = vec![usize::MAX; n + 1];
        let mut next = active.clone();
        let mut best = None;
        for (i, c) in text
            .char_indices()
            .chain(std::iter::once((text.len(), '\0')))
        {
            if i < offset {
                continue;
            }
            if i == 0 || !full && !self.start {
                active[0] = i
            }
            next.fill(usize::MAX);
            for (k, t) in self.tokens.iter().enumerate() {
                let pos = active[k];
                if pos == usize::MAX {
                    continue;
                }
                if t.optional {
                    active[k + 1] = active[k + 1].min(pos)
                }
                let ok = match t.atom {
                    Atom::Literal(x) => x == c,
                    Atom::Digit => c.is_ascii_digit(),
                    Atom::Word => c.is_ascii_alphanumeric() || c == '_',
                    Atom::Space => c.is_ascii_whitespace(),
                    Atom::Any => !matches!(c, '\n' | '\r'),
                };
                if ok {
                    next[k + 1] = next[k + 1].min(pos);
                    if t.repeat {
                        next[k] = next[k].min(pos)
                    }
                }
            }
            if active[n] != usize::MAX
                && (i == text.len() || !full && !self.end)
                && best.is_none_or(|(a, _)| active[n] <= a)
            {
                best = Some((active[n], i))
            }
            std::mem::swap(&mut next, &mut active);
        }
        best
    }
}
impl Vm {
    pub(super) fn regex(&mut self, c: &str, n: &str, s: &str, args: &[i64]) -> Result<i64> {
        let id = get(args, 0)?;
        match n {
            "compile" if matches!(args.len(), 1 | 2) => {
                // Store the source and build the matcher only on first use.
                if self.obj(id)?.text.len() > 1024 {
                    return Err("Pattern size limit".into());
                }
                let v = self.alloc(c)?;
                self.set(v, "pattern", id)?;
                self.set(v, "flags", args.get(1).copied().unwrap_or(0))?;
                Ok(v)
            }
            "reset" => {
                self.set(id, "offset", 0)?;
                self.set(id, "matched", 0)?;
                if args.len() > 1 {
                    self.set(id, "input", get(args, 1)?)?;
                }
                Ok(id)
            }
            "matcher" => {
                let v = self.alloc("Ljava/util/regex/Matcher;")?;
                self.set(v, "pattern", self.field(id, "pattern")?)?;
                self.set(v, "input", get(args, 1)?)?;
                Ok(v)
            }
            "find" | "matches" => {
                let matcher = c == "Ljava/util/regex/Matcher;";
                let (pat, input) = if matcher {
                    (self.field(id, "pattern")?, self.field(id, "input")?)
                } else if c == "Ljava/lang/String;" {
                    (get(args, 1)?, id)
                } else {
                    (id, get(args, 1)?)
                };
                let pat = Pattern::parse(&self.text_of(pat)?)?;
                let text = self.text_of(input)?;
                self.step((pat.tokens.len() + 1).saturating_mul(text.len() + 1))?;
                let offset = if n == "find" {
                    self.field(id, "offset")? as usize
                } else {
                    0
                };
                let found = pat.search(&text, offset, n == "matches");
                if matcher {
                    self.set(id, "matched", found.is_some() as i64)?;
                    if let Some((a, b)) = found {
                        self.set(id, "start", a as i64)?;
                        self.set(id, "end", b as i64)?;
                        self.set(id, "offset", (b + usize::from(a == b)) as i64)?
                    }
                }
                Ok(found.is_some() as i64)
            }
            "group" | "start" | "end" if args.len() == 1 => {
                if self.field(id, "matched")? == 0 {
                    return self.raise("IllegalStateException");
                }
                let text = self.text_of(self.field(id, "input")?)?;
                let a = self.field(id, "start")? as usize;
                let b = self.field(id, "end")? as usize;
                if n == "group" {
                    self.string(text.get(a..b).ok_or(BAD)?)
                } else {
                    Ok(text
                        .get(..if n == "start" { a } else { b })
                        .ok_or(BAD)?
                        .encode_utf16()
                        .count() as i64)
                }
            }
            _ => missing(c, n, s),
        }
    }
}
#[test]
fn matches() {
    let p = Pattern::parse("a[0-9]+b?").unwrap();
    assert_eq!(p.search("xxa123b", 0, false), Some((2, 7)));
    assert_eq!(p.search("xxa123b", 0, true), None);
    assert_eq!(p.search("a3", 0, true), Some((0, 2)));
}
