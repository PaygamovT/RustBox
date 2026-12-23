//! Widget view models: pure functions from `State` + `Widget` options to what
//! the drawing code needs (text, fractions, normalised series). No drawing here.

use std::collections::HashMap;

use chrono::{Datelike, NaiveDateTime, Timelike};
use rustbox_protocol::{State, Theme, Widget};
use serde_json::Value;

use crate::core::format::*;
use crate::core::history::History;

/// Metrics a widget can show (PROTOCOL.md "Widget types in the MVP").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Metric {
    Cpu,
    Ram,
    Disk,
    NetDown,
    NetUp,
    Ping,
}

impl Metric {
    pub const ALL: [Metric; 6] = [
        Metric::Cpu,
        Metric::Ram,
        Metric::Disk,
        Metric::NetDown,
        Metric::NetUp,
        Metric::Ping,
    ];

    pub fn parse(s: &str) -> Option<Metric> {
        Some(match s {
            "cpu" => Metric::Cpu,
            "ram" => Metric::Ram,
            "disk" => Metric::Disk,
            "net_down" => Metric::NetDown,
            "net_up" => Metric::NetUp,
            "ping" => Metric::Ping,
            _ => return None,
        })
    }

    pub fn title(self) -> &'static str {
        match self {
            Metric::Cpu => "CPU",
            Metric::Ram => "RAM",
            Metric::Disk => "Disk",
            Metric::NetDown => "Down",
            Metric::NetUp => "Up",
            Metric::Ping => "Ping",
        }
    }

    /// Percent metrics are drawn on a fixed 0..100 scale.
    pub fn is_percent(self) -> bool {
        matches!(self, Metric::Cpu | Metric::Ram | Metric::Disk)
    }

    /// Raw value from the state (`None` = not available, e.g. ping unreachable).
    pub fn value(self, s: &State) -> Option<f64> {
        match self {
            Metric::Cpu => Some(clamp_percent(s.cpu.total)),
            Metric::Ram => Some(clamp_percent(s.ram.percent)),
            Metric::Disk => s.disks.first().map(|d| clamp_percent(d.percent)),
            Metric::NetDown => Some(s.net.down_bps.max(0.0)),
            Metric::NetUp => Some(s.net.up_bps.max(0.0)),
            Metric::Ping => s.ping.ms,
        }
    }

    /// Human text for a raw value.
    pub fn text(self, v: Option<f64>) -> String {
        match (self, v) {
            (_, None) => "--".into(),
            (Metric::NetDown | Metric::NetUp, Some(v)) => format_rate(v),
            (Metric::Ping, v) => format_ms(v),
            (_, Some(v)) => format_percent(v),
        }
    }
}

/// Rolling histories of every metric, fed from `stats` events.
#[derive(Debug, Default)]
pub struct Histories {
    map: HashMap<Metric, History>,
    last_ev: Option<u64>,
}

impl Histories {
    /// Record a state. Ignores repeats of the same `ev` (polling + stream overlap).
    pub fn push_state(&mut self, s: &State) {
        if self.last_ev == Some(s.ev) {
            return;
        }
        self.last_ev = Some(s.ev);
        for m in Metric::ALL {
            // Ping gaps are recorded as 0 so the chart keeps its time axis.
            let v = m.value(s).unwrap_or(0.0);
            self.map.entry(m).or_default().push(v);
        }
    }

    pub fn get(&self, m: Metric) -> Option<&History> {
        self.map.get(&m)
    }
}

/// Wall-clock reading for the clock widget (phone local time).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClockTime {
    pub year: i32,
    pub month: u32,
    pub day: u32,
    /// 0 = Monday.
    pub weekday: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
}

impl ClockTime {
    pub fn from_naive(t: NaiveDateTime) -> Self {
        ClockTime {
            year: t.year(),
            month: t.month(),
            day: t.day(),
            weekday: t.weekday().num_days_from_monday(),
            hour: t.hour(),
            minute: t.minute(),
            second: t.second(),
        }
    }

    pub fn now() -> Self {
        Self::from_naive(chrono::Local::now().naive_local())
    }
}

const WEEKDAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// One line series of a chart, values already scaled to `0.0..=1.0`.
#[derive(Debug, Clone, PartialEq)]
pub struct Series {
    pub label: String,
    /// Index into the series palette.
    pub color: usize,
    pub points: Vec<f32>,
    pub last_text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct MeterRow {
    pub label: String,
    pub fraction: f32,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum WidgetModel {
    Clock {
        time: String,
        seconds: Option<String>,
        date: String,
    },
    Stat {
        title: String,
        value: String,
        sub: String,
        fraction: Option<f32>,
    },
    Gauge {
        title: String,
        value: String,
        sub: String,
        fraction: f32,
    },
    Chart {
        series: Vec<Series>,
        /// Text for the top of the scale (e.g. `100%`, `2.0 MB/s`).
        scale_text: String,
    },
    Meters {
        rows: Vec<MeterRow>,
    },
    Net {
        down: String,
        up: String,
        down_points: Vec<f32>,
        up_points: Vec<f32>,
        scale_text: String,
    },
    Ping {
        host: String,
        value: String,
        reachable: bool,
        points: Vec<f32>,
    },
    Unknown(String),
}

fn opt_str<'a>(w: &'a Widget, key: &str) -> Option<&'a str> {
    w.options.get(key).and_then(Value::as_str)
}

fn opt_bool(w: &Widget, key: &str, default: bool) -> bool {
    w.options
        .get(key)
        .and_then(Value::as_bool)
        .unwrap_or(default)
}

fn opt_metric(w: &Widget) -> Metric {
    opt_str(w, "metric")
        .and_then(Metric::parse)
        .unwrap_or(Metric::Cpu)
}

fn opt_metrics(w: &Widget) -> Vec<Metric> {
    let list: Vec<Metric> = w
        .options
        .get("metrics")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter_map(Metric::parse)
                .collect()
        })
        .unwrap_or_default();
    if list.is_empty() {
        vec![Metric::Cpu]
    } else {
        list
    }
}

/// Secondary line under a stat/gauge value.
fn sub_text(m: Metric, s: &State) -> String {
    match m {
        Metric::Cpu => {
            let mut parts = Vec::new();
            if let Some(f) = s.cpu.freq_mhz {
                parts.push(format!("{:.1} GHz", f as f64 / 1000.0));
            }
            if let Some(t) = s.cpu.temp_c {
                parts.push(format!("{t:.0} C"));
            }
            parts.join("  ")
        }
        Metric::Ram => format!(
            "{} / {}",
            format_bytes(s.ram.used as f64),
            format_bytes(s.ram.total as f64)
        ),
        Metric::Disk => s.disks.first().map_or(String::new(), |d| {
            format!(
                "{} {} / {}",
                d.name,
                format_bytes(d.used),
                format_bytes(d.total)
            )
        }),
        Metric::Ping => s.ping.host.clone(),
        Metric::NetDown | Metric::NetUp => String::new(),
    }
}

fn normalized(h: Option<&History>, scale: f64) -> Vec<f32> {
    h.map(|h| {
        h.iter()
            .map(|v| (v / scale).clamp(0.0, 1.0) as f32)
            .collect()
    })
    .unwrap_or_default()
}

/// Scale (ceiling) for a group of metrics: fixed 100 for percents, nice max otherwise.
fn scale_for(m: Metric, hist: &Histories) -> f64 {
    if m.is_percent() {
        return 100.0;
    }
    let floor = if m == Metric::Ping {
        50.0
    } else {
        100.0 * 1024.0
    };
    if m == Metric::Ping {
        nice_max(hist.get(m).map_or(0.0, History::max), floor)
    } else {
        nice_rate_max(hist.get(m).map_or(0.0, History::max), floor)
    }
}

fn scale_text(m: Metric, scale: f64) -> String {
    if m.is_percent() {
        "100%".into()
    } else if m == Metric::Ping {
        format!("{scale:.0} ms")
    } else {
        format_rate(scale)
    }
}

