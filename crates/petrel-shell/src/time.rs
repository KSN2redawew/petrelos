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
