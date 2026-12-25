//! Pure date/time logic of the time widgets (no drawing, no GL): formatting, time zones,
//! month grids, progress fractions, the word clock and countdown parsing.

use chrono::{
    Datelike, Duration, NaiveDate, NaiveDateTime, TimeZone, Timelike, Utc, Weekday,
};

/// Wall clock in epoch milliseconds, the local civil time of an instant, and back.
pub use crate::core::clock::{local as local_civil, now_ms, to_ms as local_to_ms};

/// Civil time in the IANA zone `zone` at instant `ms`; `None` for an unknown zone.
pub fn zone_civil(ms: i64, zone: &str) -> Option<NaiveDateTime> {
    let tz: chrono_tz::Tz = zone.trim().parse().ok()?;
    let utc = Utc.timestamp_millis_opt(ms).single()?;
    Some(utc.with_timezone(&tz).naive_local())
}

/// `HH:MM` or `h:MM AM`.
pub fn fmt_hm(hour: u32, minute: u32, h12: bool) -> String {
    if h12 {
        let h = (hour + 11) % 12 + 1;
        format!("{h}:{minute:02} {}", if hour < 12 { "AM" } else { "PM" })
    } else {
        format!("{hour:02}:{minute:02}")
    }
}

/// Clock time of a civil time.
pub fn fmt_clock(t: NaiveDateTime, h12: bool) -> String {
    fmt_hm(t.hour(), t.minute(), h12)
}

/// Long duration: `2d 3h`, `3h 05m`, `12m`.
pub fn fmt_dur(ms: i64) -> String {
    let m = (ms.max(0) + 30_000) / 60_000; // nearest minute
    let (d, h, mi) = (m / 1440, (m % 1440) / 60, m % 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {mi:02}m")
    } else {
        format!("{mi}m")
    }
}

/// Count-down display of a timer: `4:07` or `1:02:03` (rounded up to the second).
pub fn fmt_timer(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m}:{sec:02}")
    }
}

/// Stopwatch display: `m:ss.cc` / `h:mm:ss.cc` (hundredths).
pub fn fmt_stopwatch(ms: i64) -> String {
    let ms = ms.max(0);
    let s = ms / 1000;
    let (h, m, sec) = (s / 3600, (s % 3600) / 60, s % 60);
    let cs = (ms % 1000) / 10;
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}.{cs:02}")
    } else {
        format!("{m}:{sec:02}.{cs:02}")
    }
}

pub const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
pub const WEEKDAYS_SHORT: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
pub const MONTHS: [&str; 12] = [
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

/// `Thursday, 17 December`.
pub fn fmt_long_date(d: NaiveDate) -> String {
    long_date(d, crate::core::i18n::is_ru())
}

const RU_WEEKDAYS: [&str; 7] = ["Понедельник", "Вторник", "Среда", "Четверг", "Пятница", "Суббота", "Воскресенье"];
/// "25 декабря"
const RU_MONTHS_OF: [&str; 12] = [
    "января", "февраля", "марта", "апреля", "мая", "июня", "июля", "августа", "сентября", "октября", "ноября", "декабря",
];

fn long_date(d: NaiveDate, ru: bool) -> String {
    let (day, month) = (d.weekday().num_days_from_monday() as usize, d.month0() as usize);
    if ru {
        return format!("{}, {} {}", RU_WEEKDAYS[day], d.day(), RU_MONTHS_OF[month]);
    }
    format!("{}, {} {}", WEEKDAYS[day], d.day(), MONTHS[month])
}

/// `Thu 17 Dec`.
/// `Mon`, `Пн`; one letter where English has no room for three.
pub fn weekday_label(d: NaiveDate, narrow: bool) -> &'static str {
    let i = d.weekday().num_days_from_monday() as usize;
    if crate::core::i18n::is_ru() {
        ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"][i]
    } else if narrow {
        &WEEKDAYS_SHORT[i][..1]
    } else {
        WEEKDAYS_SHORT[i]
    }
}

