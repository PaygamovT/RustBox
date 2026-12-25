//! Offline calculation of the five daily prayer times (standard solar-position equations, as used
//! by USNO / PrayTimes). Results are UTC instants in epoch milliseconds.

use chrono::{Datelike, Duration, NaiveDate};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Method {
    pub fajr: f64,
    pub isha: f64,
    /// Fixed minutes after sunset instead of an angle (Umm al-Qura).
    pub isha_min: Option<f64>,
    pub isha_ramadan_min: Option<f64>,
    /// Minute adjustments: sunrise, dhuhr, asr, maghrib.
    pub offsets: [f64; 4],
}

pub fn method(name: &str) -> Method {
    let m = |fajr, isha| Method {
        fajr,
        isha,
        isha_min: None,
        isha_ramadan_min: None,
        offsets: [0.0; 4],
    };
    match name {
        "isna" => m(15.0, 15.0),
        "egypt" => m(19.5, 17.5),
        "makkah" => Method {
            isha_min: Some(90.0),
            isha_ramadan_min: Some(120.0),
            ..m(18.5, 0.0)
        },
        "diyanet" => Method {
            offsets: [-7.0, 5.0, 4.0, 7.0],
            ..m(18.0, 17.0)
        },
        "karachi" => m(18.0, 18.0),
        _ => m(18.0, 17.0),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Options {
    pub method: String,
    pub hanafi: bool,
    pub midnight_rule: bool,
    /// Minutes added to Fajr, Dhuhr, Asr, Maghrib and Isha.
    pub adjust: [i64; 5],
}

impl Default for Options {
    fn default() -> Self {
        Options {
            method: "mwl".into(),
            hanafi: false,
            midnight_rule: false,
            adjust: [0; 5],
        }
    }
}

/// Prayer instants of one calendar date.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DayTimes {
    pub fajr: i64,
    pub sunrise: i64,
    pub dhuhr: i64,
    pub asr: i64,
    pub maghrib: i64,
    pub isha: i64,
    /// Polar day/night: sunrise/sunset were estimated.
    pub estimated: bool,
}

impl DayTimes {
    pub fn get(&self, key: Key) -> i64 {
        match key {
            Key::Fajr => self.fajr,
            Key::Sunrise => self.sunrise,
            Key::Dhuhr => self.dhuhr,
            Key::Asr => self.asr,
            Key::Maghrib => self.maghrib,
            Key::Isha => self.isha,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Key {
    Fajr,
    Sunrise,
    Dhuhr,
    Asr,
    Maghrib,
    Isha,
}

impl Key {
    pub fn name_in(self, ru: bool) -> &'static str {
        if ru {
            return match self {
                Key::Fajr => "Фаджр",
                Key::Sunrise => "Восход",
                Key::Dhuhr => "Зухр",
                Key::Asr => "Аср",
                Key::Maghrib => "Магриб",
                Key::Isha => "Иша",
            };
        }
        match self {
            Key::Fajr => "Fajr",
            Key::Sunrise => "Sunrise",
            Key::Dhuhr => "Dhuhr",
            Key::Asr => "Asr",
            Key::Maghrib => "Maghrib",
            Key::Isha => "Isha",
        }
    }
}

/// The five prayers (sunrise is shown but never "next").
pub const PRAYERS: [Key; 5] = [Key::Fajr, Key::Dhuhr, Key::Asr, Key::Maghrib, Key::Isha];
pub const WITH_SUNRISE: [Key; 6] = [
    Key::Fajr,
    Key::Sunrise,
    Key::Dhuhr,
    Key::Asr,
    Key::Maghrib,
    Key::Isha,
];

const D2R: f64 = std::f64::consts::PI / 180.0;
fn sin_d(d: f64) -> f64 {
    (d * D2R).sin()
}
fn cos_d(d: f64) -> f64 {
    (d * D2R).cos()
}
fn tan_d(d: f64) -> f64 {
    (d * D2R).tan()
}
fn fix_angle(a: f64) -> f64 {
    a - 360.0 * (a / 360.0).floor()
}
fn fix_hour(h: f64) -> f64 {
    h - 24.0 * (h / 24.0).floor()
}

fn julian(year: i32, month: u32, day: u32) -> f64 {
    let (mut y, mut m) = (year as f64, month as f64);
    if m <= 2.0 {
        y -= 1.0;
        m += 12.0;
    }
    let a = (y / 100.0).floor();
    let b = 2.0 - a + (a / 4.0).floor();
    (365.25 * (y + 4716.0)).floor() + (30.6001 * (m + 1.0)).floor() + day as f64 + b - 1524.5
}

fn sun(jd: f64) -> (f64, f64) {
    let d = jd - 2_451_545.0;
    let g = fix_angle(357.529 + 0.98560028 * d);
    let q = fix_angle(280.459 + 0.98564736 * d);
    let l = fix_angle(q + 1.915 * sin_d(g) + 0.020 * sin_d(2.0 * g));
    let e = 23.439 - 0.00000036 * d;
    let ra = (cos_d(e) * sin_d(l)).atan2(cos_d(l)) / D2R / 15.0;
    let decl = (sin_d(e) * sin_d(l)).asin() / D2R;
    (decl, q / 15.0 - fix_hour(ra))
}

/// Is `date` in Ramadan (tabular Islamic calendar, within a day of Umm al-Qura)?
pub fn is_ramadan(date: NaiveDate) -> bool {
    let jd = julian(date.year(), date.month(), date.day()) + 0.5;
    let l = jd.floor() as i64 - 1_948_440 + 10_632;
    let n = (l - 1) / 10_631;
    let l = l - 10_631 * n + 354;
    let j = ((10_985 - l) / 5316) * ((50 * l) / 17_719) + (l / 5670) * ((43 * l) / 15_238);
    let l = l - ((30 - j) / 15) * ((17_719 * j) / 50) - (j / 16) * ((15_238 * j) / 43) + 29;
    (24 * l) / 709 == 9
}

/// Prayer times of `date` at `(lat, lon)`.
pub fn compute(date: NaiveDate, lat: f64, lon: f64, o: &Options) -> DayTimes {
    let m = method(&o.method);
    let asr_factor = if o.hanafi { 2.0 } else { 1.0 };
    let portion = |angle: f64| if o.midnight_rule { 0.5 } else { angle / 60.0 };
    let jd = julian(date.year(), date.month(), date.day()) - lon / 360.0;
    let mid_day = |t: f64| fix_hour(12.0 - sun(jd + t).1);
    let at_angle = |angle: f64, t: f64, ccw: bool| -> f64 {
        let decl = sun(jd + t).0;
        let noon = mid_day(t);
        let cos_h = (-sin_d(angle) - sin_d(decl) * sin_d(lat)) / (cos_d(decl) * cos_d(lat));
        if !(-1.0..=1.0).contains(&cos_h) {
            return f64::NAN;
        }
        let dt = cos_h.acos() / D2R / 15.0;
        noon + if ccw { -dt } else { dt }
    };
    let fixed_isha = m.isha_min.map(|min| {
        if is_ramadan(date) {
            m.isha_ramadan_min.unwrap_or(min)
        } else {
            min
        }
    });
    struct T {
        fajr: f64,
        sunrise: f64,
        dhuhr: f64,
        asr: f64,
        sunset: f64,
        isha: f64,
    }
    let pass = |t: &T| {
        let dhuhr = mid_day(t.dhuhr);
        let sunrise = at_angle(0.833, t.sunrise, true);
        let sunset = at_angle(0.833, t.sunset, false);
        let decl_asr = sun(jd + t.asr).0;
        let acot = |x: f64| (1.0 / x).atan() / D2R;
        let asr_angle = -acot(asr_factor + tan_d((lat - decl_asr).abs()));
        T {
            fajr: at_angle(m.fajr, t.fajr, true),
            sunrise,
            dhuhr,
            asr: at_angle(asr_angle, t.asr, false),
            sunset,
            isha: match fixed_isha {
                Some(min) => sunset + min / 60.0,
                None => at_angle(m.isha, t.isha, false),
            },
        }
    };
    let t0 = T {
        fajr: 5.0 / 24.0,
        sunrise: 6.0 / 24.0,
        dhuhr: 0.5,
        asr: 13.0 / 24.0,
        sunset: 18.0 / 24.0,
        isha: 18.0 / 24.0,
    };
    let first = pass(&t0);
    let or = |x: f64, d: f64| if x.is_finite() { x / 24.0 } else { d };
    let mut t = pass(&T {
        fajr: or(first.fajr, 5.0 / 24.0),
        sunrise: or(first.sunrise, 6.0 / 24.0),
        dhuhr: or(first.dhuhr, 0.5),
        asr: or(first.asr, 13.0 / 24.0),
        sunset: or(first.sunset, 18.0 / 24.0),
        isha: or(first.isha, 18.0 / 24.0),
    });
    let noon = t.dhuhr;
    let estimated = !t.sunrise.is_finite() || !t.sunset.is_finite();
    if !t.sunrise.is_finite() {
        t.sunrise = noon - 6.0;
    }
    if !t.sunset.is_finite() {
        t.sunset = noon + 6.0;
    }
    if !t.asr.is_finite() {
        t.asr = (noon + t.sunset) / 2.0;
    }
    let night = fix_hour(t.sunrise - t.sunset);
    let fajr_limit = portion(m.fajr) * night;
    if !t.fajr.is_finite() || fix_hour(t.sunrise - t.fajr) > fajr_limit {
        t.fajr = t.sunrise - fajr_limit;
    }
    if let Some(min) = fixed_isha {
        t.isha = t.sunset + min / 60.0;
    } else {
        let limit = portion(m.isha) * night;
        if !t.isha.is_finite() || fix_hour(t.isha - t.sunset) > limit {
            t.isha = t.sunset + limit;
        }
    }
    let midnight = date
        .and_hms_opt(0, 0, 0)
        .unwrap_or_default()
        .and_utc()
        .timestamp_millis();
    let to_ms = |hr: f64, adj: f64| {
        midnight + (((hr - lon / 15.0) * 60.0).round() + adj) as i64 * 60_000
    };
    let [fajr, dhuhr, asr, maghrib, isha] = o.adjust.map(|m| m as f64);
    DayTimes {
        fajr: to_ms(t.fajr, fajr),
        sunrise: to_ms(t.sunrise, m.offsets[0]),
        dhuhr: to_ms(t.dhuhr, m.offsets[1] + dhuhr),
        asr: to_ms(t.asr, m.offsets[2] + asr),
        maghrib: to_ms(t.sunset, m.offsets[3] + maghrib),
        isha: to_ms(t.isha, isha),
        estimated,
    }
}

/// The latest prayer that has begun at `now_ms`, and when.
pub fn last_prayer(today: NaiveDate, now_ms: i64, lat: f64, lon: f64, o: &Options) -> (Key, i64) {
    // far from the time zone's own meridian a prayer can belong to the neighbouring date
    (-2..=1i64)
        .flat_map(|d| {
            let times = compute(today + Duration::days(d), lat, lon, o);
            PRAYERS.map(|k| (k, times.get(k)))
        })
        .filter(|(_, at)| *at <= now_ms)
        .max_by_key(|(_, at)| *at)
        .unwrap_or((Key::Isha, now_ms))
}

/// The next prayer after `now_ms`, with its day's times.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Next {
    pub key: Key,
    pub at: i64,
    /// Belongs to a later calendar day than `today`.
    pub tomorrow: bool,
    pub today: DayTimes,
}

pub fn next_prayer(today_date: NaiveDate, now_ms: i64, lat: f64, lon: f64, o: &Options) -> Next {
    let today = compute(today_date, lat, lon, o);
    let mut best: Option<Next> = None;
    for offset in -2..=7i64 {
        let day = today_date + Duration::days(offset);
        let times = if offset == 0 { today } else { compute(day, lat, lon, o) };
        for key in PRAYERS {
            let at = times.get(key);
            if at > now_ms && best.is_none_or(|b| at < b.at) {
                best = Some(Next {
                    key,
                    at,
                    tomorrow: offset > 0,
                    today,
                });
            }
        }
        if offset >= 2 && best.is_some() {
            break;
        }
    }
    best.unwrap_or(Next {
        key: Key::Fajr,
        at: today.fajr + 86_400_000,
        tomorrow: true,
        today,
    })
}

/// Parses a coordinate option (empty -> `None`).
pub fn parse_coord(text: &str, min: f64, max: f64) -> Option<f64> {
    let v: f64 = text.trim().parse().ok()?;
    (v.is_finite() && (min..=max).contains(&v)).then_some(v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn hm(ms: i64, offset_h: f64) -> String {
        let t = Utc.timestamp_millis_opt(ms + (offset_h * 3_600_000.0) as i64).unwrap();
        t.format("%H:%M").to_string()
    }

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn mecca_equinox() {
        // Mecca 21.4225N 39.8262E, UTC+3, 2026-03-20: sunrise ~06:25, noon ~12:30 local
        let t = compute(date(2026, 3, 20), 21.4225, 39.8262, &Options::default());
        let (sr, dh, mg) = (hm(t.sunrise, 3.0), hm(t.dhuhr, 3.0), hm(t.maghrib, 3.0));
        assert!(sr.as_str() >= "06:15" && sr.as_str() <= "06:35", "sunrise {sr}");
        assert!(dh.as_str() >= "12:20" && dh.as_str() <= "12:40", "dhuhr {dh}");
        assert!(mg.as_str() >= "18:25" && mg.as_str() <= "18:50", "maghrib {mg}");
        assert!(t.fajr < t.sunrise && t.sunrise < t.dhuhr && t.dhuhr < t.asr);
        assert!(t.asr < t.maghrib && t.maghrib < t.isha);
        assert!(!t.estimated);
    }

    #[test]
    fn methods_differ() {
        let d = date(2026, 6, 21);
        let mwl = compute(d, 51.5, -0.12, &Options::default());
        let isna = compute(d, 51.5, -0.12, &Options { method: "isna".into(), ..Options::default() });
        assert!(isna.fajr > mwl.fajr, "ISNA's 15 degrees is later than MWL's 18");
        let hanafi = compute(d, 51.5, -0.12, &Options { hanafi: true, ..Options::default() });
        assert!(hanafi.asr > mwl.asr);
        let makkah = compute(date(2026, 3, 20), 21.4, 39.8, &Options { method: "makkah".into(), ..Options::default() });
        let ramadan = compute(date(2026, 3, 1), 21.4, 39.8, &Options { method: "makkah".into(), ..Options::default() });
        assert_eq!((makkah.isha - makkah.maghrib) / 60_000, 90);
        assert_eq!((ramadan.isha - ramadan.maghrib) / 60_000, 120);
    }

    #[test]
    fn ramadan_dates() {
        assert!(is_ramadan(date(2026, 3, 1)));
        assert!(!is_ramadan(date(2026, 5, 1)));
        assert!(is_ramadan(date(2025, 3, 15)));
    }

    #[test]
    fn polar_is_estimated_and_finite() {
        let t = compute(date(2026, 6, 21), 78.2, 15.6, &Options::default()); // Svalbard midnight sun
        assert!(t.estimated);
        for k in WITH_SUNRISE {
            let v = t.get(k);
            assert!(v > 0, "{k:?}");
        }
        // high latitude, not polar: Fajr/Isha fall back to the night portion
        let t = compute(date(2026, 6, 21), 60.0, 10.0, &Options::default());
        assert!(t.fajr < t.sunrise && t.isha > t.maghrib);
    }

    #[test]
    fn next_rolls_over_after_isha() {
        let d = date(2026, 3, 20);
        let o = Options::default();
        let times = compute(d, 21.4225, 39.8262, &o);
        let n = next_prayer(d, times.fajr - 1000, 21.4225, 39.8262, &o);
        assert_eq!((n.key, n.tomorrow), (Key::Fajr, false));
        let n = next_prayer(d, times.sunrise + 1000, 21.4225, 39.8262, &o);
        assert_eq!(n.key, Key::Dhuhr);
        let n = next_prayer(d, times.isha + 1000, 21.4225, 39.8262, &o);
        assert_eq!((n.key, n.tomorrow), (Key::Fajr, true));
        assert!(n.at > times.isha);
        assert!(n.at - times.isha < 20 * 3_600_000);
    }

    #[test]
    fn last_and_next_enclose_now() {
        let (d, o) = (date(2026, 12, 25), Options::default());
        let t = compute(d, 35.1, 129.03, &o);
        assert_eq!(last_prayer(d, t.asr, 35.1, 129.03, &o), (Key::Asr, t.asr));
        assert_eq!(last_prayer(d, t.asr - 1, 35.1, 129.03, &o), (Key::Dhuhr, t.dhuhr));
        assert_eq!(last_prayer(d, t.sunrise + 1, 35.1, 129.03, &o).0, Key::Fajr, "sunrise is not a prayer");
        let night = last_prayer(d, t.fajr - 1, 35.1, 129.03, &o);
        assert_eq!(night.0, Key::Isha);
        assert!(night.1 < t.fajr && t.fajr - night.1 < 14 * 3_600_000, "yesterday's Isha");
    }

    #[test]
    fn times_match_a_published_table() {
        // Seoul, 2026-12-25, Muslim World League, from aladhan.com
        let t = compute(date(2026, 12, 25), 37.5665, 126.978, &Options::default());
        let got = WITH_SUNRISE.map(|k| hm(t.get(k), 9.0));
        assert_eq!(got, ["06:11", "07:45", "12:32", "15:01", "17:19", "18:48"]);
        let later = compute(date(2026, 12, 25), 37.5665, 126.978, &Options { adjust: [1, 0, -2, 0, 5], ..Options::default() });
        assert_eq!([later.fajr - t.fajr, later.dhuhr - t.dhuhr, later.asr - t.asr, later.isha - t.isha], [60_000, 0, -120_000, 300_000]);
    }

    #[test]
    fn formatting_and_coords() {
        assert_eq!(parse_coord(" 51.5 ", -90.0, 90.0), Some(51.5));
        assert_eq!(parse_coord("95", -90.0, 90.0), None);
        assert_eq!(parse_coord("", -90.0, 90.0), None);
        assert_eq!(parse_coord("x", -90.0, 90.0), None);
    }
}
