//! Choice widgets: `audio-outputs`, `audio-inputs`, `audio-devices`, `audio-profiles`,
//! `audio-routing`, `external-mixer`.

use macroquad::prelude::Vec2;
use serde_json::{json, Value};

use super::kit::*;
use super::model::*;
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, color, rounded_rect};
use crate::ui::text::Weight;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("audio-outputs", || Box::new(Devices::default()));
    reg.register("audio-inputs", || Box::new(Devices::default()));
    reg.register("audio-devices", || Box::new(Devices::default()));
    reg.register("audio-profiles", || Box::new(Profiles::default()));
    reg.register("audio-routing", || Box::new(Routing));
    reg.register("external-mixer", || Box::new(External));
}

fn lines(w: &WidgetView, key: &str) -> Vec<String> {
    w.widget
        .options
        .get(key)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

fn arr(d: &Value, key: &str) -> Vec<Value> {
    d[key].as_array().cloned().unwrap_or_default()
}

/// One selectable entry.
struct Choice {
    label: String,
    active: bool,
    action: Action,
}

fn draw_choices(cx: &DrawCtx, area: Rect, items: &[Choice], layout: &str, hits: &mut Hits) {
    let mut cells = choice_cells(area, items.len(), layout);
    let count = cells.len() < items.len() && area.h > 52.0;
    if count {
        // a line for the number left out
        cells = choice_cells(Rect::new(area.x, area.y, area.w, area.h - 15.0), items.len(), layout);
    }
    draw_cells(cx, &cells, items, layout, hits);
    if count {
        text_right(cx, &format!("+{} more", items.len() - cells.len()), area.x, area.bottom() - 4.0, 11.0, area.w, Weight::Regular, cx.muted());
    }
}

/// One button per cell; items without a cell are left out.
fn draw_cells(cx: &DrawCtx, cells: &[Rect], items: &[Choice], layout: &str, hits: &mut Hits) {
    for (it, c) in items.iter().zip(cells) {
        let bg = if it.active { color(crate::core::model::mix(cx.pal.card(), cx.pal.accent, 0.35)) } else { cx.track() };
        rounded_rect(*c, 10.0, bg);
        let mid = c.y + c.h / 2.0;
        if layout == "vertical" || layout == "list" {
            circle(c.x + 16.0, mid, 6.0, if it.active { cx.accent() } else { cx.muted() });
            if it.active {
                circle(c.x + 16.0, mid, 2.5, cx.fg());
            }
            text_left(cx, &it.label, c.x + 32.0, mid, 14.0, c.w - 42.0, if it.active { Weight::Bold } else { Weight::Regular }, cx.fg());
        } else {
            let lines = cx.fonts.wrap(&it.label, 13.0, c.w - 12.0, Weight::Regular);
            let n = lines.len().min(2);
            for (i, l) in lines.iter().take(2).enumerate() {
                let y = mid + (i as f32 - (n as f32 - 1.0) / 2.0) * 16.0;
                text_center(cx, l, c.x + c.w / 2.0, y, 13.0, c.w - 8.0, if it.active { Weight::Bold } else { Weight::Regular }, cx.fg());
            }
            if it.active {
                circle(c.right() - 9.0, c.y + 9.0, 4.0, cx.accent());
            }
        }
        hits.add(*c, it.action.clone());
    }
}

// ------------------------------------------------------------------ devices

#[derive(Default)]
struct Devices {
    hits: Hits,
    page: usize,
    pages: usize,
    next: Option<Rect>,
}

fn device_choices(list: &[Value], filter: &[String], labels: &[String], role: &str, kind: &str) -> Vec<Choice> {
    filtered(list, filter)
        .into_iter()
        .map(|d| Choice {
            label: label_for(labels, d["name"].as_str().unwrap_or("?")),
            active: is_default(d, role),
            action: Action::with_args("audio.default", json!({ "device": d["id"], "kind": kind })),
        })
        .collect()
}

impl Devices {
    fn draw_ports(&mut self, cx: &DrawCtx, r: Rect, w: &WidgetView, items: &[Choice], layout: &str, output: bool) {
        let (icon, title) = if output { ("volume", "p.audio.out") } else { ("mic", "p.audio.in") };
        let area = control_title(cx, r, w, icon, title);
        if items.is_empty() {
            let msg = match (crate::core::i18n::lang(), output) {
                ("ru", true) => "Нет устройства",
                ("ru", false) => "Нет микрофона",
                (_, true) => "No output device",
                (_, false) => "No microphone",
            };
            return note(cx, area, msg);
        }
        if !matches!(layout, "vertical" | "list") {
            return draw_choices(cx, area, items, layout, &mut self.hits);
        }
        let per = ((area.h + 4.0) / 32.0).floor().max(1.0) as usize;
        self.pages = items.len().div_ceil(per);
        self.page = self.page.min(self.pages - 1);
        if self.pages > 1 && area.y > r.y {
            self.next = Some(Rect::new(r.x, r.y, r.w, area.y - r.y));
            text_right(cx, &format!("{}/{}", self.page + 1, self.pages), r.x, r.y + 7.0, 10.0, r.w, Weight::Regular, cx.muted());
        }
        let visible = &items[self.page * per..items.len().min((self.page + 1) * per)];
        let step = ((area.h + 4.0) / visible.len() as f32).min(56.0);
        let y = area.y + (area.h - step * visible.len() as f32 + 4.0) * 0.5;
        for (i, it) in visible.iter().enumerate() {
            let cell = Rect::new(area.x, y + i as f32 * step, area.w, step - 4.0);
            let fill = if it.active { crate::ui::icons::tile_fill(cx.track(), cx.accent(), 0.24) } else { cx.track() };
            rounded_rect(cell, 8.0, fill);
            let mid = cell.y + cell.h * 0.5;
            if it.active {
                crate::ui::icons::draw("check", cell.x + 11.0, mid, 15.0, cx.accent());
            } else {
                circle(cell.x + 11.0, mid, 2.5, cx.muted());
            }
            let weight = if it.active { Weight::Bold } else { Weight::Regular };
            let width = (cell.w - 26.0).max(1.0);
            let name = it.label.split_once(" (").map_or(it.label.as_str(), |(short, _)| short);
            let name = if cx.fonts.width(&it.label, 11.0, weight) <= width { &it.label } else { name };
            let size = cx.fonts.fit_size(name, 13.0, width, weight).max(10.0);
            text_left(cx, name, cell.x + 21.0, mid, size, width, weight, cx.fg());
            self.hits.add(cell, it.action.clone());
        }
    }
}

impl WidgetImpl for Devices {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        self.next = None;
        self.pages = 1;
        self.hits.clear();
        let Some(d) = data_or_note(cx, r, w, "audio-devices", "devices") else { return };
        let layout = w.opt_str("layout").unwrap_or("vertical");
        let role = w.opt_str("role").unwrap_or("all");
        let labels = lines(w, "labels");
        let (outs, ins) = (arr(d, "outputs"), arr(d, "inputs"));
        match w.widget.kind.as_str() {
            "audio-outputs" => {
                let c = device_choices(&outs, &lines(w, "devices"), &labels, role, "out");
                self.draw_ports(cx, r, w, &c, layout, true);
            }
            "audio-inputs" => {
                let c = device_choices(&ins, &lines(w, "devices"), &labels, role, "in");
                self.draw_ports(cx, r, w, &c, layout, false);
            }
            _ => {
                let r = with_title(cx, r, w);
                let o = device_choices(&outs, &lines(w, "outputDevices"), &labels, role, "out");
                let i = device_choices(&ins, &lines(w, "inputDevices"), &labels, role, "in");
                let head = 20.0;
                if layout == "horizontal" && r.w > r.h {
                    // side by side
                    let half = r.w / 2.0 - 4.0;
                    for (k, (title, c)) in [("Outputs", &o), ("Microphones", &i)].into_iter().enumerate() {
                        let x = r.x + k as f32 * (half + 8.0);
                        text_left(cx, title, x, r.y + 8.0, 12.0, half, Weight::Bold, cx.muted());
                        draw_choices(cx, Rect::new(x, r.y + head, half, r.h - head), c, "vertical", &mut self.hits);
                    }
                } else {
                    let top_h = upper_height(r.h, o.len(), i.len(), head);
                    for (title, list, y, h) in [("Outputs", &o, r.y, top_h), ("Microphones", &i, r.y + top_h, r.h - top_h)] {
                        text_left(cx, title, r.x, y + 8.0, 12.0, r.w, Weight::Bold, cx.muted());
                        let cells = choice_cells(Rect::new(r.x, y + head, r.w, h - head), list.len(), layout);
                        draw_cells(cx, &cells, list, layout, &mut self.hits);
                        if cells.len() < list.len() {
                            // beside the heading: the rows keep all the height
                            text_right(cx, &format!("+{} more", list.len() - cells.len()), r.x, y + 8.0, 11.0, r.w, Weight::Regular, cx.muted());
                        }
                    }
                }
            }
        }
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        if self.next.is_some_and(|r| r.contains(pos.x, pos.y)) {
            self.page = (self.page + 1) % self.pages;
            return None;
        }
        self.hits.at(pos.x, pos.y)
    }

    fn on_swipe(&mut self, _cx: &mut TapCtx, _rect: Rect, _pos: Vec2, dir: crate::widgets::SwipeDir) -> Option<Action> {
        if self.pages > 1 {
            let step = if dir == crate::widgets::SwipeDir::Up { 1 } else { self.pages - 1 };
            self.page = (self.page + step) % self.pages;
        }
        None
    }
}

