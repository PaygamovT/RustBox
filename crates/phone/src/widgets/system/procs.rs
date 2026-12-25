//! `topprocs` and `processes`: the heaviest apps from the `sys-procs` feed; tap one for its
//! instances; the `processes` widget can end one instance or all of them (second tap confirms).

use macroquad::prelude::Vec2;
use serde_json::{json, Value};

use super::util::{paging, pill, series, text_mid, ERR};
use crate::core::layout::Rect;
use crate::ui::shapes::{color, rounded_rect};
use crate::ui::text::Weight;
use crate::widgets::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("topprocs", || Box::new(ProcList::new(false)));
    reg.register("processes", || Box::new(ProcList::new(true)));
}

#[derive(Debug, Clone, PartialEq)]
pub struct Inst {
    pub pid: u64,
    pub start: u64,
    pub cpu: f64,
    pub mem_mb: f64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    pub title: String,
    pub cpu: f64,
    pub mem_mb: f64,
    pub count: u64,
    pub locked: bool,
    pub inst: Vec<Inst>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    Cpu,
    Mem,
}

pub fn parse_groups(data: &Value) -> Vec<Group> {
    data["groups"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|g| Group {
                    name: g["name"].as_str().unwrap_or("").to_string(),
                    title: g["title"].as_str().unwrap_or("").to_string(),
                    cpu: g["cpu"].as_f64().unwrap_or(0.0),
                    mem_mb: g["mem_mb"].as_f64().unwrap_or(0.0),
                    count: g["count"].as_u64().unwrap_or(1),
                    locked: g["locked"].as_bool().unwrap_or(false),
                    inst: g["inst"]
                        .as_array()
                        .map(|i| {
                            i.iter()
                                .map(|i| Inst {
                                    pid: i["pid"].as_u64().unwrap_or(0),
                                    start: i["start"].as_u64().unwrap_or(0),
                                    cpu: i["cpu"].as_f64().unwrap_or(0.0),
                                    mem_mb: i["mem_mb"].as_f64().unwrap_or(0.0),
                                })
                                .collect()
                        })
                        .unwrap_or_default(),
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn sorted(groups: &[Group], sort: Sort) -> Vec<&Group> {
    let mut v: Vec<&Group> = groups.iter().collect();
    match sort {
        Sort::Cpu => v.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.mem_mb.total_cmp(&a.mem_mb))),
        Sort::Mem => v.sort_by(|a, b| b.mem_mb.total_cmp(&a.mem_mb)),
    }
    v
}

pub fn fmt_mem(mb: f64) -> String {
    if mb >= 1024.0 {
        format!("{:.1} GB", mb / 1024.0)
    } else {
        format!("{mb:.0} MB")
    }
}

pub fn group_title(g: &Group) -> String {
    if g.count > 1 {
        format!("{} ×{}", g.title, g.count)
    } else {
        g.title.clone()
    }
}

/// What a tap can hit.
#[derive(Debug, Clone, PartialEq)]
pub enum Hit {
    Group(String),
    Sort(Sort),
    Back,
    End { pid: u64, start: u64 },
    EndAll { pid: u64, start: u64 },
    Page,
}

/// Rectangles of the list view (`topprocs`: one column, `processes`: 1-2 columns) for `n` groups.
pub fn grid(r: Rect, head_h: f32, row_h: f32, n: usize, wide: bool) -> (Vec<Rect>, usize) {
    let cols = if wide { 2 } else { 1 };
    let rows = (((r.h - head_h) / row_h).floor() as usize).max(1);
    let cell_w = (r.w - (cols as f32 - 1.0) * 10.0) / cols as f32;
    let cap = rows * cols;
    let rects = (0..n.min(cap))
        .map(|i| {
            let (col, row) = (i / rows, i % rows);
            Rect::new(r.x + col as f32 * (cell_w + 10.0), r.y + head_h + row as f32 * row_h, cell_w, row_h)
        })
        .collect();
    (rects, cap)
}

struct ProcList {
    kill: bool,
    sort: Option<Sort>,
    detail: Option<String>,
    /// `(armed target, time)`: the second tap on the same target within 4 s sends the action.
    armed: Option<(Hit, f64)>,
    page: usize,
    hits: Vec<(Rect, Hit)>,
}

impl ProcList {
    fn new(kill: bool) -> Self {
        ProcList { kill, sort: None, detail: None, armed: None, page: 0, hits: Vec::new() }
    }

    fn sort_of(&self, w: &WidgetView) -> Sort {
        self.sort.unwrap_or(if !self.kill && w.opt_str("sort") == Some("mem") { Sort::Mem } else { Sort::Cpu })
    }

    fn can_kill(&self, w: &WidgetView) -> bool {
        self.kill && w.opt_bool("allowKill", true)
    }
}

impl WidgetImpl for ProcList {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        self.hits.clear();
        let r = cx.inner(rect);
        if r.w < 8.0 || r.h < 8.0 {
            return;
        }
        let ts = (r.h * 0.08).clamp(10.0, 15.0);
        let data = w.first_feed_data();
        let groups = data.map(parse_groups).unwrap_or_default();
        let sort = self.sort_of(w);
        let total = data.and_then(|d| d["total"].as_u64()).unwrap_or(0);
        let gcount = data.and_then(|d| d["group_count"].as_u64()).unwrap_or(groups.len() as u64);

        // header
        let title = if self.kill {
            "Processes".to_string()
        } else if sort == Sort::Mem {
            match w.state {
                Some(st) if st.ram.total > 0 => format!(
                    "Top memory ({:.0}% · {:.0}/{:.0} GB)",
                    st.ram.used as f64 / st.ram.total as f64 * 100.0,
                    st.ram.used as f64 / 1073741824.0,
                    st.ram.total as f64 / 1073741824.0
                ),
                _ => "Top memory".into(),
            }
        } else {
            match w.state {
                Some(st) => format!("Top CPU ({:.0}%)", st.cpu.total),
                None => "Top CPU".into(),
            }
        };
        let head_h = ts + 12.0;

        if let Some(name) = self.detail.clone() {
            let Some(g) = groups.iter().find(|g| g.name == name) else {
                self.detail = None;
                return;
            };
            self.draw_detail(cx, r, ts, g, w);
            return;
        }

        if self.kill {
            // header: title, summary, CPU / RAM switch
            cx.fonts.draw_fit(&title, r.x, r.y + ts + 2.0, ts + 1.0, r.w * 0.3, 0.0, Weight::Bold, cx.fg());
            let seg_w = 44.0;
            let seg_h = ts + 8.0;
            for (i, (label, s)) in [("CPU", Sort::Cpu), ("RAM", Sort::Mem)].into_iter().enumerate() {
                let rr = Rect::new(r.right() - 2.0 * seg_w - 4.0 + i as f32 * (seg_w + 4.0), r.y, seg_w, seg_h);
                let on = s == sort;
                pill(cx, rr, label, if on { cx.accent() } else { cx.track() }, if on { color(cx.pal.bg) } else { cx.muted() });
                self.hits.push((rr, Hit::Sort(s)));
            }
            let load = match (sort, w.state) {
                (Sort::Cpu, Some(st)) => format!("Total CPU {:.0}% · ", st.cpu.total),
                (Sort::Mem, Some(st)) if st.ram.total > 0 => format!("Total RAM {:.0}% · ", st.ram.used as f64 / st.ram.total as f64 * 100.0),
                _ => String::new(),
            };
            let sum = format!("{load}{total} processes · {gcount} apps");
            // between the title and the switch; left out where it would be unreadably small
            let right = r.right() - 2.0 * seg_w - 14.0;
            let free = right - r.x - cx.fonts.width(&title, ts + 1.0, Weight::Bold).min(r.w * 0.3) - 12.0;
            if cx.fonts.width(&sum, ts, Weight::Regular) * 0.8 <= free {
                cx.fonts.draw_fit(&sum, right, r.y + ts + 2.0, ts, free, 1.0, Weight::Regular, cx.muted());
            }
        } else {
            cx.fonts.draw_fit(&title, r.x, r.y + ts + 2.0, ts + 1.0, r.w, 0.0, Weight::Bold, cx.fg());
            self.hits.push((Rect::new(r.x, r.y, r.w, head_h), Hit::Sort(if sort == Sort::Cpu { Sort::Mem } else { Sort::Cpu })));
        }

        if groups.is_empty() {
            let msg = if data.is_some() { "No processes" } else { "Measuring…" };
            cx.fonts.draw_fit(msg, r.x + r.w / 2.0, r.y + r.h / 2.0, 14.0, r.w, 0.5, Weight::Regular, cx.muted());
            return;
        }
        let row_h = if self.kill { 40.0 } else { (ts * 2.0).max(24.0) };
        let list = sorted(&groups, sort);
        let (rects, _cap) = grid(r, head_h + 6.0, row_h, list.len(), self.kill && r.w > 460.0);
        let max = list.iter().take(rects.len()).map(|g| if sort == Sort::Cpu { g.cpu } else { g.mem_mb }).fold(0.1, f64::max);
        for (g, rr) in list.iter().zip(&rects) {
            let (main, other) = if sort == Sort::Cpu {
                (format!("{:.1}%", g.cpu), fmt_mem(g.mem_mb))
            } else {
                (fmt_mem(g.mem_mb), format!("{:.1}%", g.cpu))
            };
            let mid = rr.y + rr.h / 2.0;
            let size = (rr.h * 0.38).clamp(10.0, 16.0);
            let num_w = (rr.w * 0.26).min(90.0);
            if self.kill {
                // bar under the name
                let name_w = rr.w - num_w - 10.0;
                text_mid(cx, &group_title(g), rr.x, mid - rr.h * 0.12, size, name_w - if g.locked { 16.0 } else { 0.0 }, 0.0, Weight::Regular, cx.fg());
                if g.locked {
                    cx.fonts.draw_fit("lock", rr.x + name_w, mid - rr.h * 0.12 + size * 0.35, size * 0.7, 30.0, 1.0, Weight::Regular, cx.muted());
                }
                let bar = Rect::new(rr.x, mid + rr.h * 0.18, name_w, 4.0);
                rounded_rect(bar, 2.0, cx.track());
                let v = if sort == Sort::Cpu { g.cpu } else { g.mem_mb };
                rounded_rect(Rect::new(bar.x, bar.y, (bar.w * (v / max) as f32).max(4.0), 4.0), 2.0, series(cx, 3));
                text_mid(cx, &main, rr.right(), mid - rr.h * 0.1, size, num_w, 1.0, Weight::Bold, cx.fg());
                text_mid(cx, &other, rr.right(), mid + rr.h * 0.22, size * 0.8, num_w, 1.0, Weight::Regular, cx.muted());
            } else {
                text_mid(cx, &group_title(g), rr.x, mid, size, rr.w - num_w - 8.0, 0.0, Weight::Regular, cx.fg());
                text_mid(cx, &main, rr.right(), mid, size, num_w, 1.0, Weight::Bold, series(cx, 3));
            }
            self.hits.push((*rr, Hit::Group(g.name.clone())));
        }
    }

    fn on_tap(&mut self, cx: &mut TapCtx, _rect: Rect, pos: Vec2) -> Option<Action> {
        let hit = self.hits.iter().find(|(r, _)| r.contains(pos.x, pos.y)).map(|(_, h)| h.clone())?;
        let now = cx.view.time;
        let armed = self.armed.take().filter(|(h, t)| *h == hit && now - *t < 4.0);
        match hit {
            Hit::Group(name) => {
                self.detail = Some(name);
                None
            }
            Hit::Sort(s) => {
                self.sort = Some(s);
                None
            }
            Hit::Back => {
                self.detail = None;
                None
            }
            Hit::Page => {
                self.page += 1;
                None
            }
            Hit::End { pid, start } | Hit::EndAll { pid, start } if self.can_kill(cx.view) => {
                let all = matches!(hit, Hit::EndAll { .. });
                if armed.is_none() {
                    self.armed = Some((hit, now));
                    cx.toast("Tap again to end it");
                    return None;
                }
                Some(Action::with_args("sys.kill", json!({"pid": pid, "start": start, "all": all})))
            }
            Hit::End { .. } | Hit::EndAll { .. } => {
                cx.toast("Ending processes is switched off for this widget");
                None
            }
        }
    }
}

