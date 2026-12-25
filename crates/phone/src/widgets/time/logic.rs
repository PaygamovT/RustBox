//! Pure state of the timer, stopwatch, alarm and water-intake widgets. Every state lives in the
//! widget's data document and is *derived* from it at draw time (`now` is a parameter), so phone,
//! editor and restarts agree and nothing needs a background thread.

use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, Timelike};
use serde_json::{json, Value};

// ------------------------------------------------------------------ quick timer

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TimerState {
    /// When the running timer ends.
    pub ends_at: Option<i64>,
    /// Time left of a paused timer.
    pub left: i64,
    /// Length it was started with (0 = idle).
    pub total: i64,
}

impl TimerState {
    pub fn load(doc: Option<&Value>) -> TimerState {
        let d = doc.and_then(Value::as_object);
        let get = |k: &str| d.and_then(|d| d.get(k)).and_then(Value::as_i64);
        TimerState {
            ends_at: get("endsAt"),
            left: get("left").unwrap_or(0),
            total: get("total").unwrap_or(0),
        }
    }
    pub fn to_json(self) -> Value {
        json!({"endsAt": self.ends_at, "left": self.left, "total": self.total})
    }
    pub fn start(ms: i64, now: i64) -> TimerState {
        TimerState { ends_at: Some(now + ms), left: ms, total: ms }
    }
    pub fn idle(&self) -> bool {
        self.total == 0
    }
    pub fn remaining(&self, now: i64) -> i64 {
        self.ends_at.map_or(self.left, |e| (e - now).max(0))
    }
    /// The time ran out and nobody has dismissed it yet.
    pub fn ringing(&self, now: i64) -> bool {
        self.ends_at.is_some_and(|e| e <= now)
    }
    /// Play / pause (no effect while ringing).
    pub fn toggle(&mut self, now: i64) {
        match self.ends_at {
            Some(e) if e > now => {
                self.left = e - now;
                self.ends_at = None;
            }
            Some(_) => {}
            None => self.ends_at = Some(now + self.left),
        }
    }
    pub fn fraction_left(&self, now: i64) -> f32 {
        if self.total <= 0 {
            0.0
        } else {
            (self.remaining(now) as f32 / self.total as f32).clamp(0.0, 1.0)
        }
    }
}

// ------------------------------------------------------------------ stopwatch

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Stopwatch {
    pub start: Option<i64>,
    pub acc: i64,
    pub laps: Vec<i64>,
}

impl Stopwatch {
    pub fn load(doc: Option<&Value>) -> Stopwatch {
        let d = doc.and_then(Value::as_object);
        Stopwatch {
            start: d.and_then(|d| d.get("start")).and_then(Value::as_i64),
            acc: d.and_then(|d| d.get("acc")).and_then(Value::as_i64).unwrap_or(0),
            laps: d
                .and_then(|d| d.get("laps"))
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_i64).collect())
                .unwrap_or_default(),
        }
    }
    pub fn to_json(&self) -> Value {
        json!({"start": self.start, "acc": self.acc, "laps": self.laps})
    }
    pub fn elapsed(&self, now: i64) -> i64 {
        self.acc + self.start.map_or(0, |s| (now - s).max(0))
    }
    pub fn toggle(&mut self, now: i64) {
        match self.start {
            Some(_) => {
                self.acc = self.elapsed(now);
                self.start = None;
            }
            None => self.start = Some(now),
        }
    }
    /// While running: record a lap (total elapsed); while stopped: reset everything.
    pub fn lap_or_reset(&mut self, now: i64) {
        if self.start.is_some() {
            let e = self.elapsed(now);
            self.laps.push(e);
            if self.laps.len() > 50 {
                self.laps.remove(0);
            }
        } else {
            *self = Stopwatch::default();
        }
    }
    /// Split times (difference to the previous lap), newest last.
    pub fn splits(&self) -> Vec<i64> {
        let mut prev = 0;
        self.laps
            .iter()
            .map(|l| {
                let s = l - prev;
                prev = *l;
                s
            })
            .collect()
    }
}

// ------------------------------------------------------------------ alarms

