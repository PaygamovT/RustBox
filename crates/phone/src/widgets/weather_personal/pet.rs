//! `pet`: an original slime drawn with shapes. It wobbles, blinks, jumps when tapped, looks busy
//! while the computer is loaded, thinks along with AI agents, asks for you when one of them waits,
//! dances to music and falls asleep after a quiet while.

use macroquad::prelude::{draw_ellipse, draw_triangle, vec2, Color, Vec2};
use serde_json::Value;

use super::util::hex_or;
use crate::core::chime::Tune;
use crate::core::layout::Rect;
use crate::ui::pace;
use crate::ui::shapes::{arc, circle, line, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{play_sound, Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("pet", || Box::new(Pet::default()));
}

/// What the pet is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    Idle,
    Happy,
    /// An AI session waits for an answer.
    Asked,
    Busy,
    Dancing,
    /// An AI session is at work.
    Thinking,
    Sleeping,
}

impl Mood {
    pub fn caption(self) -> &'static str {
        match self {
            Mood::Idle => "Just hanging out",
            Mood::Happy => "Wheee!",
            Mood::Asked => "An AI agent is waiting for you",
            Mood::Dancing => "I like this one",
            Mood::Thinking => "An AI agent is at work",
            Mood::Busy => "The computer is working hard",
            Mood::Sleeping => "Zzz...",
        }
    }
}

/// What the pet knows; the reactions the user switched off are left out.
#[derive(Debug, Clone, Copy, Default)]
pub struct World {
    pub since_tap: f64,
    pub quiet_minutes: f64,
    pub sleep_after: f64,
    pub cpu: Option<f64>,
    pub cpu_high: f64,
    pub ai_waits: bool,
    pub ai_works: bool,
    pub music: bool,
}

/// An AI session that waits longer than this is forgotten, not urgent (ms).
const FRESH_MS: i64 = 10 * 60_000;

/// `(waits for the user, is working)` from the feed of AI sessions.
pub fn ai_state(data: &Value, now_ms: i64) -> (bool, bool) {
    let list = data["sessions"].as_array().map(Vec::as_slice).unwrap_or_default();
    let is = |s: &Value, state: &str| s["state"] == state && now_ms - s["updated"].as_i64().unwrap_or(0) < FRESH_MS;
    (
        list.iter().any(|s| s["pending"].as_u64().unwrap_or(0) > 0 || is(s, "waiting")),
        list.iter().any(|s| is(s, "working")),
    )
}

/// Pick the mood from the situation.
pub fn mood(w: &World) -> Mood {
    if w.since_tap < 1.2 {
        Mood::Happy
    } else if w.ai_waits {
        Mood::Asked
    } else if w.cpu.is_some_and(|c| c >= w.cpu_high) {
        Mood::Busy
    } else if w.music {
        Mood::Dancing
    } else if w.ai_works {
        Mood::Thinking
    } else if w.quiet_minutes >= w.sleep_after {
        Mood::Sleeping
    } else {
        Mood::Idle
    }
}

#[derive(Default)]
struct Pet {
    /// `view.time` of the last tap (None = never).
    tapped_at: Option<f64>,
    last: Option<Mood>,
}

fn volume(w: &WidgetView) -> Option<f32> {
    w.opt_bool("sound", false).then(|| (w.opt_f64("soundVolume", 50.0) / 100.0).clamp(0.0, 1.0) as f32)
}

impl WidgetImpl for Pet {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let t = w.time;
        pace::want(12.0);
        let since = self.tapped_at.map_or(f64::MAX, |x| t - x);
        let quiet = (t - self.tapped_at.unwrap_or(0.0)) / 60.0;
        let now_ms = crate::core::clock::now_ms();
        let ai = w.feed("ai-sessions").filter(|_| w.opt_bool("reactAi", true)).map_or((false, false), |f| ai_state(&f.data, now_ms));
        let song = w.feed("media").filter(|_| w.opt_bool("reactMusic", true));
        let m = mood(&World {
            since_tap: since,
            quiet_minutes: quiet,
            sleep_after: w.opt_f64("sleepAfter", 5.0),
            cpu: w.state.map(|s| s.cpu.total).filter(|_| w.opt_bool("reactPc", true)),
            cpu_high: w.opt_f64("cpuHigh", 85.0),
            ai_waits: ai.0,
            ai_works: ai.1,
            music: song.is_some_and(|f| f.data["active"] == true && f.data["status"] == "playing"),
        });
        if self.last.replace(m).is_some_and(|old| old != m) && matches!(m, Mood::Asked | Mood::Dancing) {
            if let Some(v) = volume(w) {
                play_sound(Tune::Bloop, v);
            }
        }
        let body = hex_or(w.opt_str("color"), [0x4a, 0xde, 0x80]);
        let eye = hex_or(w.opt_str("eyeColor"), [0x11, 0x11, 0x11]);
        let mouth = hex_or(w.opt_str("mouthColor"), [0x11, 0x11, 0x11]);
        let caption = w.opt_bool("caption", true);
        let cap_h = if caption { 18.0 } else { 0.0 };
        let stage = Rect::new(r.x, r.y, r.w, r.h - cap_h);
        let size = stage.w.min(stage.h * 1.15) * 0.8;

