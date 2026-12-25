//! `phoneapps`: the apps of this phone with their icons, and search; a tap opens one. Android's
//! side is `android/java/Apps.java`, the desktop preview shows a sample.

use std::collections::HashMap;

use macroquad::prelude::{draw_texture_ex, vec2, DrawTextureParams, FilterMode, Texture2D, Vec2, WHITE};
use serde_json::json;

use super::textinput;
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, ring, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, SwipeDir, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("phoneapps", || Box::new(PhoneApps::default()));
}

/// One launchable app of this device.
#[derive(Debug, Clone, PartialEq)]
pub struct AppEntry {
    pub name: String,
    pub package: String,
}

/// `package<tab>name` lines.
pub fn parse_apps(text: &str) -> Vec<AppEntry> {
    text.lines()
        .filter_map(|l| l.split_once('\t'))
        .filter(|(package, name)| !package.is_empty() && !name.trim().is_empty())
        .map(|(package, name)| AppEntry { name: name.trim().into(), package: package.into() })
        .collect()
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

/// What the device says about its apps.
pub enum Installed {
    /// The installed RustBox package is from before this widget: a new one is needed.
    OldPackage,
    Loading,
    Known(String),
}

#[cfg(target_os = "android")]
use crate::ui::android_apps as device;

/// The preview on a computer has no apps to open.
#[cfg(not(target_os = "android"))]
mod device {
    use super::Installed;

    pub fn list() -> Installed {
        let names = ["Camera", "Chrome", "Clock", "Files", "Gallery", "Maps", "Messages", "Music", "Notes", "Phone", "Settings", "Weather"];
        Installed::Known(names.iter().map(|n| format!("sample.{}\t{n}\n", n.to_lowercase())).collect())
    }

    pub fn icon(_package: &str) -> Option<Vec<u8>> {
        None
    }

    pub fn open(_package: &str) -> bool {
        false
    }
}

/// Icons come as this many pixels, square, RGBA (`Apps.ICON`).
const ICON_PX: usize = 96;
/// Seconds between two looks at the installed apps, before and after the first answer.
const ASK_EVERY: (f64, f64) = (0.3, 60.0);

#[derive(Default)]
struct PhoneApps {
    page: usize,
    /// App tapped once while "ask before opening" is on.
    armed: Option<String>,
    all: Option<Vec<AppEntry>>,
    text: String,
    old_package: bool,
    ask_at: f64,
    /// `None` = asked for, or an app without a usable icon.
    icons: HashMap<String, Option<Texture2D>>,
}

/// Android's colours are multiplied by the opacity; textures are drawn with plain colours.
fn plain_alpha(rgba: &mut [u8]) {
    for p in rgba.chunks_exact_mut(4) {
        let a = u32::from(p[3]);
        if a > 0 && a < 255 {
            for c in &mut p[..3] {
                *c = (u32::from(*c) * 255 / a).min(255) as u8;
            }
        }
    }
}

struct Geom {
    search: Option<Rect>,
    tiles: Vec<Rect>,
    /// Page count in the title row; a tap turns the page.
    next: Option<Rect>,
    per_page: usize,
}

const HEAD: f32 = 20.0;

fn geom(r: Rect, n: usize, page: usize, search: bool) -> Geom {
    let (tile_w, tile_h) = (66.0, 66.0);
    // a low widget keeps its only row of apps instead of the search field
    let search = search && r.h >= HEAD + 34.0 + tile_h;
    let top = r.y + HEAD + if search { 34.0 } else { 0.0 };
    let space = (r.bottom() - top).max(10.0);
    let cols = ((r.w / tile_w).floor() as usize).max(1);
    let rows = ((space / tile_h).floor() as usize).max(1);
    let per_page = cols * rows;
    let (cw, ch) = (r.w / cols as f32, (space / rows as f32).min(88.0));
    let tiles = (0..per_page.min(n.saturating_sub(page * per_page)))
        .map(|i| Rect::new(r.x + (i % cols) as f32 * cw, top + (i / cols) as f32 * ch, cw, ch))
        .collect();
    Geom {
        search: search.then(|| Rect::new(r.x, r.y + HEAD, r.w, 28.0)),
        tiles,
        next: (n > per_page).then(|| Rect::new(r.right() - 70.0, r.y - 6.0, 76.0, HEAD + 6.0)),
        per_page,
    }
}

impl PhoneApps {
    /// Ask the device now and then: the list appears late and changes when apps come and go.
    fn refresh(&mut self, now: f64) {
        if now < self.ask_at {
            return;
        }
        self.old_package = false;
        match device::list() {
            Installed::OldPackage => self.old_package = true,
            Installed::Loading => {}
            Installed::Known(text) => {
                if self.all.is_none() || text != self.text {
                    self.all = Some(parse_apps(&text));
                    self.text = text;
                }
            }
        }
        self.ask_at = now + if self.all.is_some() || self.old_package { ASK_EVERY.1 } else { ASK_EVERY.0 };
    }

    fn list(&self, w: &WidgetView) -> (Vec<AppEntry>, String) {
        let search = w.data.and_then(|d| d.data["search"].as_str()).unwrap_or("").to_string();
        (filter_apps(self.all.as_deref().unwrap_or_default(), w.opt_str("only").unwrap_or(""), &search), search)
    }

    fn icon(&mut self, package: &str) -> Option<Texture2D> {
        if let Some(Some(t)) = self.icons.get(package) {
            return Some(t.clone());
        }
        if let Some(mut rgba) = device::icon(package) {
            let texture = (rgba.len() == ICON_PX * ICON_PX * 4).then(|| {
                plain_alpha(&mut rgba);
                let t = Texture2D::from_rgba8(ICON_PX as u16, ICON_PX as u16, &rgba);
                t.set_filter(FilterMode::Linear);
                t
            });
            self.icons.insert(package.into(), texture.clone());
            return texture;
        }
        None
    }

    fn pages(&self, total: usize, per_page: usize) -> usize {
        total.div_ceil(per_page.max(1)).max(1)
    }
}

impl WidgetImpl for PhoneApps {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.refresh(w.time);
        let r = cx.inner(rect);
        let title = w.opt_str("title").filter(|t| !t.is_empty()).unwrap_or("Phone apps");
        let below = Rect::new(r.x, r.y + HEAD, r.w, (r.h - HEAD).max(10.0));
        let (apps, search) = self.list(w);
        let g = geom(r, apps.len(), self.page, w.opt_bool("search", true));
        let pages = self.pages(apps.len(), g.per_page);
        if self.page >= pages {
            self.page = 0; // apps went away: right from the next frame
        }
        let count = if g.next.is_some() { format!("{} / {pages} ›", self.page + 1) } else { String::new() };
        cx.fonts.draw_pair((title, 12.0, cx.muted()), (&count, 11.0, Weight::Regular, cx.accent()), r.x, r.y + 12.0, r.w);
        if self.old_package {
            return crate::ui::empty::draw(cx, below, "This needs the newest RustBox app. Tap to install it.");
        }
        if self.all.is_none() {
            return crate::ui::empty::draw(cx, below, "Loading…");
        }
        if let Some(s) = g.search {
            rounded_rect(s, 8.0, cx.track());
            let (text, col) = if search.is_empty() { ("Search apps", cx.muted()) } else { (search.as_str(), cx.fg()) };
            cx.fonts.draw_aligned(text, s.x + 10.0, s.y + 19.0, s.w - 20.0, 13.0, Align::Left, Weight::Regular, col);
        }
        let mut waiting = false;
        for (t, app) in g.tiles.iter().zip(apps.iter().skip(self.page * g.per_page)) {
            let side = (t.h - 22.0).min(t.w - 14.0).clamp(18.0, 46.0);
            let (mx, my) = (t.x + t.w / 2.0, t.y + side / 2.0 + 2.0);
            if let Some(icon) = self.icon(&app.package) {
                let params = DrawTextureParams { dest_size: Some(vec2(side, side)), ..Default::default() };
                draw_texture_ex(&icon, mx - side / 2.0, my - side / 2.0, WHITE, params);
            } else {
                waiting |= !self.icons.contains_key(&app.package);
                let hue = app.name.bytes().fold(0u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b))) % 360;
                circle(mx, my, side * 0.46, hsl(hue as f32));
                let initial: String = app.name.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_default();
                cx.fonts.draw_fit(&initial, mx, my + side * 0.17, side * 0.48, side, 0.5, Weight::Bold, WHITE);
            }
            if self.armed.as_deref() == Some(app.package.as_str()) {
                ring(mx, my, side * 0.5 + 3.0, 2.0, cx.accent());
            }
            cx.fonts.draw_aligned(&app.name, t.x + 2.0, my + side / 2.0 + 13.0, t.w - 4.0, 10.5, Align::Center, Weight::Regular, cx.fg());
        }
        if waiting && cfg!(target_os = "android") {
            crate::ui::pace::want(10.0); // icons arrive one after the other
        }
        if apps.is_empty() {
            crate::ui::empty::draw(cx, Rect::new(below.x, below.y + 34.0, below.w, (below.h - 34.0).max(20.0)), "No matching apps");
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        if self.old_package {
            crate::core::engine::ask_for_package();
            cx.toast("Downloading the new RustBox app. Android will ask you to install it.");
            return None;
        }
        self.all.as_ref()?;
        let w = cx.view;
        let r = Rect::new(rect.x + 8.0, rect.y + 8.0, rect.w - 16.0, rect.h - 16.0);
        let (apps, search) = self.list(w);
        let g = geom(r, apps.len(), self.page, w.opt_bool("search", true));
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
        if g.next.is_some_and(|m| m.contains(pos.x, pos.y)) {
            self.page = (self.page + 1) % self.pages(apps.len(), g.per_page);
            return None;
        }
        let hit = g.tiles.iter().position(|t| t.contains(pos.x, pos.y))?;
        let app = apps.get(self.page * g.per_page + hit)?;
        if w.opt_bool("confirm", false) && self.armed.as_deref() != Some(app.package.as_str()) {
            self.armed = Some(app.package.clone());
            cx.toast(format!("Tap again to open {}", app.name));
            return None;
        }
        self.armed = None;
        if !device::open(&app.package) {
            cx.toast(format!("{} opens on the phone only", app.name));
        }
        None
    }

    fn on_swipe(&mut self, cx: &mut TapCtx, rect: Rect, _pos: Vec2, dir: SwipeDir) -> Option<Action> {
        let r = Rect::new(rect.x + 8.0, rect.y + 8.0, rect.w - 16.0, rect.h - 16.0);
        let total = self.list(cx.view).0.len();
        let pages = self.pages(total, geom(r, total, 0, cx.view.opt_bool("search", true)).per_page);
        self.page = (self.page + if dir == SwipeDir::Up { 1 } else { pages - 1 }) % pages;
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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn android_lines_become_apps() {
        let apps = parse_apps("com.a\tКарты\nbroken\n\tno package\ncom.b\t \ncom.c\tTab\tin name\n");
        let names: Vec<_> = apps.iter().map(|a| (a.package.as_str(), a.name.as_str())).collect();
        assert_eq!(names, [("com.a", "Карты"), ("com.c", "Tab\tin name")]);
    }

    #[test]
    fn grid_pages_and_fits() {
        let r = Rect::new(0.0, 0.0, 300.0, 200.0);
        let g = geom(r, 40, 0, true);
        assert!(g.search.is_some() && g.next.is_some());
        assert!(g.tiles.len() == g.per_page && g.per_page >= 4);
        let g2 = geom(r, 3, 0, false);
        assert!(g2.next.is_none() && g2.tiles.len() == 3);
        // the smallest size: a row of whole tiles, without the search field
        let low = Rect::new(0.0, 0.0, 180.0, 90.0);
        let g3 = geom(low, 40, 0, true);
        assert!(g3.search.is_none() && g3.tiles.len() == 2);
        for (area, g) in [(r, &g), (r, &g2), (low, &g3)] {
            assert!(g.tiles.iter().all(|t| t.bottom() <= area.bottom() + 0.01 && t.right() <= area.right() + 0.01));
        }
        let last = geom(r, 40, 5, true);
        assert!(last.tiles.len() <= last.per_page);
    }

    #[test]
    fn half_transparent_pixels_get_their_colour_back() {
        let mut px = [64, 32, 0, 128, 10, 20, 30, 255, 0, 0, 0, 0];
        plain_alpha(&mut px);
        assert_eq!(px, [127, 63, 0, 128, 10, 20, 30, 255, 0, 0, 0, 0]);
    }
}