pub fn fmt_short_date(d: NaiveDate) -> String {
    if crate::core::i18n::is_ru() {
        let month: String = RU_MONTHS_OF[d.month0() as usize].chars().take(3).collect();
        let day = ["пн", "вт", "ср", "чт", "пт", "сб", "вс"][d.weekday().num_days_from_monday() as usize];
        return format!("{day}, {} {month}", d.day());
    }
    format!(
        "{} {} {}",
        WEEKDAYS_SHORT[d.weekday().num_days_from_monday() as usize],
        d.day(),
        &MONTHS[d.month0() as usize][..3]
    )
}

// ------------------------------------------------------------------ world clock

/// One world-clock line: display name and IANA zone.
#[derive(Debug, Clone, PartialEq)]
pub struct ZoneLine {
    pub name: String,
    pub zone: String,
}

/// Default zones of the original widget.
pub const DEFAULT_ZONES: [&str; 5] = [
    "Tallinn=Europe/Tallinn",
    "Istanbul=Europe/Istanbul",
    "London=Europe/London",
    "New York=America/New_York",
    "Tokyo=Asia/Tokyo",
];

/// `Name=Zone` or just `Zone` (name then is the last path part with `_` as spaces).
pub fn parse_zone_line(line: &str) -> Option<ZoneLine> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    Some(match line.split_once('=') {
        Some((n, z)) if !n.trim().is_empty() => ZoneLine {
            name: n.trim().to_string(),
            zone: z.trim().to_string(),
        },
        _ => ZoneLine {
            name: line
                .rsplit('/')
                .next()
                .unwrap_or(line)
                .replace('_', " ")
                .trim_start_matches('=')
                .to_string(),
            zone: line.trim_start_matches('=').to_string(),
        },
    })
}

/// A relative-day label and offset to the phone's zone: `Today, +2h`.
pub fn zone_day_note(local: NaiveDateTime, zone: NaiveDateTime) -> String {
    let day = (zone.date() - local.date()).num_days();
    let word = match day {
        d if d > 0 => "Tomorrow",
        d if d < 0 => "Yesterday",
        _ => "Today",
    };
    let diff_min = (zone - local).num_minutes();
    if diff_min == 0 {
        return word.to_string();
    }
    let sign = if diff_min > 0 { '+' } else { '-' };
    let a = diff_min.abs();
    if a % 60 == 0 {
        format!("{word}, {sign}{}h", a / 60)
    } else {
        format!("{word}, {sign}{}h{:02}", a / 60, a % 60)
    }
}

// ------------------------------------------------------------------ calendar

/// First weekday of a week: `Monday` (default) or `Sunday`.
pub fn week_start(sunday_first: bool) -> Weekday {
    if sunday_first {
        Weekday::Sun
    } else {
        Weekday::Mon
    }
}

/// One cell of a month grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DayCell {
    pub day: u32,
    /// Belongs to the previous/next month.
    pub out: bool,
    pub weekend: bool,
    pub today: bool,
}

/// Cells (always whole weeks) of `year`-`month`; `today` marks one date.
pub fn month_grid(
    year: i32,
    month: u32,
    first: Weekday,
    today: Option<NaiveDate>,
) -> Vec<DayCell> {
    let Some(start) = NaiveDate::from_ymd_opt(year, month, 1) else {
        return Vec::new();
    };
    let lead = (start.weekday().num_days_from_monday() + 7 - first.num_days_from_monday()) % 7;
    let mut d = start - Duration::days(lead as i64);
    let in_month = (days_in_month(year, month) + lead).div_ceil(7) * 7;
    (0..in_month)
        .map(|_| {
            let cell = DayCell {
                day: d.day(),
                out: d.month() != month,
                weekend: matches!(d.weekday(), Weekday::Sat | Weekday::Sun),
                today: today == Some(d),
            };
            d += Duration::days(1);
            cell
        })
        .collect()
}

pub fn days_in_month(year: i32, month: u32) -> u32 {
    let (ny, nm) = if month == 12 {
        (year + 1, 1)
    } else {
        (year, month + 1)
    };
    let first = NaiveDate::from_ymd_opt(year, month, 1).unwrap_or_default();
    let next = NaiveDate::from_ymd_opt(ny, nm, 1).unwrap_or_default();
    (next - first).num_days() as u32
}

/// `(year, month)` shifted by `delta` months.
pub fn add_months(year: i32, month: u32, delta: i32) -> (i32, u32) {
    let idx = year * 12 + month as i32 - 1 + delta;
    (idx.div_euclid(12), idx.rem_euclid(12) as u32 + 1)
}