        // squash and stretch: slow wobble, quick bounce when happy
        let wob = (t * 2.2).sin() as f32 * 0.035;
        let (mut sx, mut sy, mut lift) = (1.0 + wob, 1.0 - wob, 0.0);
        if m == Mood::Happy {
            let k = (since / 1.2).clamp(0.0, 1.0) as f32;
            lift = (k * std::f32::consts::PI * 2.0).sin().abs() * stage.h * 0.22 * (1.0 - k);
            sx = 1.0 - lift / stage.h * 0.4;
            sy = 1.0 + lift / stage.h * 0.5;
        }
        if m == Mood::Sleeping {
            sy = 0.92 + wob;
        }
        // about two beats a second, from one side to the other
        let beat = if m == Mood::Dancing { (t * 6.5).sin() as f32 } else { 0.0 };
        if m == Mood::Dancing {
            lift = beat.abs() * stage.h * 0.05;
            sx = 1.0 - beat.abs() * 0.05;
            sy = 1.0 + beat.abs() * 0.05;
        }
        let (bw, bh) = (size * sx, size * 0.8 * sy);
        let cx0 = stage.x + stage.w / 2.0 + beat * size * 0.07;
        let floor = stage.bottom() - 4.0;
        let top = floor - bh - lift;
        // shadow
        draw_ellipse(cx0, floor + 1.0, bw * 0.45 * (1.0 - lift / stage.h * 0.5), 4.0, 0.0, Color::new(0.0, 0.0, 0.0, 0.25));
        // body: a dome on a rounded base
        rounded_rect(Rect::new(cx0 - bw / 2.0, top + bh * 0.45, bw, bh * 0.55), bh * 0.22, body);
        // (macroquad's ellipse has 20 sides, far too few at this size)
        let (ry, cy) = (bh * 0.5, top + bh * 0.5);
        let at = |i: usize| {
            let (sin, cos) = (std::f32::consts::TAU * i as f32 / 72.0).sin_cos();
            vec2(cx0 + bw / 2.0 * cos, cy + ry * sin)
        };
        for i in 0..72 {
            draw_triangle(vec2(cx0, cy), at(i), at(i + 1), body);
        }
        draw_ellipse(cx0 - bw * 0.22, top + bh * 0.25, bw * 0.1, bh * 0.07, -0.6, Color::new(1.0, 1.0, 1.0, 0.35));