// ------------------------------------------------------------------ profiles

#[derive(Default)]
struct Profiles {
    hits: Hits,
}

impl WidgetImpl for Profiles {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = with_title(cx, cx.inner(rect), w);
        self.hits.clear();
        let names = profile_names(&lines(w, "profiles"));
        if names.is_empty() {
            return note(cx, r, "Add profiles in the widget settings: Name | out=... | in=... | volume=40");
        }
        let items: Vec<Choice> = names
            .iter()
            .enumerate()
            .map(|(i, n)| Choice { label: n.clone(), active: false, action: Action::with_args("audio.profile", json!({ "index": i })) })
            .collect();
        draw_choices(cx, r, &items, "grid", &mut self.hits);
    }

    fn on_tap(&mut self, _cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        self.hits.at(pos.x, pos.y)
    }
}

// ------------------------------------------------------------------ routing and external mixer

struct Routing;
impl WidgetImpl for Routing {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = with_title(cx, cx.inner(rect), w);
        let rows = routes(&lines(w, "routes"));
        if rows.is_empty() {
            return note(cx, r, "Add routes in the widget settings: application | output. Windows applies them in Settings > Sound > App volume");
        }
        let playing: Vec<String> = feed(w, "audio-sessions")
            .map(|(d, _)| arr(d, "sessions").iter().filter_map(|s| s["app"].as_str().map(str::to_string)).collect())
            .unwrap_or_default();
        let cells = choice_cells(Rect::new(r.x, r.y, r.w, r.h - 16.0), rows.len(), "vertical");
        for ((app, out), c) in rows.iter().zip(&cells) {
            rounded_rect(*c, 10.0, cx.track());
            let on = playing.iter().any(|p| same_app(p, app));
            circle(c.x + 14.0, c.y + c.h / 2.0, 5.0, if on { crate::ui::shapes::color([0x3d, 0xd6, 0x68]) } else { cx.muted() });
            text_left(cx, app, c.x + 28.0, c.y + c.h / 2.0, 14.0, c.w * 0.4, Weight::Bold, cx.fg());
            text_right(cx, &format!("> {out}"), c.x + c.w * 0.45, c.y + c.h / 2.0, 13.0, c.w * 0.55 - 10.0, Weight::Regular, cx.muted());
        }
        text_left(cx, "Display only - change routes in Windows sound settings", r.x, r.bottom() - 6.0, 11.0, r.w, Weight::Regular, cx.muted());
    }
}

