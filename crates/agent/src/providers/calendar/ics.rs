//! A small iCalendar (RFC 5545) reader: the parts calendar apps export - events, all-day
//! events, time zones, durations, `EXDATE`, overridden occurrences and the common `RRULE`s
//! (`DAILY`/`WEEKLY`/`MONTHLY`/`YEARLY` with `INTERVAL`, `COUNT`, `UNTIL`, `BYDAY`, `BYMONTHDAY`).

use std::collections::{BTreeMap, HashSet};

use chrono::{Datelike, Duration, LocalResult, NaiveDate, NaiveDateTime, TimeZone, Weekday};

/// One occurrence of an event (epoch milliseconds).
#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub start: i64,
    pub end: i64,
    pub title: String,
    pub location: String,
    pub all_day: bool,
}

/// Calendar name (`X-WR-CALNAME`) and the occurrences overlapping `[from, to)`.
pub struct Parsed {
    pub name: Option<String>,
    pub events: Vec<Event>,
}

#[derive(Debug, Clone, Copy)]
enum Zone {
    Local,
    Utc,
    Named(chrono_tz::Tz),
}

#[derive(Debug, Clone)]
struct Prop {
    name: String,
    params: BTreeMap<String, String>,
    value: String,
}

fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.replace("\r\n", "\n").replace('\r', "\n").split('\n') {
        if let Some(rest) = raw.strip_prefix([' ', '\t']) {
            if let Some(last) = out.last_mut() {
                last.push_str(rest);
                continue;
            }
        }
        out.push(raw.to_string());
    }
    out
}