/// Week number: ISO for Monday-first weeks, "week 1 contains Jan 1" for Sunday-first.
pub fn week_number(d: NaiveDate, first: Weekday) -> u32 {
    if first == Weekday::Mon {
        return d.iso_week().week();
    }
    let jan1 = NaiveDate::from_ymd_opt(d.year(), 1, 1).unwrap_or(d);
    let lead = (jan1.weekday().num_days_from_monday() + 7 - first.num_days_from_monday()) % 7;
    let elapsed = (d - jan1).num_days() as u32;
    1 + (elapsed + lead) / 7
}

// ------------------------------------------------------------------ progress

/// Fractions elapsed of the day, week, month and year containing `now`.
pub fn progress_fractions(now: NaiveDateTime, first: Weekday) -> [f64; 4] {
    let d = now.date();
    let frac = |a: NaiveDateTime, b: NaiveDateTime| {
        ((now - a).num_milliseconds() as f64 / (b - a).num_milliseconds() as f64).clamp(0.0, 1.0)
    };
    let midnight = |x: NaiveDate| x.and_hms_opt(0, 0, 0).unwrap_or_default();
    let wk0 = d - Duration::days(((d.weekday().num_days_from_monday() + 7 - first.num_days_from_monday()) % 7) as i64);
    let (nm_y, nm_m) = add_months(d.year(), d.month(), 1);
    [
        frac(midnight(d), midnight(d + Duration::days(1))),
        frac(midnight(wk0), midnight(wk0 + Duration::days(7))),
        frac(
            midnight(NaiveDate::from_ymd_opt(d.year(), d.month(), 1).unwrap_or(d)),
            midnight(NaiveDate::from_ymd_opt(nm_y, nm_m, 1).unwrap_or(d)),
        ),
        frac(
            midnight(NaiveDate::from_ymd_opt(d.year(), 1, 1).unwrap_or(d)),
            midnight(NaiveDate::from_ymd_opt(d.year() + 1, 1, 1).unwrap_or(d)),
        ),
    ]
}

// ------------------------------------------------------------------ word clock

const NUM_WORDS: [&str; 12] = [
    "twelve", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    "eleven",
];

/// The time in Russian words to the nearest five minutes: `("почти", ["без", "двадцати", "пять"])`.
pub fn time_in_russian(hour: u32, minute: u32) -> (&'static str, Vec<&'static str>) {
    const HOURS: [&str; 12] = ["двенадцать", "час", "два", "три", "четыре", "пять", "шесть", "семь", "восемь", "девять", "десять", "одиннадцать"];
    /// "пять минут шестого": the hour that has begun
    const OF: [&str; 12] = [
        "двенадцатого", "первого", "второго", "третьего", "четвёртого", "пятого", "шестого", "седьмого", "восьмого", "девятого", "десятого",
        "одиннадцатого",
    ];
    let total = hour * 60 + minute;
    let r = (total + 2) / 5 * 5;
    let lead = match r.cmp(&total) {
        std::cmp::Ordering::Equal => "ровно",
        std::cmp::Ordering::Less => "только что",
        std::cmp::Ordering::Greater => "почти",
    };
    let (h, m) = (r / 60 % 24, r % 60);
    let next = ((h + 1) % 12) as usize;
    let words = match m {
        0 => match h % 12 {
            1 => vec!["час"],
            2..=4 => vec![HOURS[(h % 12) as usize], "часа"],
            _ => vec![HOURS[(h % 12) as usize], "часов"],
        },
        5 => vec!["пять", "минут", OF[next]],
        10 => vec!["десять", "минут", OF[next]],
        15 => vec!["четверть", OF[next]],
        20 => vec!["двадцать", "минут", OF[next]],
        25 => vec!["двадцать", "пять", "минут", OF[next]],
        30 => vec!["половина", OF[next]],
        35 => vec!["без", "двадцати", "пяти", HOURS[next]],
        40 => vec!["без", "двадцати", HOURS[next]],
        45 => vec!["без", "четверти", HOURS[next]],
        50 => vec!["без", "десяти", HOURS[next]],
        _ => vec!["без", "пяти", HOURS[next]],
    };
    (lead, words)
}

