//! `pet`: an original slime drawn with shapes. It wobbles, blinks, jumps when tapped, looks busy
//! while the computer is loaded and falls asleep after a quiet while. (The original's custom sprite
//! folders and its AI/CI/music reactions are not implemented.)

use macroquad::prelude::{draw_ellipse, draw_triangle, vec2, Color, Vec2};

use super::util::hex_or;
use crate::core::layout::Rect;
use crate::ui::pace;
use crate::ui::shapes::{arc, circle, line, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("pet", || Box::new(Pet::default()));
}

/// What the pet is doing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    Idle,
    Happy,
    Busy,
    Sleeping,
}

impl Mood {
    pub fn caption(self) -> &'static str {
        match self {
            Mood::Idle => "Just hanging out",
            Mood::Happy => "Wheee!",
            Mood::Busy => "The computer is working hard",
            Mood::Sleeping => "Zzz...",
        }
    }
}

/// Pick the mood from the situation.
pub fn mood(since_tap: f64, quiet_minutes: f64, sleep_after: f64, cpu: Option<f64>, cpu_high: f64, react_pc: bool) -> Mood {
    if since_tap < 1.2 {
        Mood::Happy
    } else if react_pc && cpu.is_some_and(|c| c >= cpu_high) {
        Mood::Busy
    } else if quiet_minutes >= sleep_after {
        Mood::Sleeping
    } else {
        Mood::Idle
    }
}

#[derive(Default)]
struct Pet {
    /// `view.time` of the last tap (None = never).
    tapped_at: Option<f64>,
}

impl WidgetImpl for Pet {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let t = w.time;
        pace::want(12.0);
        let since = self.tapped_at.map_or(f64::MAX, |x| t - x);
        let quiet = (t - self.tapped_at.unwrap_or(0.0)) / 60.0;
        let cpu = w.state.map(|s| s.cpu.total);
        let m = mood(since, quiet, w.opt_f64("sleepAfter", 5.0), cpu, w.opt_f64("cpuHigh", 85.0), w.opt_bool("reactPc", true));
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
        let (bw, bh) = (size * sx, size * 0.8 * sy);
        let cx0 = stage.x + stage.w / 2.0;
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
                Mood::Happy => arc(x, ey + er, er * 1.5, 2.2, std::f32::consts::PI * 1.1, std::f32::consts::PI * 1.9, eye),
                _ if blink => line(x - er * 1.2, ey, x + er * 1.2, ey, 2.0, eye),
                _ => {
                    circle(x, ey, er, eye);
                    circle(x - er * 0.3, ey - er * 0.3, er * 0.35, Color::new(1.0, 1.0, 1.0, 0.8));
                }
            }
        }
        let my = ey + bh * 0.2;
        match m {
            Mood::Happy => arc(cx0, my - bh * 0.05, bw * 0.13, 2.5, 0.2, std::f32::consts::PI - 0.2, mouth),
            Mood::Busy => {
                line(cx0 - bw * 0.07, my + 2.0, cx0 + bw * 0.07, my + 2.0, 2.5, mouth);
                circle(cx0 + bw * 0.34, ey - er * 2.0 + ((t * 3.0) % 1.0) as f32 * er * 3.0, er * 0.9, Color::new(0.5, 0.78, 1.0, 0.9));
            }
            Mood::Sleeping => circle(cx0, my + 1.0, er * 0.8, mouth),
            Mood::Idle => arc(cx0, my - bh * 0.03, bw * 0.09, 2.2, 0.35, std::f32::consts::PI - 0.35, mouth),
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
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mood_priorities() {
        assert_eq!(mood(0.5, 0.0, 5.0, Some(99.0), 85.0, true), Mood::Happy, "a tap wins");
        assert_eq!(mood(30.0, 0.5, 5.0, Some(90.0), 85.0, true), Mood::Busy);
        assert_eq!(mood(30.0, 0.5, 5.0, Some(90.0), 85.0, false), Mood::Idle, "reaction switched off");
        assert_eq!(mood(30.0, 6.0, 5.0, Some(10.0), 85.0, true), Mood::Sleeping);
        assert_eq!(mood(30.0, 1.0, 5.0, None, 85.0, true), Mood::Idle);
        assert_eq!(mood(f64::MAX, 100.0, 5.0, Some(90.0), 85.0, true), Mood::Busy, "load keeps it awake");
    }
}
