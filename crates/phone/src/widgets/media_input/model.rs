//! Pure models of the media-input widgets (no drawing, unit tested).

use std::collections::VecDeque;

/// Standard base64 decoder (ignores padding and whitespace).
pub fn b64_decode(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => continue,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    out
}

/// Position of the playing track, extrapolated between feed samples.
#[derive(Default)]
pub struct PosTracker {
    rev: u64,
    pos0: i64,
    t0: f64,
    playing: bool,
}

impl PosTracker {
    /// `pos_ms` of feed revision `rev`; returns the position now (`time` = app seconds).
    pub fn at(&mut self, rev: u64, pos_ms: Option<i64>, playing: bool, time: f64) -> Option<i64> {
        if rev != self.rev {
            self.rev = rev;
            self.pos0 = pos_ms.unwrap_or(0);
            self.t0 = time;
            self.playing = playing;
        }
        pos_ms?;
        let extra = if self.playing { ((time - self.t0) * 1000.0) as i64 } else { 0 };
        Some(self.pos0 + extra.clamp(0, 3000))
    }
}

/// `m:ss` of a millisecond count.
pub fn mmss(ms: i64) -> String {
    let s = (ms / 1000).max(0);
    format!("{}:{:02}", s / 60, s % 60)
}

/// Fraction of a slider track (`0..=1`) at pointer coordinate `p`; vertical sliders grow upwards.
pub fn slider_value(p: f32, start: f32, len: f32, vertical: bool) -> f32 {
    if len <= 0.0 {
        return 0.0;
    }
    let f = ((p - start) / len).clamp(0.0, 1.0);
    if vertical {
        1.0 - f
    } else {
        f
    }
}

/// Index of the line being sung at `pos_ms` (timing `offset_ms` > 0 shows lines earlier).
pub fn current_line(lines: &[(i64, String)], pos_ms: i64, offset_ms: i64) -> Option<usize> {
    let t = pos_ms + offset_ms;
    lines.iter().rposition(|(at, _)| *at <= t)
}

/// `Name=ms` lines: the offset for the player called `app` (case-insensitive).
pub fn player_offset(lines: &[String], app: &str) -> Option<i64> {
    lines.iter().find_map(|l| {
        let (n, v) = l.split_once('=')?;
        n.trim().eq_ignore_ascii_case(app).then(|| v.trim().parse().ok())?
    })
}

/// `label | action | icon` entries as `(label, icon, action)`.
pub fn parse_items(lines: &[String]) -> Vec<(String, String, String)> {
    lines
        .iter()
        .filter_map(|l| {
            let mut it = l.splitn(3, '|').map(str::trim);
            let label = it.next()?;
            let spec = it.next()?;
            if spec.is_empty() {
                return None;
            }
            let icon = it.next().unwrap_or("");
            Some((label.to_string(), icon.to_string(), spec.to_string()))
        })
        .collect()
}

/// Keys of the app-console profile for `exe`: `(labels, has_dial)`.
pub fn console_profile(lines: &[String], exe: &str) -> Option<(Vec<String>, bool)> {
    let parse = |l: &String| {
        let (app, rest) = l.split_once(':')?;
        let mut labels = Vec::new();
        let mut dial = false;
        for part in rest.split(';') {
            let Some((k, v)) = part.split_once('=') else { continue };
            if k.trim().eq_ignore_ascii_case("dial") {
                dial = v.contains(',');
            } else if !k.trim().is_empty() && !v.trim().is_empty() {
                labels.push(k.trim().to_string());
            }
        }
        Some((app.trim().to_ascii_lowercase(), labels, dial))
    };
    let all: Vec<_> = lines.iter().filter_map(parse).collect();
    let exe = exe.to_ascii_lowercase();
    all.iter()
        .find(|p| p.0 == exe)
        .or_else(|| all.iter().find(|p| p.0 == "*"))
        .map(|p| (p.1.clone(), p.2))
}