        // face
        let ey = top + bh * 0.52;
        let ex = bw * 0.2;
        let er = (bw * 0.055).max(2.5);
        let blink = (t % 4.3) < 0.14;
        for s in [-1.0f32, 1.0] {
            let x = cx0 + s * ex;
            match m {
                Mood::Sleeping => line(x - er * 1.4, ey, x + er * 1.4, ey, 2.0, eye),
                Mood::Happy | Mood::Dancing => arc(x, ey + er, er * 1.5, 2.2, std::f32::consts::PI * 1.1, std::f32::consts::PI * 1.9, eye),
                _ if blink => line(x - er * 1.2, ey, x + er * 1.2, ey, 2.0, eye),
                _ => {
                    // wide open when it calls, up to the ceiling when it thinks
                    let (big, dx, dy) = match m {
                        Mood::Asked => (1.35, 0.0, 0.0),
                        Mood::Thinking => (1.0, er * 0.5, -er * 0.7),
                        _ => (1.0, 0.0, 0.0),
                    };
                    circle(x + dx, ey + dy, er * big, eye);
                    circle(x + dx - er * 0.3, ey + dy - er * 0.3, er * 0.35, Color::new(1.0, 1.0, 1.0, 0.8));
                }
            }
        }
        let my = ey + bh * 0.2;
        match m {
            Mood::Happy | Mood::Dancing => arc(cx0, my - bh * 0.05, bw * 0.13, 2.5, 0.2, std::f32::consts::PI - 0.2, mouth),
            Mood::Asked => circle(cx0, my + 1.0, er * 0.9, mouth),
            Mood::Thinking => line(cx0 - bw * 0.05, my + 2.0, cx0 + bw * 0.08, my, 2.5, mouth),
            Mood::Busy => {
                line(cx0 - bw * 0.07, my + 2.0, cx0 + bw * 0.07, my + 2.0, 2.5, mouth);
                circle(cx0 + bw * 0.34, ey - er * 2.0 + ((t * 3.0) % 1.0) as f32 * er * 3.0, er * 0.9, Color::new(0.5, 0.78, 1.0, 0.9));
            }
            Mood::Sleeping => circle(cx0, my + 1.0, er * 0.8, mouth),
            Mood::Idle => arc(cx0, my - bh * 0.03, bw * 0.09, 2.2, 0.35, std::f32::consts::PI - 0.35, mouth),
        }
        // a word above the head, kept inside the card
        let (bx, by) = ((cx0 + bw * 0.42).min(r.right() - 12.0), (top + bh * 0.1).max(r.y + 12.0));
        match m {
            Mood::Asked => {
                let k = 1.0 + 0.12 * (t * 6.0).sin() as f32;
                circle(bx, by, 11.0 * k, Color::new(1.0, 0.7, 0.23, 1.0));
                cx.fonts.draw_fit("!", bx, by + 6.0, 17.0, 20.0, 0.5, Weight::Bold, Color::new(0.1, 0.1, 0.12, 1.0));
            }
            Mood::Thinking => {
                for i in 0..3 {
                    let on = ((t * 2.5) as usize) % 4 > i;
                    circle(bx - 14.0 + i as f32 * 8.0, by, 2.6, if on { cx.fg() } else { cx.track() });
                }
            }
            Mood::Dancing => {
                let k = ((t * 0.8) % 1.0) as f32;
                let note = Color { a: 1.0 - k, ..cx.accent() };
                crate::ui::icons::draw("music", bx - k * 6.0, by - k * 8.0, 15.0, note);
            }
            _ => {}
        }
        if m == Mood::Sleeping {
            let k = ((t * 0.7) % 1.0) as f32;
            let zs = cx.fonts;
            zs.draw("z", cx0 + bw * 0.38 + k * 8.0, top + bh * 0.2 - k * 14.0, 14.0, Weight::Bold, cx.muted());
            zs.draw("Z", cx0 + bw * 0.5 + k * 6.0, top - k * 10.0, 18.0, Weight::Bold, cx.muted());
        }
        if caption {
            cx.fonts.draw_aligned(m.caption(), r.x, r.bottom() - 2.0, r.w, 12.0, Align::Center, Weight::Regular, cx.muted());
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, _pos: Vec2) -> Option<Action> {
        self.tapped_at = Some(cx.view.time);
        if let Some(v) = volume(cx.view) {
            play_sound(Tune::Bloop, v);
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn mood_priorities() {
        let calm = World { since_tap: 30.0, quiet_minutes: 0.5, sleep_after: 5.0, cpu: Some(10.0), cpu_high: 85.0, ..World::default() };
        let busy = World { cpu: Some(90.0), ..calm };
        assert_eq!(mood(&World { since_tap: 0.5, ai_waits: true, ..busy }), Mood::Happy, "a tap wins");
        assert_eq!(mood(&World { ai_waits: true, music: true, ..busy }), Mood::Asked);
        assert_eq!(mood(&World { music: true, ..busy }), Mood::Busy);
        assert_eq!(mood(&World { cpu: None, ..busy }), Mood::Idle, "reaction switched off");
        assert_eq!(mood(&World { music: true, ai_works: true, ..calm }), Mood::Dancing);
        assert_eq!(mood(&World { ai_works: true, quiet_minutes: 9.0, ..calm }), Mood::Thinking);
        assert_eq!(mood(&World { quiet_minutes: 6.0, ..calm }), Mood::Sleeping);
        assert_eq!(mood(&calm), Mood::Idle);
        assert_eq!(mood(&World { since_tap: f64::MAX, quiet_minutes: 100.0, ..busy }), Mood::Busy, "load keeps it awake");
    }

    #[test]
    fn ai_sessions_that_matter() {
        let now = 1_000_000_000;
        let s = |state: &str, ago: i64, pending: u32| json!({"state": state, "updated": now - ago, "pending": pending});
        assert_eq!(ai_state(&json!({"sessions": [s("working", 5_000, 0), s("idle", 0, 0)]}), now), (false, true));
        assert_eq!(ai_state(&json!({"sessions": [s("waiting", 60_000, 0)]}), now), (true, false));
        assert_eq!(ai_state(&json!({"sessions": [s("waiting", 5 * 3_600_000, 0)]}), now), (false, false), "forgotten for hours");
        assert_eq!(ai_state(&json!({"sessions": [s("working", 3_600_000, 1)]}), now), (true, false), "a permission prompt");
        assert_eq!(ai_state(&Value::Null, now), (false, false));
    }
}
