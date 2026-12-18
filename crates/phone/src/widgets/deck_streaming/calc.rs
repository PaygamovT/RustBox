//! Pure helpers of the deck-streaming widgets (no drawing): cell grids, fader maths, timers,
//! option parsing and the tap pad (hit areas, "tap again" confirmation, press flash).

use macroquad::prelude::Vec2;
use serde_json::{json, Value};

use crate::core::layout::Rect;
use crate::widgets::{Action, TapCtx};

/// Buttons laid out in rows: `n` cells at least `min_w` wide, `cell_h` high, never more than
/// `max_cols` per row. Cells that do not fit below `r` are left out (the card cannot scroll).
pub fn grid_cells(r: Rect, n: usize, min_w: f32, cell_h: f32, gap: f32, max_cols: usize) -> Vec<Rect> {
    if n == 0 || r.w <= 0.0 || r.h <= 0.0 {
        return Vec::new();
    }
    let by_width = (((r.w + gap) / (min_w + gap)).floor() as usize).max(1);
    let cols = by_width.min(max_cols.max(1)).min(n);
    let cw = (r.w - gap * (cols as f32 - 1.0)) / cols as f32;
    let rows = n.div_ceil(cols);
    // rows shrink a little (down to 70 %) before cells are dropped
    let natural = rows as f32 * cell_h + (rows as f32 - 1.0) * gap;
    let ch = if natural > r.h { ((r.h - (rows as f32 - 1.0) * gap) / rows as f32).max(cell_h * 0.7) } else { cell_h };
    (0..n)
        .map(|i| Rect::new(r.x + (i % cols) as f32 * (cw + gap), r.y + (i / cols) as f32 * (ch + gap), cw, ch))
        .filter(|c| c.bottom() <= r.bottom() + 0.5)
        .collect()
}

/// Mixer fader position (0..1) of a level in dB; `None` stays `None`.
pub fn db_to_pos(db: Option<f64>) -> Option<f32> {
    db.map(|d| (((d + 60.0) / 60.0).clamp(0.0, 1.0)) as f32)
}

/// Level (0..1) a tap on a fader track means.
pub fn slider_level(track: Rect, pos: Vec2, vertical: bool) -> f32 {
    let f = if vertical { 1.0 - (pos.y - track.y) / track.h.max(1.0) } else { (pos.x - track.x) / track.w.max(1.0) };
    let f = f.clamp(0.0, 1.0);
    // a tap near either end snaps to silence / 0 dB
    if f < 0.04 {
        0.0
    } else if f > 0.96 {
        1.0
    } else {
        f
    }
}

pub fn fmt_db(db: Option<f64>) -> String {
    match db {
        None => "-".into(),
        Some(d) if d <= -99.0 => "-inf".into(),
        Some(d) => format!("{d:.1} dB"),
    }
}

/// Next transition duration for the +/- buttons (50 ms steps below 500 ms, 100 ms above), 50..20000.
pub fn step_duration(ms: u64, up: bool) -> u64 {
    let step = if ms < 500 || (ms == 500 && !up) { 50 } else { 100 };
    if up {
        (ms + step).min(20_000)
    } else {
        ms.saturating_sub(step).max(50)
    }
}

/// `mm:ss` or `h:mm:ss`.
pub fn fmt_clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, (s / 60) % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

/// Overtime past `minutes`, if any.
pub fn overtime(elapsed_ms: u64, minutes: f64) -> Option<u64> {
    let limit = (minutes.max(1.0) * 60_000.0) as u64;
    elapsed_ms.checked_sub(limit).filter(|_| elapsed_ms >= limit)
}

/// Routine names of the `profiles` option text (`Name: step; step` per line; `#` comments).
pub fn profile_names(text: &str) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        if let Some((name, _)) = line.split_once(':') {
            let name = name.trim();
            if !name.is_empty() && !v.iter().any(|n| n == name) {
                v.push(name.to_string());
            }
        }
    }
    v
}

pub const SLOT_LABELS: [(&str, &str); 5] = [("mic", "Mic"), ("camera", "Camera"), ("share", "Share"), ("hand", "Hand"), ("leave", "Leave")];

/// The meeting buttons a widget shows: the preset's slots or the custom shortcuts that are filled in.
pub fn meeting_slots(app: &str, custom: impl Fn(&str) -> bool) -> Vec<(&'static str, &'static str)> {
    SLOT_LABELS
        .iter()
        .copied()
        .filter(|(slot, _)| match app {
            "custom" => custom(slot),
            "meet" => matches!(*slot, "mic" | "camera" | "hand"),
            _ => true,
        })
        .collect()
}