impl ProcList {
    fn draw_detail(&mut self, cx: &mut DrawCtx, r: Rect, ts: f32, g: &Group, w: &WidgetView) {
        let back = Rect::new(r.x, r.y, r.w, ts + 12.0);
        cx.fonts.draw_fit(&format!("‹  {}", group_title(g)), r.x, r.y + ts + 2.0, ts + 2.0, r.w * 0.6, 0.0, Weight::Bold, cx.fg());
        cx.fonts.draw_fit(&format!("{:.1}% · {}", g.cpu, fmt_mem(g.mem_mb)), r.right(), r.y + ts + 2.0, ts, r.w * 0.4, 1.0, Weight::Regular, cx.muted());
        self.hits.push((back, Hit::Back));
        let can_kill = self.can_kill(w);
        let row_h = 32.0;
        let mut y = r.y + ts + 16.0;
        if can_kill && !g.locked && g.count > 1 {
            if let Some(first) = g.inst.first() {
                let hit = Hit::EndAll { pid: first.pid, start: first.start };
                let rr = Rect::new(r.x, y, r.w.min(260.0), 28.0);
                let armed = self.armed.as_ref().is_some_and(|(h, t)| *h == hit && w.time - *t < 4.0);
                pill(cx, rr, &if armed { format!("Tap again: end all {}", g.count) } else { format!("End all ({})", g.count) }, color(ERR), color([255, 255, 255]));
                self.hits.push((rr, hit));
                y += 34.0;
            }
        }
        let per_page = (((r.bottom() - y) / row_h).floor() as usize).max(1);
        let (a, b, pages) = paging(g.inst.len(), per_page, self.page);
        for inst in &g.inst[a..b] {
            let mid = y + row_h / 2.0;
            let size = 13.0;
            text_mid(cx, &format!("PID {}", inst.pid), r.x, mid, size, r.w * 0.3, 0.0, Weight::Regular, cx.fg());
            text_mid(cx, &format!("{:.1}% · {}", inst.cpu, fmt_mem(inst.mem_mb)), r.x + r.w * 0.34, mid, size, r.w * 0.3, 0.0, Weight::Regular, cx.muted());
            if can_kill && !g.locked {
                let hit = Hit::End { pid: inst.pid, start: inst.start };
                let armed = self.armed.as_ref().is_some_and(|(h, t)| *h == hit && w.time - *t < 4.0);
                let rr = Rect::new(r.right() - 110.0, y + 2.0, 110.0, row_h - 4.0);
                pill(cx, rr, if armed { "Tap again" } else { "End task" }, if armed { color(ERR) } else { cx.track() }, if armed { color([255, 255, 255]) } else { cx.fg() });
                self.hits.push((rr, hit));
            }
            y += row_h;
        }
        if pages > 1 {
            let rr = Rect::new(r.right() - 90.0, r.bottom() - 22.0, 90.0, 22.0);
            pill(cx, rr, &format!("{}/{} ›", self.page.min(pages - 1) + 1, pages), cx.track(), cx.fg());
            self.hits.push((rr, Hit::Page));
        }
        if g.locked {
            cx.fonts.draw_fit("Protected system process", r.x, r.bottom() - 4.0, ts, r.w * 0.6, 0.0, Weight::Regular, cx.muted());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::{ClockTime, Histories, Palette};
    use rustbox_protocol::{FeedEvent, Theme, Widget};
    use std::collections::HashMap;

    fn feed() -> Value {
        json!({"total": 300, "group_count": 3, "groups": [
            {"name": "chrome", "title": "Chrome", "cpu": 12.5, "mem_mb": 1500.0, "count": 2, "locked": false,
             "inst": [{"pid": 10, "start": 111, "cpu": 10.0, "mem_mb": 900.0}, {"pid": 11, "start": 112, "cpu": 2.5, "mem_mb": 600.0}]},
            {"name": "code", "title": "Code", "cpu": 3.0, "mem_mb": 800.0, "count": 1, "locked": false,
             "inst": [{"pid": 12, "start": 113, "cpu": 3.0, "mem_mb": 800.0}]},
            {"name": "svchost", "title": "Svchost", "cpu": 30.0, "mem_mb": 100.0, "count": 1, "locked": true,
             "inst": [{"pid": 4, "start": 1, "cpu": 30.0, "mem_mb": 100.0}]}]})
    }

    #[test]
    fn parsing_sorting_formatting() {
        let g = parse_groups(&feed());
        assert_eq!(g.len(), 3);
        assert_eq!(sorted(&g, Sort::Cpu)[0].name, "svchost");
        assert_eq!(sorted(&g, Sort::Mem)[0].name, "chrome");
        assert_eq!(group_title(&g[0]), "Chrome ×2");
        assert_eq!(group_title(&g[1]), "Code");
        assert_eq!(fmt_mem(1536.0), "1.5 GB");
        assert_eq!(fmt_mem(300.4), "300 MB");
        assert!(parse_groups(&json!({})).is_empty());
    }

    #[test]
    fn grid_columns_and_capacity() {
        let r = Rect::new(0.0, 0.0, 800.0, 300.0);
        let (rects, cap) = grid(r, 40.0, 40.0, 100, true);
        assert_eq!(cap, 12); // 6 rows x 2 columns
        assert_eq!(rects.len(), 12);
        assert!(rects[6].x > 300.0 && rects[6].y == rects[0].y);
        let (one, cap1) = grid(Rect::new(0.0, 0.0, 300.0, 120.0), 30.0, 30.0, 2, false);
        assert_eq!((one.len(), cap1), (2, 3));
    }

    /// Runs taps against a hand-built hit list (drawing needs a GL context).
    fn tap(list: &mut ProcList, w: &Widget, pos: (f32, f32), time: f64) -> Option<Action> {
        let theme = Theme::default();
        let (feeds, hist): (HashMap<String, FeedEvent>, Histories) = (HashMap::new(), Histories::default());
        let view = WidgetView {
            page: "p",
            widget: w,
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
        list.on_tap(&mut cx, Rect::default(), Vec2::new(pos.0, pos.1))
    }

    fn widget(kind: &str, opts: Value) -> Widget {
        Widget { id: "w".into(), kind: kind.into(), options: opts.as_object().cloned().unwrap_or_default(), ..Widget::default() }
    }

    #[test]
    fn two_taps_to_end_and_only_when_allowed() {
        let w = widget("processes", json!({}));
        let mut l = ProcList::new(true);
        l.hits = vec![(Rect::new(0.0, 0.0, 50.0, 20.0), Hit::End { pid: 10, start: 111 }), (Rect::new(0.0, 30.0, 50.0, 20.0), Hit::EndAll { pid: 10, start: 111 })];
        assert_eq!(tap(&mut l, &w, (5.0, 5.0), 1.0), None); // arms
        assert_eq!(tap(&mut l, &w, (5.0, 5.0), 9.0), None); // too late: arms again
        let a = tap(&mut l, &w, (5.0, 5.0), 10.0).unwrap();
        assert_eq!(a.name, "sys.kill");
        assert_eq!(a.args, json!({"pid": 10, "start": 111, "all": false}));
        // a different target disarms
        assert_eq!(tap(&mut l, &w, (5.0, 35.0), 11.0), None);
        let all = tap(&mut l, &w, (5.0, 35.0), 12.0).unwrap();
        assert_eq!(all.args["all"], true);
        // switched off in the options: never an action
        let off = widget("processes", json!({"allowKill": false}));
        assert_eq!(tap(&mut l, &off, (5.0, 5.0), 20.0), None);
        assert_eq!(tap(&mut l, &off, (5.0, 5.0), 21.0), None);
        // topprocs cannot kill at all
        let mut top = ProcList::new(false);
        top.hits = vec![(Rect::new(0.0, 0.0, 50.0, 20.0), Hit::End { pid: 1, start: 1 })];
        let t = widget("topprocs", json!({}));
        assert_eq!(tap(&mut top, &t, (5.0, 5.0), 1.0), None);
        assert_eq!(tap(&mut top, &t, (5.0, 5.0), 2.0), None);
    }

    #[test]
    fn navigation_taps() {
        let w = widget("processes", json!({}));
        let mut l = ProcList::new(true);
        l.hits = vec![
            (Rect::new(0.0, 0.0, 50.0, 20.0), Hit::Group("chrome".into())),
            (Rect::new(0.0, 30.0, 50.0, 20.0), Hit::Sort(Sort::Mem)),
            (Rect::new(0.0, 60.0, 50.0, 20.0), Hit::Back),
        ];
        assert_eq!(tap(&mut l, &w, (5.0, 5.0), 0.0), None);
        assert_eq!(l.detail.as_deref(), Some("chrome"));
        tap(&mut l, &w, (5.0, 65.0), 0.0);
        assert_eq!(l.detail, None);
        tap(&mut l, &w, (5.0, 35.0), 0.0);
        assert_eq!(l.sort, Some(Sort::Mem));
        assert_eq!(tap(&mut l, &w, (500.0, 500.0), 0.0), None);
    }
}
