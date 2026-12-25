//! This-device widgets: `battery`, `pcswitch`.

use std::path::Path;

use crate::core::layout::Rect;
use crate::ui::shapes::{arc, color, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{DrawCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("battery", || Box::new(Battery::default()));
    reg.register("pcswitch", || Box::new(PcSwitch));
}

// ---------------------------------------------------------------- battery

/// Battery of the phone running this panel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading {
    pub level: u8,
    pub plugged: bool,
    pub temp_c: Option<f32>,
}

/// Read `capacity`, `status` and `temp` (tenths of a degree) from a power-supply directory.
pub fn read_from(dir: &Path) -> Option<Reading> {
    let text = |f: &str| std::fs::read_to_string(dir.join(f)).ok().map(|s| s.trim().to_string());
    let level = text("capacity")?.parse::<u8>().ok()?.min(100);
    let status = text("status").unwrap_or_default().to_lowercase();
    Some(Reading {
        level,
        plugged: status == "charging" || status == "full",
        temp_c: text("temp").and_then(|t| t.parse::<f32>().ok()).map(|t| t / 10.0),
    })
}

/// Android exposes the battery under `/sys/class/power_supply` (no JNI needed); on the desktop
/// preview a fixed sample is shown.
pub fn read_phone() -> Option<Reading> {
    if cfg!(target_os = "android") {
        ["battery", "Battery", "bms"]
            .iter()
            .find_map(|n| read_from(&Path::new("/sys/class/power_supply").join(n)))
    } else {
        Some(Reading { level: 76, plugged: true, temp_c: Some(31.0) })
    }
}

/// Dial colour for a level (green when plugged in).
pub fn level_color(level: u8, plugged: bool) -> [u8; 3] {
    if plugged {
        [0x22, 0xc5, 0x5e]
    } else if level <= 20 {
        [0xef, 0x44, 0x44]
    } else if level <= 40 {
        [0xf5, 0x9e, 0x0b]
    } else {
        [0x84, 0xcc, 0x16]
    }
}

#[derive(Default)]
struct Battery {
    last: Option<(f64, Option<Reading>)>,
}

impl WidgetImpl for Battery {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        if self.last.is_none_or(|(t, _)| w.time - t > 20.0) {
            self.last = Some((w.time, read_phone()));
        }
        let reading = self.last.and_then(|l| l.1);
        let r = cx.inner(rect);
        let label_h = 30.0;
        let radius = ((r.h - label_h).min(r.w) / 2.0 - 4.0).max(14.0);
        let (mx, my) = (r.x + r.w / 2.0, r.y + (r.h - label_h) / 2.0);
        let th = (radius * 0.2).clamp(4.0, 10.0);
        let full = std::f32::consts::TAU;
        let start = -std::f32::consts::FRAC_PI_2;
        arc(mx, my, radius, th, start, start + full * 0.9999, cx.track());
        match reading {
            Some(b) => {
                let col = color(level_color(b.level, b.plugged));
                if b.level > 0 {
                    arc(mx, my, radius, th, start, start + full * f32::from(b.level) / 100.0, col);
                }
                let size = (radius * 0.7).clamp(14.0, 34.0);
                cx.fonts.draw_aligned(&format!("{}%", b.level), mx - radius, my + size * 0.35, radius * 2.0, size, Align::Center, Weight::Bold, cx.fg());
                let mut sub = if b.plugged { "Charging".to_string() } else { "On battery".to_string() };
                if let Some(t) = b.temp_c.filter(|t| *t > 0.0) {
                    sub += &format!(" · {t:.0}°C");
                }
                cx.fonts.draw_aligned("PHONE", r.x, r.bottom() - 14.0, r.w, 11.0, Align::Center, Weight::Bold, cx.muted());
                cx.fonts.draw_aligned(&sub, r.x, r.bottom() - 1.0, r.w, 11.0, Align::Center, Weight::Regular, cx.muted());
            }
            None => {
                cx.fonts.draw_aligned("—", mx - radius, my + 8.0, radius * 2.0, 24.0, Align::Center, Weight::Bold, cx.muted());
                cx.fonts.draw_aligned("Battery unavailable", r.x, r.bottom() - 4.0, r.w, 11.0, Align::Center, Weight::Regular, cx.muted());
            }
        }
    }
}

// ---------------------------------------------------------------- pcswitch

/// Shows the computers this phone could switch to. The phone app keeps a single paired computer, so
/// switching is not available yet: the widget explains how it will work.
struct PcSwitch;

impl WidgetImpl for PcSwitch {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let title = w.opt_str("title").unwrap_or("Computers");
        let mut y = r.y;
        // one row has room for the button only
        if !title.is_empty() && r.h >= 56.0 {
            cx.fonts.draw_aligned(title, r.x, r.y + 12.0, r.w, 12.0, Align::Left, Weight::Bold, cx.muted());
            y += 20.0;
        }
        let w = if r.w < 180.0 { r.w } else { (r.w * 0.5).clamp(80.0, 160.0) };
        let chip = Rect::new(r.x, y, w, (r.bottom() - y).min(32.0));
        rounded_rect(chip, 10.0, cx.accent());
        cx.fonts.draw_fit("This computer", chip.x + chip.w / 2.0, chip.y + chip.h / 2.0 + 4.5, 13.0, chip.w - 10.0, 0.5, Weight::Bold, color(cx.pal.bg));
        if chip.bottom() + 18.0 <= r.bottom() {
            cx.fonts.draw_aligned(
                "Needs a second paired computer",
                r.x,
                chip.bottom() + 16.0,
                r.w,
                11.0,
                Align::Left,
                Weight::Regular,
                cx.muted(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn battery_files_are_parsed() {
        let dir = tempfile_dir();
        std::fs::write(dir.join("capacity"), "83\n").unwrap();
        std::fs::write(dir.join("status"), "Charging\n").unwrap();
        std::fs::write(dir.join("temp"), "312\n").unwrap();
        let r = read_from(&dir).unwrap();
        assert_eq!((r.level, r.plugged), (83, true));
        assert!((r.temp_c.unwrap() - 31.2).abs() < 1e-3);
        std::fs::write(dir.join("status"), "Discharging\n").unwrap();
        std::fs::write(dir.join("capacity"), "250").unwrap();
        let r = read_from(&dir).unwrap();
        assert!(!r.plugged);
        assert_eq!(r.level, 100, "clamped");
        std::fs::remove_file(dir.join("capacity")).unwrap();
        assert!(read_from(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn tempfile_dir() -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("rustbox-batt-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn dial_colours() {
        assert_eq!(level_color(10, true), [0x22, 0xc5, 0x5e]);
        assert_eq!(level_color(10, false), [0xef, 0x44, 0x44]);
        assert_eq!(level_color(30, false), [0xf5, 0x9e, 0x0b]);
        assert_eq!(level_color(80, false), [0x84, 0xcc, 0x16]);
    }
}