/// The time in words to the nearest five minutes: `("it's just after", ["quarter","past","ten"])`.
pub fn time_in_words(hour: u32, minute: u32) -> (&'static str, Vec<&'static str>) {
    let total = (hour * 60 + minute) as i32;
    let r = ((total as f64 / 5.0).round() as i32) * 5;
    let lead = if r == total {
        "it's"
    } else if total > r {
        "it's just after"
    } else {
        "it's almost"
    };
    let m = r.rem_euclid(60) as u32;
    let hr = (r / 60 % 24) as u32;
    let name = |x: u32| NUM_WORDS[(x % 12) as usize];
    let minutes = |m: u32| match m {
        5 => "five",
        10 => "ten",
        15 => "quarter",
        20 => "twenty",
        25 => "twenty-five",
        _ => "half",
    };
    let main = if m == 0 {
        match hr {
            0 => vec!["midnight"],
            12 => vec!["noon"],
            _ => vec![name(hr), "o'clock"],
        }
    } else if m <= 30 {
        vec![minutes(m), "past", name(hr)]
    } else {
        vec![minutes(60 - m), "to", name(hr + 1)]
    };
    (lead, main)
}

// ------------------------------------------------------------------ countdown

/// `YYYY-MM-DD[ HH:MM[:SS]]` (also with `T`); `None` when malformed or not a real date.
pub fn parse_target(text: &str) -> Option<NaiveDateTime> {
    let t = text.trim();
    let (date, time) = match t.split_once([' ', 'T']) {
        Some((d, tm)) => (d, tm.trim()),
        None => (t, ""),
    };
    let mut dp = date.split('-');
    let (y, m, d) = (dp.next()?, dp.next()?, dp.next()?);
    if dp.next().is_some() || y.len() != 4 || m.len() != 2 || d.len() != 2 {
        return None;
    }
    let date = NaiveDate::from_ymd_opt(y.parse().ok()?, m.parse().ok()?, d.parse().ok()?)?;
    let (mut hh, mut mm, mut ss) = (0u32, 0u32, 0u32);
    if !time.is_empty() {
        let mut tp = time.split(':');
        hh = tp.next()?.parse().ok()?;
        mm = tp.next()?.parse().ok()?;
        if let Some(s) = tp.next() {
            ss = s.parse().ok()?;
        }
        if tp.next().is_some() {
            return None;
        }
    }
    date.and_hms_opt(hh, mm, ss)
}

/// `12d 3h`, `5h 07m` or `4:09`; prefixed with `+` once the target has passed.
pub fn fmt_countdown(diff_ms: i64) -> String {
    let past = diff_ms < 0;
    let d = diff_ms.abs();
    let (days, hrs, mins, secs) = (
        d / 86_400_000,
        (d % 86_400_000) / 3_600_000,
        (d % 3_600_000) / 60_000,
        (d % 60_000) / 1000,
    );
    let body = if days > 0 {
        format!("{days}d {hrs}h")
    } else if hrs > 0 {
        format!("{hrs}h {mins:02}m")
    } else {
        format!("{mins}:{secs:02}")
    };
    if past {
        format!("+{body}")
    } else {
        body
    }
}