/// Build the view model of one widget.
pub fn build_model(
    w: &Widget,
    state: Option<&State>,
    hist: &Histories,
    now: ClockTime,
) -> WidgetModel {
    match w.kind.as_str() {
        "clock" => {
            let h24 = opt_str(w, "format") != Some("12h");
            let hour = if h24 {
                now.hour
            } else {
                (now.hour + 11) % 12 + 1
            };
            let time = if h24 {
                format!("{hour:02}:{:02}", now.minute)
            } else {
                format!(
                    "{hour}:{:02} {}",
                    now.minute,
                    if now.hour < 12 { "AM" } else { "PM" }
                )
            };
            WidgetModel::Clock {
                time,
                seconds: opt_bool(w, "seconds", false).then(|| format!("{:02}", now.second)),
                date: format!(
                    "{}, {} {}",
                    WEEKDAYS[(now.weekday % 7) as usize],
                    now.day,
                    MONTHS[((now.month + 11) % 12) as usize]
                ),
            }
        }
        "stat" | "gauge" => {
            let m = opt_metric(w);
            let v = state.and_then(|s| m.value(s));
            let value = m.text(v);
            let sub = state.map_or(String::new(), |s| sub_text(m, s));
            let frac = v.filter(|_| m.is_percent()).map(fraction);
            if w.kind == "stat" {
                WidgetModel::Stat {
                    title: m.title().into(),
                    value,
                    sub,
                    fraction: frac,
                }
            } else {
                let fraction = match (m, v) {
                    (_, None) => 0.0,
                    (m, Some(v)) if m.is_percent() => crate::core::format::fraction(v),
                    (m, Some(v)) => (v / scale_for(m, hist)).clamp(0.0, 1.0) as f32,
                };
                WidgetModel::Gauge {
                    title: m.title().into(),
                    value,
                    sub,
                    fraction,
                }
            }
        }
        "chart" => {
            let metrics = opt_metrics(w);
            let series = metrics
                .iter()
                .enumerate()
                .map(|(i, m)| {
                    let h = hist.get(*m);
                    Series {
                        label: m.title().into(),
                        color: i,
                        points: normalized(h, scale_for(*m, hist)),
                        last_text: m.text(h.and_then(History::last)),
                    }
                })
                .collect();
            let first = metrics[0];
            WidgetModel::Chart {
                series,
                scale_text: scale_text(first, scale_for(first, hist)),
            }
        }
        "meters" => {
            let mut rows = Vec::new();
            if let Some(s) = state {
                rows.push(MeterRow {
                    label: "CPU".into(),
                    fraction: fraction(s.cpu.total),
                    text: format_percent(s.cpu.total),
                });
                rows.push(MeterRow {
                    label: "RAM".into(),
                    fraction: fraction(s.ram.percent),
                    text: format_percent(s.ram.percent),
                });
                for d in s.disks.iter().take(6) {
                    rows.push(MeterRow {
                        label: d.name.clone(),
                        fraction: fraction(d.percent),
                        text: format_percent(d.percent),
                    });
                }
            }
            WidgetModel::Meters { rows }
        }
        "net" => {
            // Down and up share one scale so the lines are comparable.
            let peak = hist
                .get(Metric::NetDown)
                .map_or(0.0, History::max)
                .max(hist.get(Metric::NetUp).map_or(0.0, History::max));
            let scale = nice_rate_max(peak, 100.0 * 1024.0);
            WidgetModel::Net {
                down: Metric::NetDown.text(state.and_then(|s| Metric::NetDown.value(s))),
                up: Metric::NetUp.text(state.and_then(|s| Metric::NetUp.value(s))),
                down_points: normalized(hist.get(Metric::NetDown), scale),
                up_points: normalized(hist.get(Metric::NetUp), scale),
                scale_text: format_rate(scale),
            }
        }
        "ping" => {
            let ms = state.and_then(|s| s.ping.ms);
            WidgetModel::Ping {
                host: state.map_or(String::new(), |s| s.ping.host.clone()),
                value: format_ms(ms),
                reachable: ms.is_some(),
                points: normalized(hist.get(Metric::Ping), scale_for(Metric::Ping, hist)),
            }
        }
        other => WidgetModel::Unknown(other.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Theme colours

/// 8-bit RGB.
pub type Rgb = [u8; 3];

/// Parse `#rgb` / `#rrggbb`.
pub fn parse_hex_color(s: &str) -> Option<Rgb> {
    let h = s.trim().strip_prefix('#')?;
    let p = |i: usize, n: usize| u8::from_str_radix(h.get(i..i + n)?, 16).ok();
    match h.len() {
        6 => Some([p(0, 2)?, p(2, 2)?, p(4, 2)?]),
        3 => Some([p(0, 1)? * 17, p(1, 1)? * 17, p(2, 1)? * 17]),
        _ => None,
    }
}

/// Theme colours resolved to RGB (bad values fall back to the default theme).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub bg: Rgb,
    pub fg: Rgb,
    pub accent: Rgb,
    /// Ambient tint of glass cards / background.
    pub tint: Rgb,
    pub glass: bool,
    pub card_style: CardStyle,
    /// A wallpaper is drawn behind the cards (they get a little transparent).
    pub wallpaper: bool,
}

/// Look of the cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardStyle {
    Glass,
    Flat,
    Outline,
    Classic,
}

impl Palette {
    pub fn from_theme(t: &Theme) -> Self {
        let d = Theme::default();
        let pick = |s: &str, fallback: &str| {
            parse_hex_color(s)
                .or_else(|| parse_hex_color(fallback))
                .unwrap_or([0, 0, 0])
        };
        Palette {
            bg: pick(&t.bg, &d.bg),
            fg: pick(&t.fg, &d.fg),
            accent: pick(&t.accent, &d.accent),
            tint: pick(&t.tint, &d.tint),
            glass: matches!(t.card_style(), "glass" | "classic"),
            card_style: match t.card_style() {
                "glass" => CardStyle::Glass,
                "outline" => CardStyle::Outline,
                "classic" => CardStyle::Classic,
                _ => CardStyle::Flat,
            },
            wallpaper: false,
        }
    }

    /// Palette of one page: its own accent / tint replace the theme's when they are valid colours.
    pub fn for_page(t: &Theme, page: &rustbox_protocol::Page) -> Self {
        let mut p = Self::from_theme(t);
        if let Some(c) = parse_hex_color(&page.accent) {
            p.accent = c;
        }
        if let Some(c) = parse_hex_color(&page.tint) {
            p.tint = c;
        }
        p
    }

    /// Card background: the page background lifted slightly toward the foreground.
    pub fn card(&self) -> Rgb {
        let amount = if self.card_style == CardStyle::Classic {
            0.045
        } else {
            0.08
        };
        mix(self.bg, self.fg, amount)
    }

    /// Muted text / track colour.
    pub fn muted(&self) -> Rgb {
        mix(self.bg, self.fg, 0.69)
    }

    /// Chart series colour: the accent first, then fixed companions.
    pub fn series(&self, i: usize) -> Rgb {
        const COMPANIONS: [Rgb; 3] = [[0xff, 0x9f, 0x43], [0x4c, 0xd9, 0x7a], [0xc0, 0x7b, 0xff]];
        if i == 0 {
            self.accent
        } else {
            COMPANIONS[(i - 1) % COMPANIONS.len()]
        }
    }
}

/// Linear blend `a -> b` by `t` in `0..=1`.
pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let f = |x: u8, y: u8| {
        (x as f32 + (y as f32 - x as f32) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    [f(a[0], b[0]), f(a[1], b[1]), f(a[2], b[2])]
}

/// Colour for a percentage: accent, then amber and red when it gets high.
pub fn load_color(p: &Palette, percent: f64) -> Rgb {
    if percent >= 90.0 {
        [0xff, 0x5c, 0x5c]
    } else if percent >= 75.0 {
        [0xff, 0xb0, 0x3b]
    } else {
        p.accent
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustbox_protocol::{Cpu, Disk, Net, Ping, Ram};
    use serde_json::json;

    fn widget(kind: &str, options: Value) -> Widget {
        Widget {
            id: "w".into(),
            kind: kind.into(),
            options: options.as_object().cloned().unwrap_or_default(),
            ..Widget::default()
        }
    }

    fn state() -> State {
        State {
            ev: 1,
            cpu: Cpu {
                total: 23.5,
                cores: vec![],
                freq_mhz: Some(3600),
                temp_c: None,
            },
            ram: Ram {
                used: 8 * 1024 * 1024 * 1024,
                total: 16 * 1024 * 1024 * 1024,
                percent: 50.0,
            },
            disks: vec![Disk {
                name: "C:".into(),
                used: 1.0e11,
                total: 5.0e11,
                percent: 20.0,
                ..Disk::default()
            }],
            net: Net {
                down_bps: 2.0 * 1024.0 * 1024.0,
                up_bps: 8_000.0,
                ifaces: vec![],
            },
            ping: Ping {
                host: "1.1.1.1".into(),
                ms: Some(14.2),
            },
            ..State::default()
        }
    }

    fn clock() -> ClockTime {
        ClockTime::from_naive(
            chrono::NaiveDate::from_ymd_opt(2026, 12, 17)
                .unwrap()
                .and_hms_opt(14, 5, 9)
                .unwrap(),
        )
    }

    #[test]
    fn stat_models() {
        let h = Histories::default();
        let s = state();
        let m = build_model(
            &widget("stat", json!({"metric": "cpu"})),
            Some(&s),
            &h,
            clock(),
        );
        assert_eq!(
            m,
            WidgetModel::Stat {
                title: "CPU".into(),
                value: "24%".into(),
                sub: "3.6 GHz".into(),
                fraction: Some(0.235),
            }
        );
        let m = build_model(
            &widget("stat", json!({"metric": "ram"})),
            Some(&s),
            &h,
            clock(),
        );
        let WidgetModel::Stat { value, sub, .. } = m else {
            panic!()
        };
        assert_eq!((value.as_str(), sub.as_str()), ("50%", "8.0 GB / 16 GB"));
        let m = build_model(
            &widget("stat", json!({"metric": "net_down"})),
            Some(&s),
            &h,
            clock(),
        );
        let WidgetModel::Stat {
            value, fraction, ..
        } = m
        else {
            panic!()
        };
        assert_eq!(value, "2.0 MB/s");
        assert_eq!(fraction, None);
        let m = build_model(
            &widget("stat", json!({"metric": "disk"})),
            Some(&s),
            &h,
            clock(),
        );
        let WidgetModel::Stat { value, sub, .. } = m else {
            panic!()
        };
        assert_eq!(value, "20%");
        assert!(sub.starts_with("C: 93 GB / 466 GB"), "{sub}");
    }

    #[test]
    fn no_state_shows_dashes() {
        let h = Histories::default();
        let m = build_model(
            &widget("stat", json!({"metric": "ping"})),
            None,
            &h,
            clock(),
        );
        let WidgetModel::Stat { value, sub, .. } = m else {
            panic!()
        };
        assert_eq!((value.as_str(), sub.as_str()), ("--", ""));
        let m = build_model(&widget("meters", json!({})), None, &h, clock());
        assert_eq!(m, WidgetModel::Meters { rows: vec![] });
    }

    #[test]
    fn unreachable_ping() {
        let mut s = state();
        s.ping.ms = None;
        let m = build_model(
            &widget("ping", json!({})),
            Some(&s),
            &Histories::default(),
            clock(),
        );
        let WidgetModel::Ping {
            value, reachable, ..
        } = m
        else {
            panic!()
        };
        assert_eq!(value, "--");
        assert!(!reachable);
    }

    #[test]
    fn gauge_fraction_clamped() {
        let mut s = state();
        s.cpu.total = 180.0;
        let m = build_model(
            &widget("gauge", json!({"metric": "cpu"})),
            Some(&s),
            &Histories::default(),
            clock(),
        );
        let WidgetModel::Gauge {
            fraction, value, ..
        } = m
        else {
            panic!()
        };
        assert_eq!(fraction, 1.0);
        assert_eq!(value, "100%");
    }

    #[test]
    fn unknown_option_values_fall_back() {
        let m = build_model(
            &widget("stat", json!({"metric": "bogus"})),
            Some(&state()),
            &Histories::default(),
            clock(),
        );
        let WidgetModel::Stat { title, .. } = m else {
            panic!()
        };
        assert_eq!(title, "CPU");
        let m = build_model(
            &widget("wat", json!({})),
            None,
            &Histories::default(),
            clock(),
        );
        assert_eq!(m, WidgetModel::Unknown("wat".into()));
    }

    #[test]
    fn histories_ignore_repeated_ev() {
        let mut hs = Histories::default();
        let mut s = state();
        hs.push_state(&s);
        hs.push_state(&s);
        assert_eq!(hs.get(Metric::Cpu).unwrap().len(), 1);
        for ev in 2..100 {
            s.ev = ev;
            hs.push_state(&s);
        }
        assert_eq!(hs.get(Metric::Cpu).unwrap().len(), 60);
    }

    #[test]
    fn chart_series_scaling() {
        let mut hs = Histories::default();
        let mut s = state();
        for ev in 1..=3 {
            s.ev = ev;
            s.cpu.total = 25.0 * ev as f64;
            s.net.down_bps = 1000.0 * 1024.0 * ev as f64;
            hs.push_state(&s);
        }
        let m = build_model(
            &widget("chart", json!({"metrics": ["cpu", "ram"]})),
            Some(&s),
            &hs,
            clock(),
        );
        let WidgetModel::Chart { series, scale_text } = m else {
            panic!()
        };
        assert_eq!(scale_text, "100%");
        assert_eq!(series.len(), 2);
        assert_eq!(series[0].points, [0.25, 0.5, 0.75]);
        assert_eq!(series[0].last_text, "75%");
        assert_eq!(series[1].points, [0.5, 0.5, 0.5]);
        assert_eq!(series[1].color, 1);
        // rate charts scale to a nice ceiling above the observed peak
        let m = build_model(
            &widget("chart", json!({"metrics": ["net_down"]})),
            Some(&s),
            &hs,
            clock(),
        );
        let WidgetModel::Chart { series, scale_text } = m else {
            panic!()
        };
        assert_eq!(scale_text, "5.0 MB/s");
        assert!(series[0].points.iter().all(|p| (0.0..=1.0).contains(p)));
    }

    #[test]
    fn meters_include_disks() {
        let m = build_model(
            &widget("meters", json!({})),
            Some(&state()),
            &Histories::default(),
            clock(),
        );
        let WidgetModel::Meters { rows } = m else {
            panic!()
        };
        let labels: Vec<_> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["CPU", "RAM", "C:"]);
        assert_eq!(rows[2].fraction, 0.2);
    }

    #[test]
    fn net_shares_scale() {
        let mut hs = Histories::default();
        hs.push_state(&state());
        let m = build_model(&widget("net", json!({})), Some(&state()), &hs, clock());
        let WidgetModel::Net {
            down,
            up,
            down_points,
            up_points,
            ..
        } = m
        else {
            panic!()
        };
        assert_eq!(down, "2.0 MB/s");
        assert_eq!(up, "7.8 KB/s");
        assert_eq!(down_points, [1.0]);
        assert!(up_points[0] < 0.01);
    }

    #[test]
    fn clock_24h_and_12h() {
        let h = Histories::default();
        let m = build_model(
            &widget("clock", json!({"seconds": true})),
            None,
            &h,
            clock(),
        );
        assert_eq!(
            m,
            WidgetModel::Clock {
                time: "14:05".into(),
                seconds: Some("09".into()),
                date: "Thursday, 17 Dec".into()
            }
        );
        let m = build_model(
            &widget("clock", json!({"format": "12h"})),
            None,
            &h,
            clock(),
        );
        let WidgetModel::Clock { time, seconds, .. } = m else {
            panic!()
        };
        assert_eq!(time, "2:05 PM");
        assert_eq!(seconds, None);
        let midnight = ClockTime { hour: 0, ..clock() };
        let m = build_model(
            &widget("clock", json!({"format": "12h"})),
            None,
            &h,
            midnight,
        );
        let WidgetModel::Clock { time, .. } = m else {
            panic!()
        };
        assert_eq!(time, "12:05 AM");
    }

    #[test]
    fn colours() {
        assert_eq!(parse_hex_color("#0b0d12"), Some([0x0b, 0x0d, 0x12]));
        assert_eq!(parse_hex_color("#fff"), Some([255, 255, 255]));
        assert_eq!(parse_hex_color("fff"), None);
        assert_eq!(parse_hex_color("#12345"), None);
        assert_eq!(parse_hex_color("#gggggg"), None);
        let bad = Theme {
            bg: "nope".into(),
            ..Theme::default()
        };
        assert_eq!(Palette::from_theme(&bad).bg, [0x0b, 0x0d, 0x12]);
        let p = Palette::from_theme(&Theme::default());
        assert_eq!(p.series(0), p.accent);
        assert_ne!(p.series(1), p.series(2));
        assert_eq!(mix([0, 0, 0], [200, 100, 50], 0.5), [100, 50, 25]);
        assert_eq!(load_color(&p, 10.0), p.accent);
        assert_eq!(load_color(&p, 80.0), [0xff, 0xb0, 0x3b]);
        assert_eq!(load_color(&p, 95.0), [0xff, 0x5c, 0x5c]);
    }
}
