// SPDX-License-Identifier: GPL-3.0-or-later
//! The calendar, from seconds since 1970 in local time.

const WEEKDAYS: [&str; 7] = [
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
const DAY: i64 = 86_400;

pub fn weekday(time: i64) -> &'static str {
    WEEKDAYS[time.div_euclid(DAY).rem_euclid(7) as usize]
}

/// "31 December"
pub fn day(time: i64) -> String {
    let (day, month) = civil(time.div_euclid(DAY));
    format!("{day} {}", MONTHS[month - 1])
}

/// "18:05", or "6:05" with short hours.
pub fn minute(time: i64, long: bool) -> String {
    let second = time.rem_euclid(DAY);
    let (hour, minute) = (second / 3600, second / 60 % 60);
    if long {
        format!("{hour:02}:{minute:02}")
    } else {
        format!("{}:{minute:02}", (hour + 11) % 12 + 1)
    }
}

/// What short hours leave open.
pub fn half(time: i64) -> &'static str {
    if time.rem_euclid(DAY) < DAY / 2 {
        ", AM"
    } else {
        ", PM"
    }
}

/// Day, month from 1, and year.
pub fn date(time: i64) -> (i64, usize, i64) {
    let days = time.div_euclid(DAY);
    let (day, month) = civil(days);
    // Within a year of the right one, and then exactly.
    let mut year = 1970 + days.div_euclid(366);
    while start(year + 1, 1) <= days {
        year += 1;
    }
    (day, month, year)
}

/// The first day of a month, in days since 1970.
pub fn start(year: i64, month: usize) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let m = (month as i64 + 9) % 12;
    let of_era = y.rem_euclid(400);
    let of_year = (153 * m + 2) / 5;
    y.div_euclid(400) * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
}

/// How many days a month has.
pub fn length(year: i64, month: usize) -> i64 {
    let (next, year_of_next) = if month == 12 {
        (1, year + 1)
    } else {
        (month + 1, year)
    };
    start(year_of_next, next) - start(year, month)
}

pub fn month(month: usize) -> &'static str {
    MONTHS[month - 1]
}

/// 0 for Monday, from days since 1970.
pub fn day_of_week(days: i64) -> usize {
    (days + 3).rem_euclid(7) as usize
}

/// The last or the `n`th Sunday of a month, in days since 1970.
fn sunday(year: i64, month: usize, n: Option<i64>) -> i64 {
    match n {
        Some(n) => {
            let first = start(year, month);
            first + 6 - day_of_week(first) as i64 + (n - 1) * 7
        }
        None => {
            let last = start(year, month) + length(year, month) - 1;
            last - (day_of_week(last) as i64 + 1) % 7
        }
    }
}

/// When clocks are set one hour ahead in summer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Summer {
    Never,
    Europe,
    America,
}

/// Local time in a place that is `zone` minutes from UTC in winter.
pub fn local(utc: i64, zone: i64, summer: Summer) -> i64 {
    let winter = utc + zone * 60;
    let year = date(winter).2;
    let ahead = match summer {
        Summer::Never => false,
        // All of Europe changes at the same moment, 1:00 UTC.
        Summer::Europe => {
            let at = |month| sunday(year, month, None) * DAY + 3600;
            (at(3)..at(10)).contains(&utc)
        }
        // At 2:00 in the morning on the clock that is used until then.
        Summer::America => {
            let begins = sunday(year, 3, Some(2)) * DAY + 2 * 3600;
            let ends = sunday(year, 11, Some(1)) * DAY + 3600;
            (begins..ends).contains(&winter)
        }
    };
    winter + if ahead { 3600 } else { 0 }
}

/// Day and month, by Howard Hinnant's algorithm: years begin in March, so that leap days come last.
fn civil(days: i64) -> (i64, usize) {
    let of_era = (days + 719_468).rem_euclid(146_097);
    let year = (of_era - of_era / 1460 + of_era / 36_524 - of_era / 146_096) / 365;
    let of_year = of_era - (365 * year + year / 4 - year / 100);
    let month = (5 * of_year + 2) / 153;
    let day = of_year - (153 * month + 2) / 5 + 1;
    let month = if month < 10 { month + 3 } else { month - 9 };
    (day, month as usize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months() {
        assert_eq!(date(0), (1, 1, 1970));
        assert_eq!(date(1_798_744_500), (31, 12, 2026));
        assert_eq!(date(1_798_761_600), (1, 1, 2027));
        assert_eq!((length(2026, 2), length(2028, 2)), (28, 29));
        assert_eq!((length(2026, 12), length(2100, 2)), (31, 28));
        assert_eq!(day_of_week(start(2027, 1)), 4); // a Friday
        for year in 1970..2110 {
            for month in 1..=12 {
                let first = start(year, month);
                assert_eq!(date(first * DAY), (1, month, year));
                assert_eq!(date(first * DAY - 1).1, (month + 10) % 12 + 1);
            }
        }
    }

    #[test]
    fn summer_time() {
        let hour = |time: i64| time.rem_euclid(DAY) / 3600;
        // 2026: Europe 29 March to 25 October, America 8 March to 1 November.
        let march = start(2026, 3) * DAY;
        let change = march + 28 * DAY + 3600;
        assert_eq!(hour(local(change - 1, 0, Summer::Europe)), 0);
        assert_eq!(hour(local(change, 0, Summer::Europe)), 2);
        let change = march + 7 * DAY + 7 * 3600;
        assert_eq!(hour(local(change - 1, -300, Summer::America)), 1);
        assert_eq!(hour(local(change, -300, Summer::America)), 3);
        let change = start(2026, 11) * DAY + 6 * 3600;
        assert_eq!(hour(local(change - 1, -300, Summer::America)), 1);
        assert_eq!(hour(local(change, -300, Summer::America)), 1);
        assert_eq!(hour(local(change + 3600, -300, Summer::America)), 2);
    }

    #[test]
    fn dates() {
        let text = |t| format!("{} {} {}", weekday(t), day(t), minute(t, true));
        assert_eq!(text(0), "Thursday 1 January 00:00");
        assert_eq!(text(951_782_400), "Tuesday 29 February 00:00"); // 2000
        assert_eq!(text(1_798_744_500), "Thursday 31 December 19:15"); // 2026
        assert_eq!(text(1_798_761_600), "Friday 1 January 00:00");
        assert_eq!(text(-1), "Wednesday 31 December 23:59");
        let short = |t| format!("{}{}", minute(t, false), half(t));
        assert_eq!(short(0), "12:00, AM");
        assert_eq!(short(12 * 3600 + 60), "12:01, PM");
        assert_eq!(short(18 * 3600 + 300), "6:05, PM");
    }
}
