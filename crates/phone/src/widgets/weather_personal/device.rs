//! This-device widgets: `battery`, `phoneapps`, `pcswitch`.

use std::path::Path;

use macroquad::prelude::Vec2;
use serde_json::json;

use super::textinput;
use crate::core::layout::Rect;
use crate::ui::shapes::{arc, color, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("battery", || Box::new(Battery::default()));
    reg.register("phoneapps", || Box::new(PhoneApps::default()));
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
                let mut sub = if b.plugged { "⚡ Charging".to_string() } else { "On battery".to_string() };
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

// ---------------------------------------------------------------- phoneapps

/// One launchable app of this device.
#[derive(Debug, Clone, PartialEq)]
pub struct AppEntry {
    pub name: String,
    pub package: String,
}

/// The apps to show: filtered by the `only` option (comma separated names or parts of names) and by
/// the search text, sorted by name.
pub fn filter_apps(all: &[AppEntry], only: &str, search: &str) -> Vec<AppEntry> {
    let wanted: Vec<String> = only.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
    let q = search.trim().to_lowercase();
    let mut out: Vec<AppEntry> = all
        .iter()
        .filter(|a| wanted.is_empty() || wanted.iter().any(|p| a.name.to_lowercase().contains(p)))
        .filter(|a| q.is_empty() || a.name.to_lowercase().contains(&q))
        .cloned()
        .collect();
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// Installed apps of the device. Listing them needs the Android PackageManager (JNI), which this
/// build does not have: only the desktop preview returns a sample.
pub fn device_apps() -> Option<Vec<AppEntry>> {
    if cfg!(target_os = "android") {
        return None;
    }
    Some(
        ["Camera", "Chrome", "Clock", "Files", "Gallery", "Maps", "Messages", "Music", "Notes", "Phone", "Settings", "Weather"]
            .iter()
            .map(|n| AppEntry { name: n.to_string(), package: format!("sample.{}", n.to_lowercase()) })
            .collect(),
    )
}

#[derive(Default)]
struct PhoneApps {
    page: usize,
    /// App tapped once while "ask before opening" is on.
    armed: Option<String>,
}

struct AppGeom {
    search: Option<Rect>,
    tiles: Vec<Rect>,
    more: Option<Rect>,
    per_page: usize,
}

fn app_geom(r: Rect, n: usize, page: usize, search: bool) -> AppGeom {
    let top = r.y + 20.0 + if search { 32.0 } else { 0.0 };
    let more_h = 18.0;
    let tile_w = 70.0;
    let tile_h = 68.0;
    let cols = ((r.w / tile_w).floor() as usize).max(1);
    let rows = ((((r.bottom() - top - more_h).max(0.0)) / tile_h).floor() as usize).max(1);
    let per_page = cols * rows;
    let cw = r.w / cols as f32;
    let tiles = (0..per_page.min(n.saturating_sub(page * per_page)))
        .map(|i| Rect::new(r.x + (i % cols) as f32 * cw, top + (i / cols) as f32 * tile_h, cw, tile_h))
        .collect();
    AppGeom {
        search: search.then(|| Rect::new(r.x, r.y + 20.0, r.w, 28.0)),
        tiles,
        more: (n > per_page).then(|| Rect::new(r.x, r.bottom() - more_h, r.w, more_h)),
        per_page,
    }
}

impl PhoneApps {
    fn list(&self, w: &WidgetView) -> (Option<Vec<AppEntry>>, String) {
        let search = w.data.and_then(|d| d.data["search"].as_str()).unwrap_or("").to_string();
        (device_apps().map(|all| filter_apps(&all, w.opt_str("only").unwrap_or(""), &search)), search)
    }
}

impl WidgetImpl for PhoneApps {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        let title = w.opt_str("title").filter(|t| !t.is_empty()).unwrap_or("Apps");
        cx.fonts.draw_aligned(title, r.x, r.y + 12.0, r.w, 12.0, Align::Left, Weight::Bold, cx.muted());
        let (apps, search) = self.list(w);
        let Some(apps) = apps else {
            let y = r.y + r.h / 2.0;
            cx.fonts.draw_aligned("The app list needs the Android app bridge", r.x, y, r.w, 13.0, Align::Center, Weight::Regular, cx.muted());
            cx.fonts.draw_aligned("(not available in this build)", r.x, y + 17.0, r.w, 12.0, Align::Center, Weight::Regular, cx.muted());
            return;
        };
        let g = app_geom(r, apps.len(), self.page, w.opt_bool("search", true));
        if let Some(s) = g.search {
            rounded_rect(s, 8.0, cx.track());
            let (text, col) = if search.is_empty() { ("Search apps".to_string(), cx.muted()) } else { (search.clone(), cx.fg()) };
            cx.fonts.draw_aligned(&text, s.x + 10.0, s.y + 19.0, s.w - 20.0, 13.0, Align::Left, Weight::Regular, col);
        }
        for (t, app) in g.tiles.iter().zip(apps.iter().skip(self.page * g.per_page)) {
            let armed = self.armed.as_deref() == Some(app.package.as_str());
            let icon_r = 17.0;
            let (cx0, cy0) = (t.x + t.w / 2.0, t.y + icon_r + 4.0);
            let hue = app.name.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b))) % 360;
            crate::ui::shapes::circle(cx0, cy0, icon_r, hsl(hue as f32));
            let initial = app.name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
            cx.fonts.draw_aligned(&initial, cx0 - icon_r, cy0 + 6.0, icon_r * 2.0, 17.0, Align::Center, Weight::Bold, macroquad::prelude::WHITE);
            if armed {
                crate::ui::shapes::ring(cx0, cy0, icon_r + 3.0, 2.0, cx.accent());
            }
            cx.fonts.draw_aligned(&app.name, t.x + 2.0, t.y + 52.0, t.w - 4.0, 11.0, Align::Center, Weight::Regular, cx.fg());
        }
        if let Some(m) = g.more {
            let pages = apps.len().div_ceil(g.per_page);
            cx.fonts.draw_aligned(&format!("Page {} / {} ›", self.page + 1, pages), m.x, m.y + 13.0, m.w, 11.0, Align::Center, Weight::Regular, cx.accent());
        }
        if apps.is_empty() {
            cx.fonts.draw_aligned("No matching apps", r.x, r.y + r.h / 2.0, r.w, 13.0, Align::Center, Weight::Regular, cx.muted());
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let w = cx.view;
        let r = Rect::new(rect.x + 8.0, rect.y + 8.0, rect.w - 16.0, rect.h - 16.0);
        let (apps, search) = self.list(w);
        let apps = apps?;
        let g = app_geom(r, apps.len(), self.page, w.opt_bool("search", true));
        if g.search.is_some_and(|s| s.contains(pos.x, pos.y)) {
            textinput::open(textinput::Request {
                page: w.page.to_string(),
                widget: w.widget.id.clone(),
                title: "Search apps".into(),
                text: search,
                multiline: false,
                max_len: 40,
                finish: Box::new(|t| json!({ "search": t })),
            });
            return None;
        }
        if g.more.is_some_and(|m| m.contains(pos.x, pos.y)) {
            let pages = apps.len().div_ceil(g.per_page);
            self.page = (self.page + 1) % pages;
            return None;
        }
        let hit = g.tiles.iter().position(|t| t.contains(pos.x, pos.y))?;
        let app = &apps[self.page * g.per_page + hit];
        if w.opt_bool("confirm", false) && self.armed.as_deref() != Some(app.package.as_str()) {
            self.armed = Some(app.package.clone());
            cx.toast(format!("Tap again to open {}", app.name));
            return None;
        }
        self.armed = None;
        // Launching needs an Android intent (JNI); the preview only says what would happen.
        cx.toast(format!("Would open {} (launching needs the Android bridge)", app.name));
        None
    }
}

