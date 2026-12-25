//! `docker`: containers from the `sys-docker` feed; tap one to open its start / stop / restart buttons
//! (only when the widget option `control` is on; the agent checks it again).

use macroquad::prelude::Vec2;
use serde_json::{json, Value};

use super::util::{leveled, paging, pill, text_mid, OK};
use crate::core::layout::Rect;
use crate::ui::shapes::{circle, color};
use crate::ui::text::Weight;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("docker", || Box::new(DockerWidget::default()));
}

#[derive(Debug, Clone, PartialEq)]
pub struct Container {
    pub id: String,
    pub name: String,
    pub image: String,
    pub project: String,
    pub state: String,
    pub health: String,
    pub status: String,
    pub cpu: Option<f64>,
    pub mem: String,
}

pub fn parse(data: &Value) -> Vec<Container> {
    data["containers"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|c| {
                    let s = |k: &str| c[k].as_str().unwrap_or("").to_string();
                    Container {
                        id: s("id"),
                        name: s("name"),
                        image: s("image"),
                        project: s("project"),
                        state: s("state"),
                        health: s("health"),
                        status: s("status"),
                        cpu: c["cpu"].as_f64(),
                        mem: s("mem"),
                    }
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Containers matching the filter (name or Compose project, case-insensitive) and the stopped switch.
pub fn visible<'a>(all: &'a [Container], filter: &str, stopped: bool) -> (Vec<&'a Container>, usize) {
    let f = filter.trim().to_lowercase();
    let matched: Vec<&Container> = all
        .iter()
        .filter(|c| f.is_empty() || c.name.to_lowercase().contains(&f) || c.project.to_lowercase().contains(&f))
        .collect();
    let n = matched.len();
    (matched.into_iter().filter(|c| stopped || c.state == "running").collect(), n)
}

/// Status class for the dot: `ok`, `warn`, `bad` or `off`.
pub fn tone(c: &Container) -> &'static str {
    if c.health == "unhealthy" {
        "bad"
    } else if c.state == "running" {
        if c.health == "starting" {
            "warn"
        } else {
            "ok"
        }
    } else if c.state == "restarting" || c.state == "paused" {
        "warn"
    } else {
        "off"
    }
}

/// Right-hand text of a row.
pub fn stat_text(c: &Container) -> String {
    if c.state == "running" {
        match c.cpu {
            Some(cpu) if !c.mem.is_empty() => format!("{cpu:.1}% · {}", c.mem),
            Some(cpu) => format!("{cpu:.1}%"),
            None => c.status.clone(),
        }
    } else {
        c.status.trim_end_matches(" ago").to_string()
    }
}

/// Operations offered for a container.
pub fn ops(c: &Container) -> &'static [(&'static str, &'static str)] {
    if c.state == "running" {
        &[("restart", "Restart"), ("stop", "Stop")]
    } else {
        &[("start", "Start")]
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Hit {
    Row(String),
    Op(String, &'static str),
    Page,
}

#[derive(Default)]
struct DockerWidget {
    open: Option<String>,
    page: usize,
    hits: Vec<(Rect, Hit)>,
}

impl WidgetImpl for DockerWidget {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let r = cx.inner(rect);
        if r.w < 8.0 || r.h < 8.0 {
            return;
        }
        let ts = (r.h * 0.07).clamp(11.0, 16.0);
        let data = w.first_feed_data();
        let all = data.map(parse).unwrap_or_default();
        let filter = w.opt_str("filter").unwrap_or("");
        let (items, matched) = visible(&all, filter, w.opt_bool("stopped", true));
        let running = items.iter().filter(|c| c.state == "running").count();
        let title = w.opt_str("title").filter(|t| !t.is_empty()).unwrap_or("Docker");
        let available = data.is_some_and(|d| d["available"].as_bool().unwrap_or(false));
        let count = if available { format!("{running}/{matched}") } else { String::new() };
        cx.fonts.draw_fit(title, r.x, r.y + ts + 1.0, ts + 1.0, r.w * 0.7, 0.0, Weight::Bold, cx.fg());
        cx.fonts.draw_fit(&count, r.right(), r.y + ts + 1.0, ts, r.w * 0.3, 1.0, Weight::Regular, cx.muted());

        // below the title, which already names the widget
        let below = crate::core::layout::Rect::new(r.x, r.y + 28.0, r.w, (r.h - 28.0).max(16.0));
        let center = |cx: &DrawCtx, msg: &str| crate::ui::empty::draw(cx, below, msg);
        let Some(d) = data else {
            let feed_err = w.first_feed().and_then(|f| f.error.clone());
            center(cx, &feed_err.unwrap_or_else(|| "Loading…".into()));
            return;
        };
        if !available {
            center(cx, d["error"].as_str().unwrap_or("Docker is not running"));
            return;
        }
        if items.is_empty() {
            let msg = if matched > 0 {
                format!("No running containers ({matched} stopped)")
            } else if !filter.is_empty() {
                format!("No containers match \"{filter}\"")
            } else {
                "No containers".to_string()
            };
            center(cx, &msg);
            return;
        }
        let row_h = (r.h * 0.13).clamp(30.0, 44.0);
        let top = r.y + ts + 12.0;
        let btn_h = 30.0;
        let mut y = top;
        let per_page = (((r.bottom() - top) / row_h).floor() as usize).max(1);
        let (a, b, pages) = paging(items.len(), per_page, self.page);
        for c in &items[a..b] {
            if y + row_h > r.bottom() + 1.0 {
                break;
            }
            let mid = y + row_h / 2.0;
            let dot = match tone(c) {
                "ok" => color(OK),
                "warn" => leveled(cx.accent(), 1),
                "bad" => leveled(cx.accent(), 2),
                _ => cx.muted(),
            };
            circle(r.x + 6.0, mid, 5.0, dot);
            let stat = stat_text(c);
            let stat_w = (r.w * 0.38).min(150.0);
            let size = (row_h * 0.36).clamp(11.0, 15.0);
            text_mid(cx, &c.name, r.x + 18.0, mid - row_h * 0.12, size, r.w - 24.0 - stat_w, 0.0, Weight::Regular, cx.fg());
            let sub = format!("{}{}", if c.project.is_empty() { String::new() } else { format!("{} · ", c.project) }, c.image.split('@').next().unwrap_or(""));
            text_mid(cx, &sub, r.x + 18.0, mid + row_h * 0.24, size * 0.78, r.w - 24.0 - stat_w, 0.0, Weight::Regular, cx.muted());
            text_mid(cx, &stat, r.right(), mid, size * 0.9, stat_w, 1.0, Weight::Bold, cx.fg());
            self.hits.push((Rect::new(r.x, y, r.w, row_h), Hit::Row(c.id.clone())));
            y += row_h;
            if self.open.as_deref() == Some(c.id.as_str()) && y + btn_h <= r.bottom() + 1.0 {
                let mut x = r.x + 18.0;
                for (op, label) in ops(c) {
                    let rr = Rect::new(x, y + 2.0, 110.0, btn_h - 4.0);
                    pill(cx, rr, label, if *op == "stop" { color([0xc6, 0x3d, 0x3d]) } else { cx.track() }, cx.fg());
                    self.hits.push((rr, Hit::Op(c.id.clone(), op)));
                    x += 118.0;
                }
                y += btn_h;
            }
        }
        if pages > 1 {
            let pr = Rect::new(r.right() - 64.0, r.bottom() - 22.0, 64.0, 22.0);
            pill(cx, pr, &format!("{}/{} ›", self.page.min(pages - 1) + 1, pages), cx.track(), cx.fg());
            self.hits.push((pr, Hit::Page));
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let hit = self.hits.iter().find(|(r, _)| r.contains(pos.x, pos.y)).map(|(_, h)| h.clone())?;
        match hit {
            Hit::Page => {
                self.page += 1;
                None
            }
            Hit::Row(id) => {
                if !cx.view.opt_bool("control", false) {
                    cx.toast("Turn on \"Allow start / stop\" in the widget settings on the PC");
                } else {
                    self.open = if self.open.as_deref() == Some(id.as_str()) { None } else { Some(id) };
                }
                None
            }
            Hit::Op(id, op) => {
                self.open = None;
                Some(Action::with_args("sys.docker", json!({"id": id, "op": op})))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::{ClockTime, Histories, Palette};
    use rustbox_protocol::{FeedEvent, Theme, Widget};
    use std::collections::HashMap;

    fn data() -> Value {
        json!({"available": true, "containers": [
            {"id": "aaaaaaaaaaaa", "name": "web", "image": "nginx@sha256:x", "project": "shop", "state": "running", "health": "healthy", "status": "Up 2 hours", "cpu": 1.25, "mem": "100 MB"},
            {"id": "bbbbbbbbbbbb", "name": "db", "image": "pg", "project": "shop", "state": "exited", "health": "", "status": "Exited (0) 2 days ago"},
            {"id": "cccccccccccc", "name": "cache", "image": "redis", "project": "", "state": "running", "health": "unhealthy", "status": "Up", "cpu": null, "mem": ""}]})
    }

    #[test]
    fn filtering_tone_and_text() {
        let all = parse(&data());
        assert_eq!(all.len(), 3);
        let (v, matched) = visible(&all, "", true);
        assert_eq!((v.len(), matched), (3, 3));
        let (v, matched) = visible(&all, "", false);
        assert_eq!((v.len(), matched), (2, 3));
        let (v, matched) = visible(&all, "SHOP", true);
        assert_eq!((v.len(), matched), (2, 2));
        let (v, matched) = visible(&all, "zzz", true);
        assert_eq!((v.len(), matched), (0, 0));
        assert_eq!([tone(&all[0]), tone(&all[1]), tone(&all[2])], ["ok", "off", "bad"]);
        assert_eq!(stat_text(&all[0]), "1.2% · 100 MB");
        assert_eq!(stat_text(&all[1]), "Exited (0) 2 days");
        assert_eq!(stat_text(&all[2]), "Up");
        assert_eq!(ops(&all[0]).len(), 2);
        assert_eq!(ops(&all[1])[0].0, "start");
    }

    #[test]
    fn taps_respect_control_option() {
        let run = |opts: Value, open: Option<String>, hits: Vec<(Rect, Hit)>, pos: (f32, f32)| {
            let widget = Widget { id: "w".into(), kind: "docker".into(), options: opts.as_object().cloned().unwrap(), ..Widget::default() };
            let theme = Theme::default();
            let (feeds, hist): (HashMap<String, FeedEvent>, Histories) = (HashMap::new(), Histories::default());
            let view = WidgetView { page: "p", widget: &widget, state: None, feeds: &feeds, data: None, theme: &theme, pal: Palette::from_theme(&theme), history: &hist, now: ClockTime::now(), time: 0.0 };
            let mut cx = TapCtx::new(&view);
            let mut d = DockerWidget { open, page: 0, hits };
            let a = d.on_tap(&mut cx, Rect::default(), Vec2::new(pos.0, pos.1));
            (a, cx.toasts.clone(), d.open)
        };
        let row = vec![(Rect::new(0.0, 0.0, 100.0, 30.0), Hit::Row("aaaaaaaaaaaa".into()))];
        let (a, toasts, open) = run(json!({"control": false}), None, row.clone(), (5.0, 5.0));
        assert!(a.is_none() && open.is_none());
        assert_eq!(toasts.len(), 1);
        let (_, toasts, open) = run(json!({"control": true}), None, row.clone(), (5.0, 5.0));
        assert!(toasts.is_empty());
        assert_eq!(open.as_deref(), Some("aaaaaaaaaaaa"));
        let (_, _, open) = run(json!({"control": true}), Some("aaaaaaaaaaaa".into()), row, (5.0, 5.0));
        assert_eq!(open, None);
        let op = vec![(Rect::new(0.0, 0.0, 100.0, 30.0), Hit::Op("aaaaaaaaaaaa".into(), "stop"))];
        let (a, _, open) = run(json!({"control": true}), Some("aaaaaaaaaaaa".into()), op, (5.0, 5.0));
        let a = a.unwrap();
        assert_eq!((a.name.as_str(), a.args), ("sys.docker", json!({"id": "aaaaaaaaaaaa", "op": "stop"})));
        assert_eq!(open, None);
    }
}
