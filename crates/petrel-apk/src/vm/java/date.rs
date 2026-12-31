// SPDX-License-Identifier: GPL-3.0-or-later
use super::*;

struct Utc {
    year: i64,
    month: i64,
    day: i64,
    weekday: i64,
    hour: i64,
    minute: i64,
    second: i64,
    millis: i64,
}
impl Utc {
    fn midnight(y: i64, m: i64, d: i64) -> Result<i64> {
        if !(1..=9999).contains(&y) || !(0..12).contains(&m) || !(1..=31).contains(&d) {
            return Err("GregorianCalendar date range".into());
        }
        let leaps = |y: i64| y / 4 - y / 100 + y / 400;
        let mut days = (y - 1970) * 365 + leaps(y - 1) - leaps(1969);
        days += [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334][m as usize] + d - 1;
        if m >= 2 {
            days += leaps(y) - leaps(y - 1)
        }
        Ok(days * 86400000)
    }
    fn from(ms: i64) -> Result<Self> {
        let days = ms.div_euclid(86400000);
        let first = 1970 + days.div_euclid(146097) * 400;
        let mut rest = days.rem_euclid(146097);
        for year in first..first + 400 {
            let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
            let n = if leap { 366 } else { 365 };
            if rest < n {
                for (i, len) in [31, n - 337, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31]
                    .into_iter()
                    .enumerate()
                {
                    if rest < len {
                        return Ok(Self {
                            year,
                            month: i as i64 + 1,
                            day: rest + 1,
                            weekday: (days + 4).rem_euclid(7) + 1,
                            hour: ms.div_euclid(3600000).rem_euclid(24),
                            minute: ms.div_euclid(60000).rem_euclid(60),
                            second: ms.div_euclid(1000).rem_euclid(60),
                            millis: ms.rem_euclid(1000),
                        });
                    }
                    rest -= len
                }
            }
            rest -= n;
        }
        Err(BAD.into())
    }
    fn format(&self, pattern: &str) -> Result<String> {
        let mut out = String::new();
        let mut chars = pattern.chars().peekable();
        let mut quoted = false;
        while let Some(c) = chars.next() {
            if c == '\'' {
                quoted = !quoted;
                continue;
            }
            if quoted || !c.is_ascii_alphabetic() {
                out.push(c);
                continue;
            }
            let mut width = 1;
            while chars.next_if_eq(&c).is_some() {
                width += 1
            }
            let v = match c {
                'y' if width == 2 => self.year.rem_euclid(100),
                'y' => self.year,
                'M' if width <= 2 => self.month,
                'd' => self.day,
                'H' => self.hour,
                'm' => self.minute,
                's' => self.second,
                'S' => self.millis,
                _ => return Err(format!("SimpleDateFormat token {c} unsupported")),
            };
            out.push_str(&format!("{v:0width$}"))
        }
        if quoted {
            return Err("unclosed date quote".into());
        }
        Ok(out)
    }
}
impl Vm {
    pub(super) fn dates(&mut self, c: &str, n: &str, s: &str, args: &[i64]) -> Result<i64> {
        let id = args.first().copied().unwrap_or(0);
        let a = || get(args, 1);
        match (c, n) {
            ("Ljava/text/DateFormat;", "getDateTimeInstance") if args.is_empty() => {
                let v = self.alloc(c)?;
                let pat = self.string("yyyy-MM-dd HH:mm:ss")?;
                self.set(v, "pattern", pat)?;
                Ok(v)
            }
            ("Ljava/text/DateFormat;", "getDateInstance" | "getTimeInstance") => {
                let v = self.alloc(c)?;
                let pat = self.string(if n == "getDateInstance" {
                    "yyyy-MM-dd"
                } else {
                    "HH:mm:ss"
                })?;
                self.set(v, "pattern", pat)?;
                Ok(v)
            }
            ("Ljava/util/Date;", "<init>") if s == "()V" || s == "(J)V" => self
                .set(id, "time", args.get(1).copied().unwrap_or(self.now))
                .map(|_| 0),
            ("Ljava/util/Calendar;", "<init>") if s == "(III)V" => self
                .set(
                    id,
                    "time",
                    Utc::midnight(a()?, get(args, 2)?, get(args, 3)?)?,
                )
                .map(|_| 0),
            ("Ljava/util/Calendar;", "compareTo") => {
                Ok(self.field(id, "time")?.cmp(&self.field(a()?, "time")?) as i64)
            }
            ("Ljava/util/Calendar;", "add") if matches!(a()?, 5 | 6) => {
                let t = self
                    .field(id, "time")?
                    .wrapping_add(get(args, 2)?.wrapping_mul(86400000));
                self.set(id, "time", t).map(|_| 0)
            }
            ("Ljava/util/Calendar;", "getInstance") => {
                let v = self.alloc(c)?;
                self.set(v, "time", self.now)?;
                Ok(v)
            }
            ("Ljava/util/Calendar;", "setTimeInMillis") | ("Ljava/util/Date;", "setTime") => {
                self.set(id, "time", a()?).map(|_| 0)
            }
            ("Ljava/util/Calendar;", "setTime") => {
                self.set(id, "time", self.field(a()?, "time")?).map(|_| 0)
            }
            ("Ljava/util/Calendar;", "getTime") => {
                let v = self.alloc("Ljava/util/Date;")?;
                self.set(v, "time", self.field(id, "time")?)?;
                Ok(v)
            }
            ("Ljava/util/Calendar;", "getTimeInMillis") | ("Ljava/util/Date;", "getTime") => {
                self.field(id, "time")
            }
            ("Ljava/util/Calendar;", "get") => {
                let t = Utc::from(self.field(id, "time")?)?;
                Ok(match a()? {
                    1 => t.year,
                    2 => t.month - 1,
                    5 => t.day,
                    7 => t.weekday,
                    9 => t.hour / 12,
                    10 => t.hour % 12,
                    11 => t.hour,
                    12 => t.minute,
                    13 => t.second,
                    14 => t.millis,
                    k => return Err(format!("Calendar field {k} unsupported")),
                })
            }
            ("Ljava/text/SimpleDateFormat;", "<init>") if s.starts_with("(Ljava/lang/String;") => {
                if self.obj(a()?)?.text.len() > 512 {
                    return Err("date format limit".into());
                }
                self.set(id, "pattern", a()?)?;
                Ok(0)
            }
            ("Ljava/text/SimpleDateFormat;" | "Ljava/text/DateFormat;", "format")
                if args.len() == 2 =>
            {
                let pattern = self.text_of(self.field(id, "pattern")?)?;
                if pattern.len() > 512 {
                    return Err("date format limit".into());
                }
                let time = Utc::from(self.field(
                    a()?,
                    if self.obj(a()?)?.class == "Ljava/lang/Long;" {
                        "value"
                    } else {
                        "time"
                    },
                )?)?;
                self.string(&time.format(&pattern)?)
            }
            _ => missing(c, n, s),
        }
    }
}
#[test]
fn utc() {
    for (ms, expected) in [
        (-1, "1969-12-31 23:59:59"),
        (951782400000, "2000-02-29 00:00:00"),
        (4107542400000, "2100-03-01 00:00:00"),
    ] {
        assert_eq!(
            Utc::from(ms)
                .unwrap()
                .format("yyyy-MM-dd HH:mm:ss")
                .unwrap(),
            expected
        )
    }
}