fn hsl(h: f32) -> macroquad::prelude::Color {
    let (s, l) = (0.45f32, 0.42f32);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((h / 60.0) % 2.0 - 1.0).abs());
    let m = l - c / 2.0;
    let (r, g, b) = match h as u32 / 60 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    macroquad::prelude::Color::new(r + m, g + m, b + m, 1.0)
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
        if !title.is_empty() {
            cx.fonts.draw_aligned(title, r.x, r.y + 12.0, r.w, 12.0, Align::Left, Weight::Bold, cx.muted());
            y += 20.0;
        }
        let chip = Rect::new(r.x, y, (r.w * 0.5).clamp(80.0, 160.0), 32.0);
        rounded_rect(chip, 10.0, cx.accent());
        cx.fonts.draw_aligned("This computer", chip.x, chip.y + 21.0, chip.w, 13.0, Align::Center, Weight::Bold, color(cx.pal.bg));
        cx.fonts.draw_aligned(
            "Switching needs a second paired computer (not available yet)",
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

    #[test]
    fn app_filtering() {
        let all: Vec<AppEntry> = ["Maps", "camera", "Music", "Clock"]
            .iter()
            .map(|n| AppEntry { name: n.to_string(), package: n.to_string() })
            .collect();
        assert_eq!(filter_apps(&all, "", "").iter().map(|a| a.name.as_str()).collect::<Vec<_>>(), ["camera", "Clock", "Maps", "Music"]);
        assert_eq!(filter_apps(&all, "ma, mus", "").len(), 2);
        assert_eq!(filter_apps(&all, "", "CL").len(), 1);
        assert!(filter_apps(&all, "zzz", "").is_empty());
    }

    #[test]
    fn app_grid_pages_and_fits() {
        let r = Rect::new(0.0, 0.0, 300.0, 200.0);
        let g = app_geom(r, 40, 0, true);
        assert!(g.search.is_some() && g.more.is_some());
        assert!(g.tiles.len() == g.per_page && g.per_page >= 4);
        assert!(g.tiles.iter().all(|t| t.bottom() <= r.bottom()));
        let g2 = app_geom(r, 3, 0, false);
        assert!(g2.more.is_none() && g2.tiles.len() == 3);
        let last = app_geom(r, 40, 5, true);
        assert!(last.tiles.len() <= last.per_page);
    }
}