#[derive(Debug, Clone, PartialEq)]
pub struct Alarm {
    pub hour: u32,
    pub minute: u32,
    pub on: bool,
}

impl Alarm {
    pub fn label(&self) -> String {
        format!("{:02}:{:02}", self.hour, self.minute)
    }
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Alarms {
    pub list: Vec<Alarm>,
    /// Key (`YYYY-MM-DD HH:MM`) of the occurrence the user already dismissed.
    pub dismissed: String,
}

pub const RING_MINUTES: i64 = 10;
pub const MAX_ALARMS: usize = 8;

fn civil_key(t: NaiveDateTime) -> String {
    t.format("%Y-%m-%d %H:%M").to_string()
}

impl Alarms {
    pub fn load(doc: Option<&Value>) -> Alarms {
        let d = doc.and_then(Value::as_object);
        let mut list: Vec<Alarm> = d
            .and_then(|d| d.get("alarms"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(|x| {
                        let (h, m) = x["time"].as_str()?.split_once(':')?;
                        let (hour, minute) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
                        (hour < 24 && minute < 60).then(|| Alarm {
                            hour,
                            minute,
                            on: x["on"].as_bool().unwrap_or(true),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        list.truncate(MAX_ALARMS);
        Alarms {
            list,
            dismissed: d
                .and_then(|d| d.get("dismissed"))
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
        }
    }
    pub fn to_json(&self) -> Value {
        json!({
            "alarms": self.list.iter().map(|a| json!({"time": a.label(), "on": a.on})).collect::<Vec<_>>(),
            "dismissed": self.dismissed,
        })
    }
    pub fn add(&mut self, hour: u32, minute: u32) {
        if self.list.len() < MAX_ALARMS && !self.list.iter().any(|a| a.hour == hour && a.minute == minute) {
            self.list.push(Alarm { hour, minute, on: true });
            self.list.sort_by_key(|a| (a.hour, a.minute));
        }
    }
    /// The alarm that is ringing now (started within the last [`RING_MINUTES`]) and not dismissed.
    pub fn ringing(&self, now: NaiveDateTime) -> Option<(usize, String)> {
        for (i, a) in self.list.iter().enumerate().filter(|(_, a)| a.on) {
            let at = now.date().and_hms_opt(a.hour, a.minute, 0)?;
            let key = civil_key(at);
            if now >= at && now < at + Duration::minutes(RING_MINUTES) && self.dismissed != key {
                return Some((i, key));
            }
        }
        None
    }
    /// The next enabled alarm strictly after `now`: its index and civil time.
    pub fn next(&self, now: NaiveDateTime) -> Option<(usize, NaiveDateTime)> {
        let mut best: Option<(usize, NaiveDateTime)> = None;
        for (i, a) in self.list.iter().enumerate().filter(|(_, a)| a.on) {
            let mut at = now.date().and_hms_opt(a.hour, a.minute, 0)?;
            if at <= now {
                at += Duration::days(1);
            }
            if best.is_none_or(|(_, b)| at < b) {
                best = Some((i, at));
            }
        }
        best
    }
}

/// Day word of an alarm date relative to today.
pub fn alarm_day(at: NaiveDate, today: NaiveDate) -> String {
    match (at - today).num_days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        _ => super::clockmath::fmt_short_date(at),
    }
}

// ------------------------------------------------------------------ water

#[derive(Debug, Clone, PartialEq)]
pub struct Water {
    pub day: String,
    pub log: Vec<u32>,
    /// When the next reminder is due (epoch ms), if reminders are on.
    pub due: Option<i64>,
}

pub const WATER_MAX_LOG: usize = 200;

impl Water {
    pub fn load(doc: Option<&Value>, today: &str) -> Water {
        let d = doc.and_then(Value::as_object);
        let day = d.and_then(|d| d.get("day")).and_then(Value::as_str).unwrap_or("");
        let fresh = day != today;
        Water {
            day: today.to_string(),
            log: if fresh {
                Vec::new()
            } else {
                d.and_then(|d| d.get("log"))
                    .and_then(Value::as_array)
                    .map(|a| a.iter().filter_map(|x| x.as_u64().map(|v| v as u32)).collect())
                    .unwrap_or_default()
            },
            due: if fresh { None } else { d.and_then(|d| d.get("due")).and_then(Value::as_i64) },
        }
    }
    pub fn to_json(&self) -> Value {
        json!({"day": self.day, "log": self.log, "due": self.due, "total": self.total()})
    }
    pub fn total(&self) -> u32 {
        self.log.iter().sum()
    }
    pub fn add(&mut self, ml: u32, now: i64, interval_min: u32) {
        self.log.push(ml.clamp(1, 20_000));
        if self.log.len() > WATER_MAX_LOG {
            self.log.remove(0);
        }
        self.due = (interval_min > 0).then(|| now + interval_min as i64 * 60_000);
    }
    pub fn undo(&mut self) -> Option<u32> {
        self.log.pop()
    }
    /// When the next reminder comes: reminders are on and the goal is not reached. The first one of
    /// a day comes at nine, or an interval after the first glass.
    pub fn due_at(&self, now: i64, interval_min: u32, goal: u32) -> Option<i64> {
        if interval_min == 0 || self.total() >= goal {
            return None;
        }
        let nine = || super::clockmath::local_civil(now).date().and_hms_opt(9, 0, 0).map(super::clockmath::local_to_ms);
        self.due.or_else(nine)
    }
    /// A reminder is due.
    pub fn reminder_due(&self, now: i64, interval_min: u32, goal: u32) -> bool {
        self.due_at(now, interval_min, goal).is_some_and(|t| now >= t)
    }
}

/// `YYYY-MM-DD` of a civil time.
pub fn day_key(t: NaiveDateTime) -> String {
    format!("{:04}-{:02}-{:02}", t.year(), t.month(), t.day())
}

/// Hour/minute stepper used when adding an alarm.
pub fn step_time(hour: u32, minute: u32, d_minutes: i32) -> (u32, u32) {
    let total = (hour * 60 + minute) as i32 + d_minutes;
    let t = total.rem_euclid(24 * 60) as u32;
    (t / 60, t % 60)
}

#[allow(dead_code)]
fn _keep(t: NaiveDateTime) -> u32 {
    t.hour()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dt(d: u32, h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap().and_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn timer_lifecycle() {
        let mut t = TimerState::start(5 * 60_000, 1000);
        assert_eq!(t.remaining(1000 + 60_000), 4 * 60_000);
        assert!(!t.ringing(2000));
        t.toggle(1000 + 120_000); // pause with 3 min left
        assert_eq!((t.ends_at, t.left), (None, 3 * 60_000));
        assert_eq!(t.remaining(10_000_000), 3 * 60_000);
        t.toggle(500_000);
        assert_eq!(t.ends_at, Some(500_000 + 3 * 60_000));
        assert!(t.ringing(500_000 + 3 * 60_000));
        assert_eq!(t.remaining(900_000_000), 0);
        let before = t;
        t.toggle(900_000_000); // ringing: toggle does nothing
        assert_eq!(t, before);
        assert!((TimerState::start(100, 0).fraction_left(50) - 0.5).abs() < 1e-6);
        assert_eq!(TimerState::default().fraction_left(5), 0.0);
        assert_eq!(TimerState::load(Some(&t.to_json())), t);
        assert!(TimerState::load(None).idle());
    }

    #[test]
    fn stopwatch_laps() {
        let mut s = Stopwatch::default();
        s.toggle(1000);
        assert_eq!(s.elapsed(1500), 500);
        s.lap_or_reset(2000);
        s.lap_or_reset(4500);
        assert_eq!(s.laps, vec![1000, 3500]);
        assert_eq!(s.splits(), vec![1000, 2500]);
        s.toggle(6000);
        assert_eq!(s.acc, 5000);
        assert_eq!(s.elapsed(99_999), 5000);
        s.toggle(10_000);
        assert_eq!(s.elapsed(11_000), 6000);
        s.toggle(11_000);
        s.lap_or_reset(0); // stopped: reset
        assert_eq!(s, Stopwatch::default());
        let mut a = Stopwatch::default();
        a.toggle(5);
        a.lap_or_reset(9);
        assert_eq!(Stopwatch::load(Some(&a.to_json())), a);
    }

    #[test]
    fn alarm_next_and_ring() {
        let mut a = Alarms::default();
        a.add(7, 30);
        a.add(6, 0);
        a.add(6, 0); // duplicate ignored
        assert_eq!(a.list.len(), 2);
        assert_eq!(a.list[0].label(), "06:00");
        assert_eq!(a.next(dt(17, 5, 0)).map(|(_, t)| t), Some(dt(17, 6, 0)));
        assert_eq!(a.next(dt(17, 6, 30)).map(|(_, t)| t), Some(dt(17, 7, 30)));
        assert_eq!(a.next(dt(17, 8, 0)).map(|(_, t)| t), Some(dt(18, 6, 0)));
        a.list[0].on = false;
        assert_eq!(a.next(dt(17, 5, 0)).map(|(_, t)| t), Some(dt(17, 7, 30)));
        // ringing window
        a.list[0].on = true;
        assert!(a.ringing(dt(17, 5, 59)).is_none());
        let (i, key) = a.ringing(dt(17, 6, 3)).unwrap();
        assert_eq!(i, 0);
        assert_eq!(key, "2026-12-17 06:00");
        assert!(a.ringing(dt(17, 6, 10)).is_none(), "ring window is 10 minutes");
        a.dismissed = key;
        assert!(a.ringing(dt(17, 6, 3)).is_none());
        assert!(a.ringing(dt(18, 6, 3)).is_some(), "rings again the next day");
        assert_eq!(Alarms::load(Some(&a.to_json())), a);
        assert!(Alarms::load(Some(&serde_json::json!({"alarms": [{"time": "25:00"}, {"time": "x"}]}))).list.is_empty());
        assert_eq!(alarm_day(dt(18, 1, 1).date(), dt(17, 1, 1).date()), "Tomorrow");
    }

    #[test]
    fn water_day_and_reminders() {
        let mut w = Water::load(None, "2026-12-17");
        w.add(250, 0, 60);
        w.add(500, 1000, 60);
        assert_eq!(w.total(), 750);
        assert_eq!(w.due, Some(1000 + 3_600_000));
        assert!(!w.reminder_due(1000, 60, 2000));
        assert!(w.reminder_due(1000 + 3_600_000, 60, 2000));
        assert!(!w.reminder_due(1000 + 3_600_000, 60, 700), "goal reached: no reminder");
        assert!(!w.reminder_due(1000 + 3_600_000, 0, 2000), "reminders off");
        // before the first glass of a day: from nine in the morning
        use super::super::clockmath::local_to_ms;
        let day = |h| local_to_ms(NaiveDate::from_ymd_opt(2026, 12, 17).unwrap().and_hms_opt(h, 0, 0).unwrap());
        let dry = Water::load(None, "2026-12-17");
        assert!(!dry.reminder_due(day(8), 60, 2000) && dry.reminder_due(day(10), 60, 2000));
        assert!(!dry.reminder_due(day(10), 0, 2000));
        assert_eq!(w.undo(), Some(500));
        assert_eq!(w.total(), 250);
        // same day keeps the log, a new day starts over
        let same = Water::load(Some(&w.to_json()), "2026-12-17");
        assert_eq!(same.total(), 250);
        let next = Water::load(Some(&w.to_json()), "2026-12-18");
        assert_eq!(next.total(), 0);
        assert_eq!(next.due, None);
        let mut big = Water::load(None, "d");
        big.add(1_000_000, 0, 0);
        assert_eq!(big.total(), 20_000);
        assert_eq!(big.due, None);
    }

    #[test]
    fn stepper() {
        assert_eq!(step_time(23, 55, 10), (0, 5));
        assert_eq!(step_time(0, 5, -10), (23, 55));
        assert_eq!(step_time(7, 0, 60), (8, 0));
        assert_eq!(day_key(dt(7, 1, 1)), "2026-12-07");
    }
}