struct External;
impl WidgetImpl for External {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = with_title(cx, cx.inner(rect), w);
        let Some(d) = data_or_note(cx, r, w, "audio-ext", "external mixer") else { return };
        let vm = d["voicemeeter"] == json!(true);
        let cable = d["vb_cable"] == json!(true);
        let mut y = r.y + 12.0;
        for (name, on) in [("Voicemeeter", vm), ("VB-Audio Cable", cable)] {
            circle(r.x + 8.0, y, 5.0, if on { crate::ui::shapes::color([0x3d, 0xd6, 0x68]) } else { cx.muted() });
            let text = format!("{name}: {}", if on { "yes" } else { "no" });
            // the dot says it too where the words do not fit
            let text = if cx.fonts.width(&text, 9.5, Weight::Bold) > r.w - 20.0 { name.to_string() } else { text };
            let size = cx.fonts.fit_size(&text, 12.0, r.w - 20.0, Weight::Bold);
            text_left(cx, &text, r.x + 20.0, y, size, r.w - 19.0, Weight::Bold, cx.fg());
            y += 24.0;
        }
        let strips = lines(w, "strips");
        for s in strips.iter().take(((r.bottom() - y - 40.0) / 20.0).max(0.0) as usize) {
            text_left(cx, &format!("- {s}"), r.x + 8.0, y, 13.0, r.w - 8.0, Weight::Regular, cx.muted());
            y += 20.0;
        }
        let msg = "Strips cannot be controlled: that needs the Voicemeeter remote API, which is not included.";
        let mut wrapped = cx.fonts.wrap(msg, 11.0, r.w, Weight::Regular);
        let fits = ((r.bottom() - y + 8.0) / 14.0).max(0.0) as usize;
        if fits < wrapped.len() {
            wrapped.truncate(fits);
            if let Some(last) = wrapped.last_mut() {
                last.push_str("...");
            }
        }
        let top = r.bottom() - wrapped.len() as f32 * 14.0;
        for (i, l) in wrapped.iter().enumerate() {
            text_left(cx, l, r.x, top + 7.0 + i as f32 * 14.0, 11.0, r.w, Weight::Regular, cx.muted());
        }
    }
}