/// Plays the spectrum frames the agent sends in batches at their own frame rate.
#[derive(Default)]
pub struct SpectrumPlayer {
    rev: u64,
    queue: VecDeque<Vec<u8>>,
    acc: f64,
    last_time: f64,
    /// Displayed value per bar, `0..=1`.
    pub level: Vec<f32>,
    /// Peak cap per bar, `0..=1`.
    pub peak: Vec<f32>,
}

impl SpectrumPlayer {
    pub fn feed(&mut self, rev: u64, frames: &[Vec<u8>]) {
        if rev != self.rev {
            self.rev = rev;
            self.queue.extend(frames.iter().cloned());
            while self.queue.len() > 60 {
                self.queue.pop_front();
            }
        }
    }

    /// Is there anything to see: bars that stand or fall, or sound still to come?
    pub fn moving(&self) -> bool {
        self.level.iter().chain(&self.peak).any(|v| *v > 0.004)
            || self.queue.iter().any(|f| f.iter().any(|v| *v > 1))
    }

    /// Advance to `time` (seconds) at `fps`; `fall` = how much a bar may drop per second.
    pub fn step(&mut self, time: f64, fps: f64, fall: f32) {
        let dt = (time - self.last_time).clamp(0.0, 0.2);
        self.last_time = time;
        self.acc += dt * fps;
        // catch up gently when the queue is long
        let speed = if self.queue.len() > 30 { 2 } else { 1 };
        while self.acc >= 1.0 {
            self.acc -= 1.0;
            for _ in 0..speed {
                if let Some(f) = self.queue.pop_front() {
                    self.level.resize(f.len(), 0.0);
                    self.peak.resize(f.len(), 0.0);
                    for (i, v) in f.iter().enumerate() {
                        let t = f32::from(*v) / 255.0;
                        self.level[i] = if t > self.level[i] { t } else { (self.level[i] - fall / fps as f32).max(t) };
                        self.peak[i] = self.peak[i].max(self.level[i]);
                    }
                } else {
                    for (l, p) in self.level.iter_mut().zip(self.peak.iter_mut()) {
                        *l = (*l - fall / fps as f32).max(0.0);
                        let _ = p;
                    }
                }
            }
        }
        for (l, p) in self.level.iter().zip(self.peak.iter_mut()) {
            if *p > *l {
                *p = (*p - dt as f32 * 0.5).max(*l);
            }
        }
    }
}

/// Pointer acceleration: faster motion moves further.
pub fn accelerate(dx: f32, dy: f32, dt: f32, sens: f32, accel: bool) -> (f32, f32) {
    let mut k = sens;
    if accel && dt > 0.0 {
        let speed = dx.hypot(dy) / dt; // px per second
        k *= (0.6 + speed / 900.0).clamp(0.6, 3.0);
    }
    (dx * k, dy * k)
}

/// What the trackpad asks the shell to send.
#[derive(Debug, Clone, PartialEq)]
pub enum PadEvent {
    Move(i32, i32),
    Scroll(i32),
    Click(&'static str),
    Down,
    Up,
}

/// Trackpad gesture state machine (one pointer + a finger count), see the widget for the inputs.
#[derive(Default)]
pub struct Pad {
    down_at: f64,
    start: (f32, f32),
    last: (f32, f32),
    last_t: f64,
    moved: bool,
    fingers: u32,
    max_fingers: u32,
    dragging: bool,
    pend: (f32, f32),
    pend_scroll: f32,
    flush_t: f64,
    in_bar: bool,
    last_tap: f64,
    pub touching: bool,
}

pub struct PadCfg {
    pub sens: f32,
    pub accel: bool,
    pub hold_s: f64,
    pub scroll: f32,
    pub natural: bool,
    pub double_tap_drag: bool,
}

impl Pad {
    pub fn down(&mut self, pos: (f32, f32), t: f64, in_bar: bool) {
        *self = Pad {
            down_at: t,
            start: pos,
            last: pos,
            last_t: t,
            flush_t: t,
            fingers: 1,
            max_fingers: 1,
            in_bar,
            touching: true,
            last_tap: self.last_tap,
            ..Pad::default()
        };
    }