/// Parses `1`, `5`, `25` ... (minutes, one per line) into milliseconds, at most 8 presets.
pub fn parse_presets(lines: &[String]) -> Vec<i64> {
    let v: Vec<i64> = lines
        .iter()
        .filter_map(|l| l.trim().parse::<f64>().ok())
        .filter(|m| *m > 0.0 && *m <= 24.0 * 60.0)
        .map(|m| (m * 60_000.0).round() as i64)
        .take(8)
        .collect();
    if v.is_empty() {
        [1, 3, 5, 10, 15, 25].iter().map(|m| m * 60_000).collect()
    } else {
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(y: i32, mo: u32, d: u32, h: u32, mi: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(y, mo, d)
            .unwrap()
            .and_hms_opt(h, mi, 0)
            .unwrap()
    }

    #[test]
    fn formats() {
        assert_eq!(fmt_hm(0, 5, true), "12:05 AM");
        assert_eq!(fmt_hm(13, 7, true), "1:07 PM");
        assert_eq!(fmt_hm(9, 3, false), "09:03");
        assert_eq!(fmt_dur(90 * 60_000), "1h 30m");
        assert_eq!(fmt_dur(26 * 3_600_000), "1d 2h");
        assert_eq!(fmt_dur(12 * 60_000), "12m");
        assert_eq!(fmt_timer(61_001), "1:02");
        assert_eq!(fmt_timer(3_600_000), "1:00:00");
        assert_eq!(fmt_stopwatch(61_230), "1:01.23");
        assert_eq!(fmt_stopwatch(3_661_000), "1:01:01.00");
        assert_eq!(long_date(dt(2026, 12, 17, 0, 0).date(), false), "Thursday, 17 December");
        assert_eq!(long_date(dt(2026, 12, 17, 0, 0).date(), true), "Четверг, 17 декабря");
    }

    #[test]
    fn zones() {
        // 2026-12-17 12:00 UTC
        let ms = dt(2026, 12, 17, 12, 0).and_utc().timestamp_millis();
        assert_eq!(zone_civil(ms, "Asia/Tokyo").unwrap(), dt(2026, 12, 17, 21, 0));
        assert_eq!(zone_civil(ms, "America/New_York").unwrap(), dt(2026, 12, 17, 7, 0));
        assert_eq!(zone_civil(ms, "Asia/Kolkata").unwrap(), dt(2026, 12, 17, 17, 30));
        assert!(zone_civil(ms, "Mars/Base").is_none());
        // summer time: London is UTC+1 in July
        let july = dt(2026, 7, 1, 12, 0).and_utc().timestamp_millis();
        assert_eq!(zone_civil(july, "Europe/London").unwrap(), dt(2026, 7, 1, 13, 0));
    }

    #[test]
    fn zone_lines() {
        assert_eq!(
            parse_zone_line("New York=America/New_York").unwrap(),
            ZoneLine { name: "New York".into(), zone: "America/New_York".into() }
        );
        let z = parse_zone_line("America/Los_Angeles").unwrap();
        assert_eq!(z.name, "Los Angeles");
        assert_eq!(z.zone, "America/Los_Angeles");
        assert!(parse_zone_line("  ").is_none());
    }

    #[test]
    fn day_notes() {
        let l = dt(2026, 12, 17, 22, 0);
        assert_eq!(zone_day_note(l, dt(2026, 12, 18, 7, 0)), "Tomorrow, +9h");
        assert_eq!(zone_day_note(l, dt(2026, 12, 17, 17, 0)), "Today, -5h");
        assert_eq!(zone_day_note(l, l), "Today");
        assert_eq!(zone_day_note(l, dt(2026, 12, 18, 3, 30)), "Tomorrow, +5h30");
    }

    #[test]
    fn grids() {
        // December 2026 starts on a Tuesday
        let today = NaiveDate::from_ymd_opt(2026, 12, 17);
        let g = month_grid(2026, 12, Weekday::Mon, today);
        assert_eq!(g.len() % 7, 0);
        assert_eq!(g.len(), 35);
        assert_eq!((g[0].day, g[0].out), (30, true)); // Mon 30 Nov
        assert_eq!((g[1].day, g[1].out), (1, false));
        assert!(g.iter().find(|c| c.today).unwrap().day == 17);
        let g = month_grid(2026, 12, Weekday::Sun, None);
        assert_eq!((g[0].day, g[0].out), (29, true)); // Sun 29 Nov
        // February 2026 starts on Sunday: a Monday-first grid needs 5 weeks, 28 days exactly
        assert_eq!(month_grid(2026, 2, Weekday::Sun, None).len(), 28);
        assert_eq!(month_grid(2026, 2, Weekday::Mon, None).len(), 35);
        assert_eq!(days_in_month(2028, 2), 29);
        assert_eq!(add_months(2026, 12, 1), (2027, 1));
        assert_eq!(add_months(2026, 1, -1), (2025, 12));
    }

    #[test]
    fn weeks() {
        let d = NaiveDate::from_ymd_opt(2026, 12, 17).unwrap();
        assert_eq!(week_number(d, Weekday::Mon), 51);
        assert_eq!(week_number(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(), Weekday::Mon), 1);
        assert_eq!(week_number(NaiveDate::from_ymd_opt(2026, 1, 1).unwrap(), Weekday::Sun), 1);
        assert_eq!(week_number(d, Weekday::Sun), 51);
    }

    #[test]
    fn progress() {
        // 2026-07-02 12:00 : day 50%, July 2 is 1.5/31 of month
        let p = progress_fractions(dt(2026, 7, 2, 12, 0), Weekday::Mon);
        assert!((p[0] - 0.5).abs() < 1e-9);
        assert!((p[2] - 1.5 / 31.0).abs() < 1e-9);
        // Thursday noon: 3.5 of 7 days
        assert!((p[1] - 3.5 / 7.0).abs() < 1e-9);
        assert!((p[3] - (182.5 / 365.0)).abs() < 1e-9);
        let new_year = progress_fractions(dt(2026, 1, 1, 0, 0), Weekday::Mon);
        assert_eq!(new_year[0], 0.0);
        assert_eq!(new_year[3], 0.0);
    }

    #[test]
    fn words() {
        assert_eq!(time_in_words(10, 15), ("it's", vec!["quarter", "past", "ten"]));
        assert_eq!(time_in_words(10, 17), ("it's just after", vec!["quarter", "past", "ten"]));
        assert_eq!(time_in_words(10, 13), ("it's almost", vec!["quarter", "past", "ten"]));
        assert_eq!(time_in_words(10, 45), ("it's", vec!["quarter", "to", "eleven"]));
        assert_eq!(time_in_words(0, 0), ("it's", vec!["midnight"]));
        assert_eq!(time_in_words(12, 0), ("it's", vec!["noon"]));
        assert_eq!(time_in_words(15, 0), ("it's", vec!["three", "o'clock"]));
        assert_eq!(time_in_words(11, 58), ("it's almost", vec!["noon"]));
        assert_eq!(time_in_words(23, 58), ("it's almost", vec!["midnight"]));
        assert_eq!(time_in_words(3, 30), ("it's", vec!["half", "past", "three"]));
        assert_eq!(time_in_words(3, 35), ("it's", vec!["twenty-five", "to", "four"]));
    }

    #[test]
    fn targets() {
        assert_eq!(parse_target("2027-01-01 00:00"), Some(dt(2027, 1, 1, 0, 0)));
        assert_eq!(parse_target("2027-01-01T08:30"), Some(dt(2027, 1, 1, 8, 30)));
        assert_eq!(parse_target("2027-01-01"), Some(dt(2027, 1, 1, 0, 0)));
        assert_eq!(parse_target("2027-02-30"), None);
        assert_eq!(parse_target("2027-1-1"), None);
        assert_eq!(parse_target("2027-01-01 24:00"), None);
        assert_eq!(parse_target("soon"), None);
    }

    #[test]
    fn countdowns() {
        assert_eq!(fmt_countdown(2 * 86_400_000 + 3 * 3_600_000 + 5), "2d 3h");
        assert_eq!(fmt_countdown(5 * 3_600_000 + 7 * 60_000), "5h 07m");
        assert_eq!(fmt_countdown(4 * 60_000 + 9000), "4:09");
        assert_eq!(fmt_countdown(-61_000), "+1:01");
    }

    #[test]
    fn presets() {
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(parse_presets(&l(&["1", "5", "x", "-3", "0.5"])), vec![60_000, 300_000, 30_000]);
        assert_eq!(parse_presets(&[]).len(), 6);
        assert_eq!(parse_presets(&l(&["1"; 12])).len(), 8);
    }

    #[test]
    fn local_roundtrip() {
        let t = dt(2026, 6, 15, 9, 30);
        assert_eq!(local_civil(local_to_ms(t)), t);
    }

    #[test]
    fn russian_words_for_the_time() {
        let say = |h, m| {
            let (lead, words) = time_in_russian(h, m);
            format!("{lead} {}", words.join(" "))
        };
        assert_eq!(say(16, 39), "почти без двадцати пять");
        assert_eq!(say(17, 5), "ровно пять минут шестого");
        assert_eq!(say(17, 31), "только что половина шестого");
        assert_eq!(say(12, 45), "ровно без четверти час");
        assert_eq!(say(13, 0), "ровно час");
        assert_eq!(say(23, 59), "почти двенадцать часов");
        assert_eq!(say(0, 15), "ровно четверть первого");
        assert_eq!(say(15, 0), "ровно три часа");
    }
}