fn parse_prop(line: &str) -> Option<Prop> {
    // the first ':' outside double quotes ends the name/params part
    let mut in_q = false;
    let mut colon = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_q = !in_q,
            ':' if !in_q => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.trim().to_uppercase();
    let params = parts
        .filter_map(|p| p.split_once('='))
        .map(|(k, v)| (k.trim().to_uppercase(), v.trim().trim_matches('"').to_string()))
        .collect();
    Some(Prop { name, params, value: value.to_string() })
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') | Some('N') => out.push('\n'),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `20261217`, `20261217T093000`, `20261217T093000Z` -> (civil time, date-only, zone).
fn parse_dt(p: &Prop) -> Option<(NaiveDateTime, bool, Zone)> {
    parse_dt_value(&p.value, p)
}

fn parse_dt_value(v: &str, p: &Prop) -> Option<(NaiveDateTime, bool, Zone)> {
    let v = v.trim();
    let date_only = p.params.get("VALUE").is_some_and(|x| x == "DATE") || (v.len() == 8 && !v.contains('T'));
    let date = NaiveDate::parse_from_str(v.get(..8)?, "%Y%m%d").ok()?;
    if date_only {
        return Some((date.and_hms_opt(0, 0, 0)?, true, Zone::Local));
    }
    let t = v.get(9..15)?;
    let (h, m, s): (u32, u32, u32) = (t[0..2].parse().ok()?, t[2..4].parse().ok()?, t[4..6].parse().ok()?);
    let civil = date.and_hms_opt(h, m, s)?;
    let zone = if v.ends_with('Z') {
        Zone::Utc
    } else if let Some(tz) = p.params.get("TZID").and_then(|z| z.parse::<chrono_tz::Tz>().ok()) {
        Zone::Named(tz)
    } else {
        Zone::Local
    };
    Some((civil, false, zone))
}

fn to_ms(t: NaiveDateTime, z: Zone) -> i64 {
    fn pick<T: TimeZone>(r: LocalResult<chrono::DateTime<T>>, t: NaiveDateTime) -> i64 {
        match r {
            LocalResult::Single(x) => x.timestamp_millis(),
            LocalResult::Ambiguous(a, _) => a.timestamp_millis(),
            LocalResult::None => t.and_utc().timestamp_millis(),
        }
    }
    match z {
        Zone::Utc => t.and_utc().timestamp_millis(),
        Zone::Local => pick(chrono::Local.from_local_datetime(&t), t),
        Zone::Named(tz) => pick(tz.from_local_datetime(&t), t),
    }
}

/// `PT1H30M`, `P1D`, `P1W` -> milliseconds.
fn parse_duration(s: &str) -> Option<i64> {
    let s = s.trim();
    let (neg, s) = match s.strip_prefix('-') {
        Some(r) => (true, r),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    let s = s.strip_prefix('P')?;
    let (mut total, mut num, mut time) = (0i64, String::new(), false);
    for c in s.chars() {
        match c {
            'T' => time = true,
            '0'..='9' => num.push(c),
            _ => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                total += n * match (c, time) {
                    ('W', _) => 7 * 86_400_000,
                    ('D', _) => 86_400_000,
                    ('H', true) => 3_600_000,
                    ('M', true) => 60_000,
                    ('S', true) => 1000,
                    _ => return None,
                };
            }
        }
    }
    Some(if neg { -total } else { total })
}

#[derive(Debug, Default)]
struct Rule {
    freq: String,
    interval: i64,
    count: Option<usize>,
    until: Option<NaiveDateTime>,
    by_day: Vec<Weekday>,
    by_month_day: Vec<i32>,
}

fn weekday_of(s: &str) -> Option<Weekday> {
    let s = s.trim().trim_start_matches(['+', '-', '0', '1', '2', '3', '4', '5', '6', '7', '8', '9']);
    match s {
        "MO" => Some(Weekday::Mon),
        "TU" => Some(Weekday::Tue),
        "WE" => Some(Weekday::Wed),
        "TH" => Some(Weekday::Thu),
        "FR" => Some(Weekday::Fri),
        "SA" => Some(Weekday::Sat),
        "SU" => Some(Weekday::Sun),
        _ => None,
    }
}

fn parse_rule(v: &str) -> Option<Rule> {
    let mut r = Rule { interval: 1, ..Rule::default() };
    for part in v.split(';') {
        let (k, val) = part.split_once('=')?;
        match k.to_uppercase().as_str() {
            "FREQ" => r.freq = val.to_uppercase(),
            "INTERVAL" => r.interval = val.parse::<i64>().ok()?.max(1),
            "COUNT" => r.count = val.parse().ok(),
            "UNTIL" => {
                let p = Prop { name: String::new(), params: BTreeMap::new(), value: val.to_string() };
                r.until = parse_dt(&p).map(|(t, date_only, _)| {
                    if date_only { t + Duration::days(1) - Duration::seconds(1) } else { t }
                });
            }
            "BYDAY" => r.by_day = val.split(',').filter_map(weekday_of).collect(),
            "BYMONTHDAY" => r.by_month_day = val.split(',').filter_map(|d| d.parse().ok()).collect(),
            _ => {}
        }
    }
    matches!(r.freq.as_str(), "DAILY" | "WEEKLY" | "MONTHLY" | "YEARLY").then_some(r)
}

fn add_months(d: NaiveDate, n: i64) -> Option<NaiveDate> {
    let idx = d.year() as i64 * 12 + d.month0() as i64 + n;
    NaiveDate::from_ymd_opt(idx.div_euclid(12) as i32, idx.rem_euclid(12) as u32 + 1, d.day())
}

/// Start civil times of a recurring event, in order, until `limit` (a bound on the civil time).
fn occurrences(first: NaiveDateTime, r: &Rule, limit: NaiveDateTime) -> Vec<NaiveDateTime> {
    let mut out = Vec::new();
    let (mut n, mut guard) = (0usize, 0);
    let mut push = |t: NaiveDateTime, out: &mut Vec<NaiveDateTime>| -> bool {
        if t < first {
            return true;
        }
        if r.until.is_some_and(|u| t > u) || t > limit || r.count.is_some_and(|c| n >= c) {
            return false;
        }
        n += 1;
        out.push(t);
        true
    };
    match r.freq.as_str() {
        "DAILY" => {
            let mut t = first;
            while guard < 20_000 {
                guard += 1;
                if (r.by_day.is_empty() || r.by_day.contains(&t.weekday())) && !push(t, &mut out) {
                    break;
                }
                if t > limit {
                    break;
                }
                t += Duration::days(r.interval);
            }
        }
        "WEEKLY" => {
            let days: Vec<Weekday> = if r.by_day.is_empty() { vec![first.weekday()] } else { r.by_day.clone() };
            // week anchor: Monday of the first event's week
            let mut monday = first.date() - Duration::days(first.weekday().num_days_from_monday() as i64);
            'outer: while guard < 5_000 {
                guard += 1;
                let mut week: Vec<NaiveDate> = days.iter().map(|d| monday + Duration::days(d.num_days_from_monday() as i64)).collect();
                week.sort();
                for d in week {
                    let t = d.and_time(first.time());
                    if t >= first && !push(t, &mut out) {
                        break 'outer;
                    }
                }
                if monday.and_time(first.time()) > limit {
                    break;
                }
                monday += Duration::weeks(r.interval);
            }
        }
        "MONTHLY" => {
            let mut k = 0i64;
            while guard < 2_000 {
                guard += 1;
                let base = NaiveDate::from_ymd_opt(first.year(), first.month(), 1).and_then(|d| add_months(d, k));
                let Some(base) = base else { break };
                let days: Vec<i32> = if r.by_month_day.is_empty() { vec![first.day() as i32] } else { r.by_month_day.clone() };
                let mut month_days: Vec<NaiveDate> = days
                    .iter()
                    .filter_map(|d| NaiveDate::from_ymd_opt(base.year(), base.month(), *d as u32))
                    .collect();
                month_days.sort();
                for d in month_days {
                    if !push(d.and_time(first.time()), &mut out) {
                        return out;
                    }
                }
                if base.and_time(first.time()) > limit {
                    break;
                }
                k += r.interval;
            }
        }
        _ => {
            let mut y = 0i64;
            while guard < 500 {
                guard += 1;
                if let Some(d) = NaiveDate::from_ymd_opt(first.year() + y as i32, first.month(), first.day()) {
                    if !push(d.and_time(first.time()), &mut out) {
                        break;
                    }
                    if d.and_time(first.time()) > limit {
                        break;
                    }
                }
                y += r.interval;
            }
        }
    }
    out
}