// ------------------------------------------------------------------ the tap pad

/// How long a "tap again" stays armed, and how long a pressed button stays lit.
pub const ARM_SECS: f64 = 3.0;
pub const FLASH_SECS: f64 = 0.7;

struct Hit {
    rect: Rect,
    action: Action,
    confirm: Option<String>,
    track: Option<bool>,
}

/// Hit areas collected while drawing; the next tap is resolved against them.
#[derive(Default)]
pub struct Pad {
    hits: Vec<Hit>,
    armed: Option<(usize, f64)>,
    flash: Option<(usize, f64)>,
}

impl Pad {
    pub fn clear(&mut self) {
        self.hits.clear();
    }

    /// A button; `confirm` is the toast shown by the first tap of a two-tap action.
    pub fn add(&mut self, rect: Rect, action: Action, confirm: Option<&str>) -> usize {
        self.hits.push(Hit { rect, action, confirm: confirm.map(String::from), track: None });
        self.hits.len() - 1
    }

    /// A fader track: the tap position becomes `args.level`.
    pub fn add_track(&mut self, rect: Rect, action: Action, vertical: bool) -> usize {
        self.hits.push(Hit { rect, action, confirm: None, track: Some(vertical) });
        self.hits.len() - 1
    }

    pub fn is_armed(&self, idx: usize, now: f64) -> bool {
        self.armed.is_some_and(|(i, t)| i == idx && now - t < ARM_SECS)
    }

    pub fn is_flashing(&self, idx: usize, now: f64) -> bool {
        self.flash.is_some_and(|(i, t)| i == idx && now - t < FLASH_SECS)
    }