    /// Pointer at `pos` with `fingers` touching; returns events due now (moves are batched ~10/s).
    pub fn update(&mut self, pos: (f32, f32), fingers: u32, t: f64, cfg: &PadCfg) -> Vec<PadEvent> {
        let mut ev = Vec::new();
        if !self.touching {
            return ev;
        }
        self.fingers = fingers.max(1);
        self.max_fingers = self.max_fingers.max(self.fingers);
        let (dx, dy) = (pos.0 - self.last.0, pos.1 - self.last.1);
        let dt = (t - self.last_t).max(0.001) as f32;
        self.last = pos;
        self.last_t = t;
        let was_moved = self.moved;
        if (pos.0 - self.start.0).hypot(pos.1 - self.start.1) > 9.0 {
            self.moved = true;
        }
        if !self.moved && !self.dragging && self.max_fingers == 1 && t - self.down_at >= cfg.hold_s && !cfg.double_tap_drag {
            self.dragging = true;
            ev.push(PadEvent::Down);
        }
        if self.in_bar || self.fingers >= 2 {
            let sign = if cfg.natural { 1.0 } else { -1.0 };
            self.pend_scroll += dy * sign * cfg.scroll * 4.0;
        } else if self.moved || self.dragging {
            // the first move after the tap slop carries everything since the touch
            let (dx, dy) = if was_moved || self.dragging { (dx, dy) } else { (pos.0 - self.start.0, pos.1 - self.start.1) };
            let (mx, my) = accelerate(dx, dy, dt, cfg.sens, cfg.accel);
            self.pend.0 += mx;
            self.pend.1 += my;
        }
        if t - self.flush_t >= 0.1 {
            self.flush(t, &mut ev);
        }
        ev
    }

    fn flush(&mut self, t: f64, ev: &mut Vec<PadEvent>) {
        self.flush_t = t;
        let (mx, my) = (self.pend.0.round(), self.pend.1.round());
        if mx != 0.0 || my != 0.0 {
            self.pend.0 -= mx;
            self.pend.1 -= my;
            ev.push(PadEvent::Move(mx as i32, my as i32));
        }
        let s = self.pend_scroll.round();
        if s != 0.0 {
            self.pend_scroll -= s;
            ev.push(PadEvent::Scroll((s * 30.0) as i32));
        }
    }