/// Parses an `.ics` text and returns the occurrences overlapping `[from, to)` (epoch ms).
pub fn parse(text: &str, from: i64, to: i64) -> Parsed {
    let lines = unfold(text);
    let mut name = None;
    let mut blocks: Vec<Vec<Prop>> = Vec::new();
    let mut cur: Option<Vec<Prop>> = None;
    for l in &lines {
        let Some(p) = parse_prop(l) else { continue };
        match (p.name.as_str(), p.value.as_str()) {
            ("BEGIN", "VEVENT") => cur = Some(Vec::new()),
            ("END", "VEVENT") => blocks.extend(cur.take()),
            ("X-WR-CALNAME", v) if cur.is_none() => name = Some(unescape(v)),
            _ => {
                if let Some(c) = cur.as_mut() {
                    c.push(p);
                }
            }
        }
    }
    // overridden occurrences: (uid, original start) pairs the master must skip
    let mut overridden: HashSet<(String, i64)> = HashSet::new();
    for b in &blocks {
        let get = |n: &str| b.iter().find(|p| p.name == n);
        if let (Some(uid), Some(rid)) = (get("UID"), get("RECURRENCE-ID")) {
            if let Some((t, _, z)) = parse_dt(rid) {
                overridden.insert((uid.value.clone(), to_ms(t, z)));
            }
        }
    }
    let mut events = Vec::new();
    for b in &blocks {
        let get = |n: &str| b.iter().find(|p| p.name == n);
        if get("STATUS").is_some_and(|s| s.value.eq_ignore_ascii_case("CANCELLED")) {
            continue;
        }
        let Some(start_p) = get("DTSTART") else { continue };
        let Some((start_civil, all_day, zone)) = parse_dt(start_p) else { continue };
        let start_ms = to_ms(start_civil, zone);
        let dur = if let Some(e) = get("DTEND") {
            parse_dt(e).map(|(t, _, z)| to_ms(t, z) - start_ms)
        } else {
            get("DURATION").and_then(|d| parse_duration(&d.value))
        }
        .unwrap_or(if all_day { 86_400_000 } else { 0 })
        .max(0);
        let title = get("SUMMARY").map(|p| unescape(&p.value)).unwrap_or_default();
        let location = get("LOCATION").map(|p| unescape(&p.value)).unwrap_or_default();
        let uid = get("UID").map(|p| p.value.clone()).unwrap_or_default();
        let is_override = get("RECURRENCE-ID").is_some();
        let mut starts: Vec<NaiveDateTime> = vec![start_civil];
        if let (Some(rule), false) = (get("RRULE").and_then(|r| parse_rule(&r.value)), is_override) {
            let limit = chrono::DateTime::from_timestamp_millis(to + 86_400_000 * 2)
                .map(|d| d.naive_utc())
                .unwrap_or(start_civil);
            starts = occurrences(start_civil, &rule, limit + Duration::days(1));
        }
        let mut exdates: HashSet<i64> = HashSet::new();
        for ex in b.iter().filter(|p| p.name == "EXDATE") {
            for v in ex.value.split(',') {
                if let Some((t, _, z)) = parse_dt_value(v, ex) {
                    exdates.insert(to_ms(t, z));
                }
            }
        }
        for s in starts {
            let s_ms = to_ms(s, zone);
            if exdates.contains(&s_ms) || (!is_override && overridden.contains(&(uid.clone(), s_ms))) {
                continue;
            }
            let end = s_ms + dur;
            if end > from && s_ms < to || (dur == 0 && s_ms >= from && s_ms < to) {
                events.push(Event { start: s_ms, end, title: title.clone(), location: location.clone(), all_day });
            }
        }
    }
    events.sort_by(|a, b| a.start.cmp(&b.start).then(a.title.cmp(&b.title)));
    Parsed { name, events }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(y: i32, m: u32, d: u32, h: u32, mi: u32) -> i64 {
        NaiveDate::from_ymd_opt(y, m, d).unwrap().and_hms_opt(h, mi, 0).unwrap().and_utc().timestamp_millis()
    }
    const ALL: (i64, i64) = (0, i64::MAX / 4);

    fn wrap(body: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nX-WR-CALNAME:Work\r\n{body}END:VCALENDAR\r\n")
    }

    #[test]
    fn simple_utc_event_with_folding_and_escapes() {
        let ics = wrap("BEGIN:VEVENT\r\nUID:1\r\nDTSTART:20261217T090000Z\r\nDTEND:20261217T100000Z\r\nSUMMARY:Plan\\, review \r\n  with team\r\nLOCATION:Room 1\\; north\r\nEND:VEVENT\r\n");
        let p = parse(&ics, ALL.0, ALL.1);
        assert_eq!(p.name.as_deref(), Some("Work"));
        assert_eq!(p.events.len(), 1);
        let e = &p.events[0];
        assert_eq!((e.start, e.end), (utc(2026, 12, 17, 9, 0), utc(2026, 12, 17, 10, 0)));
        assert_eq!(e.title, "Plan, review  with team");
        assert_eq!(e.location, "Room 1; north");
        assert!(!e.all_day);
    }

    #[test]
    fn time_zone_and_duration() {
        let ics = wrap("BEGIN:VEVENT\r\nUID:2\r\nDTSTART;TZID=America/New_York:20261217T090000\r\nDURATION:PT1H30M\r\nSUMMARY:NY\r\nEND:VEVENT\r\n");
        let e = &parse(&ics, ALL.0, ALL.1).events[0];
        assert_eq!(e.start, utc(2026, 12, 17, 14, 0)); // EST = UTC-5
        assert_eq!(e.end - e.start, 90 * 60_000);
    }

    #[test]
    fn all_day() {
        let ics = wrap("BEGIN:VEVENT\r\nUID:3\r\nDTSTART;VALUE=DATE:20261224\r\nDTEND;VALUE=DATE:20261226\r\nSUMMARY:Holiday\r\nEND:VEVENT\r\n");
        let e = &parse(&ics, ALL.0, ALL.1).events[0];
        assert!(e.all_day);
        assert_eq!(e.end - e.start, 2 * 86_400_000);
    }

    #[test]
    fn window_filters() {
        let ics = wrap("BEGIN:VEVENT\r\nUID:4\r\nDTSTART:20261217T090000Z\r\nDTEND:20261217T100000Z\r\nSUMMARY:A\r\nEND:VEVENT\r\n");
        assert_eq!(parse(&ics, utc(2026, 12, 17, 9, 30), utc(2026, 12, 18, 0, 0)).events.len(), 1, "ongoing counts");
        assert_eq!(parse(&ics, utc(2026, 12, 17, 10, 0), utc(2026, 12, 18, 0, 0)).events.len(), 0, "already over");
        assert_eq!(parse(&ics, utc(2026, 12, 1, 0, 0), utc(2026, 12, 17, 9, 0)).events.len(), 0, "not yet");
    }

    #[test]
    fn weekly_rule_with_exdate_and_count() {
        let ics = wrap("BEGIN:VEVENT\r\nUID:5\r\nDTSTART:20261201T080000Z\r\nDTEND:20261201T083000Z\r\nRRULE:FREQ=WEEKLY;BYDAY=TU,TH;COUNT=6\r\nEXDATE:20261203T080000Z\r\nSUMMARY:Standup\r\nEND:VEVENT\r\n");
        let ev = parse(&ics, utc(2026, 11, 1, 0, 0), utc(2027, 3, 1, 0, 0)).events;
        // Tue 1, (Thu 3 excluded), Tue 8, Thu 10, Tue 15, Thu 17 = 6 occurrences minus exdate = 5
        let days: Vec<u32> = ev.iter().map(|e| chrono::DateTime::from_timestamp_millis(e.start).unwrap().day()).collect();
        assert_eq!(days, vec![1, 8, 10, 15, 17]);
    }

    #[test]
    fn daily_until_and_interval() {
        let ics = wrap("BEGIN:VEVENT\r\nUID:6\r\nDTSTART:20261201T080000Z\r\nDTEND:20261201T090000Z\r\nRRULE:FREQ=DAILY;INTERVAL=2;UNTIL=20261209T000000Z\r\nSUMMARY:X\r\nEND:VEVENT\r\n");
        let ev = parse(&ics, utc(2026, 11, 1, 0, 0), utc(2027, 3, 1, 0, 0)).events;
        assert_eq!(ev.len(), 4); // 1st, 3rd, 5th, 7th
    }

    #[test]
    fn monthly_and_yearly() {
        let m = wrap("BEGIN:VEVENT\r\nUID:7\r\nDTSTART:20261115T120000Z\r\nDTEND:20261115T130000Z\r\nRRULE:FREQ=MONTHLY;COUNT=3\r\nSUMMARY:M\r\nEND:VEVENT\r\n");
        assert_eq!(parse(&m, utc(2026, 11, 1, 0, 0), utc(2027, 12, 1, 0, 0)).events.len(), 3);
        let y = wrap("BEGIN:VEVENT\r\nUID:8\r\nDTSTART;VALUE=DATE:20200229\r\nRRULE:FREQ=YEARLY\r\nSUMMARY:Leap\r\nEND:VEVENT\r\n");
        let ev = parse(&y, utc(2026, 1, 1, 0, 0), utc(2033, 1, 1, 0, 0)).events;
        assert_eq!(ev.len(), 2, "2028 and 2032 have a 29 February in range");
    }

    #[test]
    fn overridden_and_cancelled() {
        let ics = wrap("BEGIN:VEVENT\r\nUID:9\r\nDTSTART:20261201T080000Z\r\nDTEND:20261201T090000Z\r\nRRULE:FREQ=DAILY;COUNT=3\r\nSUMMARY:Daily\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:9\r\nRECURRENCE-ID:20261202T080000Z\r\nDTSTART:20261202T150000Z\r\nDTEND:20261202T160000Z\r\nSUMMARY:Moved\r\nEND:VEVENT\r\n\
BEGIN:VEVENT\r\nUID:10\r\nDTSTART:20261201T100000Z\r\nSTATUS:CANCELLED\r\nSUMMARY:Gone\r\nEND:VEVENT\r\n");
        let ev = parse(&ics, utc(2026, 11, 1, 0, 0), utc(2027, 3, 1, 0, 0)).events;
        let titles: Vec<&str> = ev.iter().map(|e| e.title.as_str()).collect();
        assert_eq!(titles, vec!["Daily", "Moved", "Daily"]);
        assert_eq!(ev[1].start, utc(2026, 12, 2, 15, 0));
    }

    #[test]
    fn durations_and_garbage() {
        assert_eq!(parse_duration("PT45M"), Some(45 * 60_000));
        assert_eq!(parse_duration("P1DT2H"), Some(26 * 3_600_000));
        assert_eq!(parse_duration("P1W"), Some(7 * 86_400_000));
        assert_eq!(parse_duration("nope"), None);
        assert!(parse("not a calendar", 0, 10).events.is_empty());
        assert!(parse("", 0, 10).name.is_none());
    }
}