    /// Resolve a tap. Without `control` nothing is sent and the user is told why.
    pub fn tap(&mut self, cx: &mut TapCtx, pos: Vec2, control: bool) -> Option<Action> {
        let now = cx.view.time;
        let idx = self.hits.iter().rposition(|h| h.rect.contains(pos.x, pos.y))?;
        if !control {
            cx.toast("Control is off in the widget settings");
            return None;
        }
        let h = &self.hits[idx];
        let mut action = h.action.clone();
        if let Some(vertical) = h.track {
            action.args["level"] = json!(slider_level(h.rect, pos, vertical));
        }
        if let Some(prompt) = &h.confirm {
            if !self.is_armed(idx, now) {
                cx.toast(prompt.clone());
                self.armed = Some((idx, now));
                return None;
            }
            self.armed = None;
            if let Value::Object(_) = action.args {
                action.args["confirm"] = json!(true);
            }
        }
        self.flash = Some((idx, now));
        Some(action)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn grid_wraps_and_drops_what_does_not_fit() {
        let r = Rect::new(0.0, 0.0, 300.0, 100.0);
        let c = grid_cells(r, 4, 110.0, 40.0, 6.0, 4);
        assert_eq!(c.len(), 4);
        assert!((c[0].w - 147.0).abs() < 0.01, "two columns of 147: {}", c[0].w);
        assert!(c.iter().all(|x| x.bottom() <= 100.5));
        assert!(grid_cells(Rect::new(0.0, 0.0, 300.0, 40.0), 30, 110.0, 40.0, 6.0, 4).len() < 30);
        assert!(grid_cells(r, 0, 110.0, 40.0, 6.0, 4).is_empty());
        let narrow = grid_cells(Rect::new(0.0, 0.0, 90.0, 300.0), 3, 110.0, 40.0, 6.0, 4);
        assert_eq!((narrow.len(), narrow[1].y > narrow[0].y), (3, true), "one column when narrow");
    }

    #[test]
    fn fader_maths() {
        assert_eq!(db_to_pos(Some(-30.0)), Some(0.5));
        assert_eq!(db_to_pos(Some(-100.0)), Some(0.0));
        assert_eq!(db_to_pos(Some(6.0)), Some(1.0));
        assert_eq!(db_to_pos(None), None);
        let t = Rect::new(10.0, 0.0, 100.0, 10.0);
        assert_eq!(slider_level(t, Vec2::new(60.0, 5.0), false), 0.5);
        assert_eq!(slider_level(t, Vec2::new(11.0, 5.0), false), 0.0);
        assert_eq!(slider_level(t, Vec2::new(109.0, 5.0), false), 1.0);
        let v = Rect::new(0.0, 10.0, 10.0, 100.0);
        assert_eq!(slider_level(v, Vec2::new(5.0, 35.0), true), 0.75);
        assert_eq!(fmt_db(Some(-12.34)), "-12.3 dB");
        assert_eq!(fmt_db(Some(-100.0)), "-inf");
    }

    #[test]
    fn durations_step_and_clamp() {
        assert_eq!(step_duration(300, true), 350);
        assert_eq!(step_duration(500, true), 600);
        assert_eq!(step_duration(500, false), 450);
        assert_eq!(step_duration(50, false), 50);
        assert_eq!(step_duration(20_000, true), 20_000);
    }

    #[test]
    fn timer_text_and_overtime() {
        assert_eq!(fmt_clock(61_000), "01:01");
        assert_eq!(fmt_clock(3_725_000), "1:02:05");
        assert_eq!(overtime(29 * 60_000, 30.0), None);
        assert_eq!(overtime(31 * 60_000, 30.0), Some(60_000));
        assert_eq!(overtime(30 * 60_000, 30.0), Some(0));
    }

    #[test]
    fn profile_names_and_meeting_slots() {
        assert_eq!(profile_names("# c\nA: x; y\nB : z\nA: again\nno colon\n: nameless"), ["A", "B"]);
        assert_eq!(meeting_slots("zoom", |_| false).len(), 5);
        let meet: Vec<&str> = meeting_slots("meet", |_| false).iter().map(|s| s.0).collect();
        assert_eq!(meet, ["mic", "camera", "hand"]);
        let custom: Vec<&str> = meeting_slots("custom", |s| s == "share" || s == "mic").iter().map(|s| s.0).collect();
        assert_eq!(custom, ["mic", "share"]);
    }

    fn tap_at(pad: &mut Pad, control: bool, time: f64, pos: Vec2) -> (Option<Action>, Vec<String>) {
        use crate::core::model::{ClockTime, Histories, Palette};
        use crate::widgets::WidgetView;
        use rustbox_protocol::{Theme, Widget};
        let (theme, widget, feeds, hist) = (Theme::default(), Widget::default(), std::collections::HashMap::new(), Histories::default());
        let view = WidgetView {
            page: "p",
            widget: &widget,
            state: None,
            feeds: &feeds,
            data: None,
            theme: &theme,
            pal: Palette::from_theme(&theme),
            history: &hist,
            now: ClockTime::now(),
            time,
        };
        let mut cx = TapCtx::new(&view);
        let a = pad.tap(&mut cx, pos, control);
        (a, cx.toasts.clone())
    }

    #[test]
    fn pad_resolves_taps_confirms_and_gates_control() {
        let mut pad = Pad::default();
        pad.add(Rect::new(0.0, 0.0, 100.0, 40.0), Action::with_args("a.b", json!({ "op": "x" })), None);
        let live = pad.add(Rect::new(0.0, 50.0, 100.0, 40.0), Action::with_args("a.b", json!({ "op": "stream" })), Some("Tap again"));
        pad.add_track(Rect::new(0.0, 100.0, 100.0, 10.0), Action::with_args("a.b", json!({ "op": "volume" })), false);
        let at = |x, y| Vec2::new(x, y);
        // control off: nothing is sent, the user is told
        let (a, t) = tap_at(&mut pad, false, 0.0, at(5.0, 5.0));
        assert!(a.is_none() && t.len() == 1);
        // a miss does nothing and says nothing
        let (a, t) = tap_at(&mut pad, true, 0.0, at(500.0, 5.0));
        assert!(a.is_none() && t.is_empty());
        assert_eq!(tap_at(&mut pad, true, 1.0, at(5.0, 5.0)).0.unwrap().args["op"], "x");
        assert!(pad.is_flashing(0, 1.2) && !pad.is_flashing(0, 2.0));
        // two-tap action: first arms, second (within 3 s) sends with confirm
        let (a, t) = tap_at(&mut pad, true, 10.0, at(5.0, 60.0));
        assert!(a.is_none() && t == ["Tap again"] && pad.is_armed(live, 11.0));
        let a = tap_at(&mut pad, true, 11.0, at(5.0, 60.0)).0.unwrap();
        assert_eq!((a.args["op"].clone(), a.args["confirm"].clone()), (json!("stream"), json!(true)));
        assert!(!pad.is_armed(live, 11.5), "one confirmation, one action");
        // an expired arm needs a new first tap
        tap_at(&mut pad, true, 20.0, at(5.0, 60.0));
        assert!(tap_at(&mut pad, true, 24.0, at(5.0, 60.0)).0.is_none());
        // fader: the tap position is the level
        let a = tap_at(&mut pad, true, 30.0, at(50.0, 105.0)).0.unwrap();
        assert_eq!(a.args["level"], 0.5);
    }
}