    pub fn up(&mut self, t: f64, cfg: &PadCfg) -> Vec<PadEvent> {
        let mut ev = Vec::new();
        if !self.touching {
            return ev;
        }
        self.flush(t, &mut ev);
        if self.dragging {
            ev.push(PadEvent::Up);
        } else if !self.moved && !self.in_bar && t - self.down_at < 0.3 {
            if self.max_fingers >= 2 {
                ev.push(PadEvent::Click("right"));
            } else if cfg.double_tap_drag && t - self.last_tap < cfg.hold_s {
                // second tap of a double tap: press and hold until the next touch ends
                ev.push(PadEvent::Click("left"));
            } else {
                ev.push(PadEvent::Click("left"));
            }
            self.last_tap = t;
        }
        self.touching = false;
        ev
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_roundtrip_vectors() {
        assert_eq!(b64_decode("Zm9vYmFy"), b"foobar");
        assert_eq!(b64_decode("Zm8="), b"fo");
        assert!(b64_decode("").is_empty());
    }

    #[test]
    fn position_extrapolates_only_while_playing() {
        let mut p = PosTracker::default();
        assert_eq!(p.at(1, Some(10_000), true, 5.0), Some(10_000));
        assert_eq!(p.at(1, Some(10_000), true, 5.5), Some(10_500));
        assert_eq!(p.at(2, Some(20_000), false, 6.0), Some(20_000));
        assert_eq!(p.at(2, Some(20_000), false, 7.0), Some(20_000));
        assert_eq!(p.at(3, None, true, 8.0), None);
    }

    #[test]
    fn slider_and_text_helpers() {
        assert_eq!(slider_value(50.0, 0.0, 100.0, false), 0.5);
        assert_eq!(slider_value(0.0, 0.0, 100.0, true), 1.0);
        assert_eq!(slider_value(500.0, 0.0, 100.0, false), 1.0);
        assert_eq!(mmss(125_000), "2:05");
    }

    #[test]
    fn lyric_line_selection() {
        let l = vec![(1000, "a".to_string()), (5000, "b".to_string())];
        assert_eq!(current_line(&l, 500, 0), None);
        assert_eq!(current_line(&l, 1500, 0), Some(0));
        assert_eq!(current_line(&l, 4500, 600), Some(1));
        assert_eq!(player_offset(&["Spotify=-200".into()], "spotify"), Some(-200));
    }

    #[test]
    fn items_and_profiles() {
        assert_eq!(parse_items(&["A | keys:a | x".into(), "bad".into()]), vec![("A".to_string(), "x".to_string(), "keys:a".to_string())]);
        let p = console_profile(&["ps.exe: B=b; Undo=ctrl+z; dial=[,]".into(), "*: M=mute".into()], "PS.exe").unwrap();
        assert_eq!(p.0, ["B", "Undo"]);
        assert!(p.1);
        assert_eq!(console_profile(&["*: M=mute".into()], "x.exe").unwrap().0, ["M"]);
    }

    #[test]
    fn spectrum_player_plays_and_falls() {
        let mut s = SpectrumPlayer::default();
        s.feed(1, &[vec![255, 0], vec![0, 0]]);
        s.step(0.05, 20.0, 1.0);
        s.step(0.10, 20.0, 1.0);
        assert!(s.level[0] > 0.9);
        s.step(0.15, 20.0, 1.0);
        assert!(s.level[0] < 0.96);
        assert!(s.peak[0] >= s.level[0]);
    }

    fn cfg() -> PadCfg {
        PadCfg { sens: 1.0, accel: false, hold_s: 0.35, scroll: 1.0, natural: false, double_tap_drag: false }
    }

    #[test]
    fn tap_clicks_and_drag_moves() {
        let mut p = Pad::default();
        p.down((0.0, 0.0), 0.0, false);
        assert_eq!(p.up(0.1, &cfg()), vec![PadEvent::Click("left")]);
        p.down((0.0, 0.0), 1.0, false);
        let mut ev = Vec::new();
        for i in 1..=5 {
            ev.extend(p.update((i as f32 * 10.0, 0.0), 1, 1.0 + i as f64 * 0.05, &cfg()));
        }
        ev.extend(p.up(1.3, &cfg()));
        let total: i32 = ev.iter().map(|e| if let PadEvent::Move(x, _) = e { *x } else { 0 }).sum();
        assert_eq!(total, 50);
        assert!(!ev.iter().any(|e| matches!(e, PadEvent::Click(_))));
    }

    #[test]
    fn hold_drags_and_two_fingers_right_click() {
        let mut p = Pad::default();
        p.down((0.0, 0.0), 0.0, false);
        let ev = p.update((0.0, 0.0), 1, 0.4, &cfg());
        assert_eq!(ev, vec![PadEvent::Down]);
        assert_eq!(p.up(0.5, &cfg()), vec![PadEvent::Up]);
        p.down((0.0, 0.0), 2.0, false);
        p.update((0.0, 0.0), 2, 2.05, &cfg());
        assert_eq!(p.up(2.1, &cfg()), vec![PadEvent::Click("right")]);
    }
}
