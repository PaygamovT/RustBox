//! `batteries`, `computer-time` and `chargecare`.

use macroquad::prelude::Vec2;
use serde_json::{json, Value};

use super::util::{series, small, text_mid, ERR, OK, WARN};
use crate::core::layout::Rect;
use crate::ui::shapes::{arc, color, rounded_rect};
use crate::ui::text::Weight;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("batteries", || Box::new(Batteries));
    reg.register("computer-time", || Box::new(ComputerTime::default()));
    reg.register("chargecare", || Box::new(ChargeCare));
}

// ---------------------------------------------------------------------------------------------
// batteries

#[derive(Debug, Clone, PartialEq)]
pub struct Device {
    pub name: String,
    pub kind: String,
    pub level: u8,
    pub charging: bool,
}

pub fn parse_devices(data: &Value) -> Vec<Device> {
    data["devices"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|d| {
                    Some(Device {
                        name: d["name"].as_str()?.to_string(),
                        kind: d["kind"].as_str().unwrap_or("other").to_string(),
                        level: d["level"].as_u64()?.min(100) as u8,
                        charging: d["charging"].as_bool().unwrap_or(false),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Bar colour: red at or below `low`, amber below twice that, green otherwise.
pub fn battery_color(level: u8, low: f64) -> [u8; 3] {
    let l = f64::from(level);
    if l <= low {
        ERR
    } else if l <= low * 2.0 {
        WARN
    } else {
        OK
    }
}

/// Two-letter badge of a device kind (the panel has no colour emoji).
pub fn kind_badge(kind: &str) -> &'static str {
    match kind {
        "laptop" => "PC",
        "mouse" => "M",
        "keyboard" => "KB",
        "headset" => "HS",
        "controller" => "GP",
        "phone" => "PH",
        _ => "BT",
    }
}

struct Batteries;

impl WidgetImpl for Batteries {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        if r.w < 8.0 || r.h < 8.0 {
            return;
        }
        let ts = small(r).max(11.0);
        let title = w.opt_str("title").filter(|t| !t.is_empty()).unwrap_or("Batteries");
        cx.fonts.draw_fit(title, r.x, r.y + ts + 1.0, ts + 1.0, r.w, 0.0, Weight::Bold, cx.fg());
        let data = w.first_feed_data();
        let devices = data.map(parse_devices).unwrap_or_default();
        let top = r.y + ts + 12.0;
        if devices.is_empty() {
            let msg = if data.is_some() { "No wireless devices report a battery level" } else { "Loading…" };
            cx.fonts.draw_fit(msg, r.x + r.w / 2.0, r.y + r.h / 2.0 + 8.0, 13.0, r.w, 0.5, Weight::Regular, cx.muted());
            return;
        }
        let low = w.opt_f64("low", 20.0).clamp(5.0, 50.0);
        let row_h = ((r.bottom() - top) / devices.len() as f32).clamp(24.0, 40.0);
        let fit = (((r.bottom() - top) / row_h).floor() as usize).max(1);
        for (i, d) in devices.iter().take(fit).enumerate() {
            let y = top + i as f32 * row_h;
            let mid = y + row_h / 2.0;
            let size = (row_h * 0.42).clamp(10.0, 15.0);
            let col = color(battery_color(d.level, low));
            let badge = Rect::new(r.x, mid - 10.0, 26.0, 20.0);
            rounded_rect(badge, 5.0, cx.track());
            cx.fonts.draw_fit(kind_badge(&d.kind), badge.x + 13.0, mid + 4.0, 10.0, 24.0, 0.5, Weight::Bold, cx.muted());
            let name_w = r.w * 0.36;
            text_mid(cx, &d.name, r.x + 34.0, mid, size, name_w, 0.0, Weight::Regular, cx.fg());
            let pct_w = 56.0;
            let bar = Rect::new(r.x + 34.0 + name_w + 8.0, mid - 4.0, (r.w - 34.0 - name_w - 8.0 - pct_w - 6.0).max(20.0), 8.0);
            rounded_rect(bar, 4.0, cx.track());
            rounded_rect(Rect::new(bar.x, bar.y, (bar.w * f32::from(d.level) / 100.0).max(8.0), 8.0), 4.0, col);
            let txt = if d.charging { format!("+ {}%", d.level) } else { format!("{}%", d.level) };
            text_mid(cx, &txt, r.right(), mid, size, pct_w, 1.0, Weight::Bold, if d.level as f64 <= low { col } else { cx.fg() });
        }
    }
}

// ---------------------------------------------------------------------------------------------
// computer time

/// `3 h 20 min`, `45 min`, `< 1 min`.
pub fn duration(sec: u64) -> String {
    let m = sec / 60;
    if m == 0 {
        if sec == 0 {
            "0 min".into()
        } else {
            "< 1 min".into()
        }
    } else if m < 60 {
        format!("{m} min")
    } else {
        format!("{} h {} min", m / 60, m % 60)
    }
}

/// `h:mm` for the chart labels.
pub fn clock(sec: u64) -> String {
    let m = sec / 60;
    format!("{}:{:02}", m / 60, m % 60)
}

#[derive(Debug, Clone, PartialEq)]
pub struct Period {
    pub sec: u64,
    pub apps: Vec<(String, u64)>,
}

pub fn parse_period(p: &Value) -> Period {
    Period {
        sec: p["sec"].as_u64().unwrap_or(0),
        apps: p["apps"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| Some((x["name"].as_str()?.to_string(), x["sec"].as_u64()?))).collect())
            .unwrap_or_default(),
    }
}

/// What the widget can show, from the feed.
#[derive(Debug, PartialEq)]
pub enum CtState {
    Loading,
    Unsupported,
    Off,
    Nothing,
    Ready,
}

pub fn ct_state(d: Option<&Value>) -> CtState {
    let Some(d) = d else { return CtState::Loading };
    if !d["supported"].as_bool().unwrap_or(false) {
        CtState::Unsupported
    } else if !d["enabled"].as_bool().unwrap_or(false) {
        CtState::Off
    } else if d["week"]["sec"].as_u64().unwrap_or(0) == 0 {
        CtState::Nothing
    } else {
        CtState::Ready
    }
}

#[derive(Default)]
struct ComputerTime {
    week: Option<bool>,
}

impl ComputerTime {
    fn is_week(&self, w: &WidgetView) -> bool {
        self.week.unwrap_or(w.opt_str("period") == Some("week"))
    }
}

impl WidgetImpl for ComputerTime {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        if r.w < 8.0 || r.h < 8.0 {
            return;
        }
        let ts = small(r).max(11.0);
        let d = w.first_feed_data();
        let st = ct_state(d);
        cx.fonts.draw_fit("Computer time", r.x, r.y + ts + 1.0, ts + 1.0, r.w * 0.6, 0.0, Weight::Bold, cx.fg());
        if st != CtState::Ready {
            let msg = match st {
                CtState::Loading => "Loading…",
                CtState::Unsupported => "Computer time is available on Windows",
                CtState::Off => "Tap to start recording app time",
                CtState::Nothing => "Nothing recorded yet",
                CtState::Ready => "",
            };
            cx.fonts.draw_fit(msg, r.x + r.w / 2.0, r.y + r.h / 2.0 + 6.0, 14.0, r.w, 0.5, Weight::Regular, cx.muted());
            return;
        }
        let d = d.unwrap();
        let week = self.is_week(w);
        let p = parse_period(&d[if week { "week" } else { "today" }]);
        let label = format!("{} ⇄", if week { "Last 7 days" } else { "Today" });
        cx.fonts.draw_fit(&label, r.right(), r.y + ts + 1.0, ts, r.w * 0.4, 1.0, Weight::Regular, cx.muted());
        let show_chart = w.opt_bool("chart", true) && r.h > 150.0;
        let chart_h = if show_chart { (r.h * 0.3).clamp(40.0, 90.0) } else { 0.0 };
        let count = w.opt_f64("count", 5.0).clamp(1.0, 12.0) as usize;
        let mut y = r.y + ts + 14.0;
        let big = (r.h * 0.16).clamp(16.0, 34.0);
        if r.h > 70.0 {
            cx.fonts.draw_fit(&duration(p.sec), r.x, y + big * 0.8, big, r.w, 0.0, Weight::Bold, cx.fg());
            y += big + 6.0;
        }
        let max = p.apps.first().map_or(1, |a| a.1).max(1);
        let row_h = 22.0;
        let room = ((r.bottom() - chart_h - y) / row_h).floor().max(0.0) as usize;
        for (name, sec) in p.apps.iter().take(count.min(room.max(1))) {
            let mid = y + row_h / 2.0;
            text_mid(cx, name, r.x, mid - 2.0, 12.0, r.w * 0.5, 0.0, Weight::Regular, cx.fg());
            text_mid(cx, &duration(*sec), r.right(), mid - 2.0, 12.0, r.w * 0.3, 1.0, Weight::Regular, cx.muted());
            let bar = Rect::new(r.x, mid + 6.0, r.w, 3.0);
            rounded_rect(bar, 1.5, cx.track());
            rounded_rect(Rect::new(bar.x, bar.y, (bar.w * *sec as f32 / max as f32).max(3.0), 3.0), 1.5, series(cx, 0));
            y += row_h + 2.0;
        }
        if show_chart {
            if let Some(days) = d["days"].as_array().filter(|a| !a.is_empty()) {
                let top = r.bottom() - chart_h;
                let peak = days.iter().filter_map(|x| x["sec"].as_u64()).max().unwrap_or(1).max(1);
                let cw = r.w / days.len() as f32;
                for (i, day) in days.iter().enumerate() {
                    let sec = day["sec"].as_u64().unwrap_or(0);
                    let h = (chart_h - 28.0) * sec as f32 / peak as f32;
                    let x = r.x + i as f32 * cw;
                    let col = if i + 1 == days.len() { series(cx, 0) } else { series(cx, 3) };
                    rounded_rect(Rect::new(x + cw * 0.2, r.bottom() - 14.0 - h.max(2.0), cw * 0.6, h.max(2.0)), 3.0, col);
                    if sec >= 60 {
                        cx.fonts.draw_fit(&clock(sec), x + cw / 2.0, r.bottom() - 17.0 - h.max(2.0), 9.0, cw, 0.5, Weight::Regular, cx.muted());
                    }
                    let date = day["date"].as_str().unwrap_or("");
                    cx.fonts.draw_fit(date.get(5..).unwrap_or(date), x + cw / 2.0, r.bottom() - 2.0, 9.0, cw, 0.5, Weight::Regular, cx.muted());
                }
                let _ = top;
            }
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, _pos: Vec2) -> Option<Action> {
        let d = cx.view.first_feed_data();
        match ct_state(d) {
            CtState::Off => Some(Action::with_args("sys.ctime", json!({"enable": true}))),
            CtState::Ready => {
                let now = self.week.unwrap_or(cx.view.opt_str("period") == Some("week"));
                self.week = Some(!now);
                None
            }
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// battery care

/// The phone's own battery is not readable from the Rust panel yet (no Android bridge), so the widget
/// shows an empty ring and says so instead of inventing numbers.
struct ChargeCare;

impl WidgetImpl for ChargeCare {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, _w: &WidgetView) {
        let r = cx.inner(rect);
        if r.w < 8.0 || r.h < 8.0 {
            return;
        }
        let ts = small(r).max(11.0);
        cx.fonts.draw_fit("Battery care", r.x, r.y + ts + 1.0, ts + 1.0, r.w, 0.0, Weight::Bold, cx.fg());
        let side = (r.h - ts - 40.0).min(r.w).max(20.0);
        let (cx0, cy0) = (r.x + r.w / 2.0, r.y + ts + 12.0 + side / 2.0);
        let thick = (side * 0.1).clamp(4.0, 12.0);
        let radius = side / 2.0 - thick / 2.0;
        arc(cx0, cy0, radius, thick, 0.0, std::f32::consts::TAU * 0.999, cx.track());
        cx.fonts.draw_fit("—", cx0, cy0 + side * 0.1, side * 0.3, side * 0.5, 0.5, Weight::Bold, cx.fg());
        cx.fonts.draw_fit("Battery level is not available to this panel", r.x + r.w / 2.0, r.bottom() - 4.0, ts * 0.9, r.w, 0.5, Weight::Regular, cx.muted());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn devices_parse_and_color() {
        let d = parse_devices(&json!({"devices": [
            {"name": "Mouse", "kind": "mouse", "level": 15, "charging": false},
            {"name": "Laptop", "kind": "laptop", "level": 140, "charging": true},
            {"kind": "x", "level": 5}]}));
        assert_eq!(d.len(), 2);
        assert_eq!(d[1].level, 100);
        assert_eq!(battery_color(15, 20.0), ERR);
        assert_eq!(battery_color(35, 20.0), WARN);
        assert_eq!(battery_color(41, 20.0), OK);
        assert_eq!(kind_badge("headset"), "HS");
        assert_eq!(kind_badge("???"), "BT");
        assert!(parse_devices(&json!({})).is_empty());
    }

    #[test]
    fn durations() {
        assert_eq!(duration(0), "0 min");
        assert_eq!(duration(20), "< 1 min");
        assert_eq!(duration(45 * 60), "45 min");
        assert_eq!(duration(3 * 3600 + 20 * 60 + 5), "3 h 20 min");
        assert_eq!(duration(30 * 3600), "30 h 0 min");
        assert_eq!(clock(3600 + 5 * 60), "1:05");
    }

    #[test]
    fn computer_time_states() {
        assert_eq!(ct_state(None), CtState::Loading);
        assert_eq!(ct_state(Some(&json!({"supported": false}))), CtState::Unsupported);
        assert_eq!(ct_state(Some(&json!({"supported": true, "enabled": false}))), CtState::Off);
        assert_eq!(ct_state(Some(&json!({"supported": true, "enabled": true, "week": {"sec": 0}}))), CtState::Nothing);
        assert_eq!(ct_state(Some(&json!({"supported": true, "enabled": true, "week": {"sec": 9}}))), CtState::Ready);
        let p = parse_period(&json!({"sec": 90, "apps": [{"name": "code", "sec": 60}, {"name": "bad"}]}));
        assert_eq!((p.sec, p.apps.len()), (90, 1));
    }
}
