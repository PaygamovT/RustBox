//! Widget group "system" (Computer): full-option `stat`, `gauge`, `chart`, `meters` (they replace the
//! MVP versions of `core.rs`, which registers first), `gpu`, `topprocs`, `processes`, `docker`, `apps`,
//! `batteries`, `computer-time` and `chargecare`.
//!
//! Data: the PC `State` (CPU, RAM, disks, network, ping) plus the agent feeds `sys-x`, `sys-procs`,
//! `sys-docker`, `sys-apps`, `sys-battery`, `sys-ctime` (see `docs/PROTOCOL.md` section 14).
//! The pure models (text, scales, list layouts, hit tests) are unit tested; drawing is thin.

use macroquad::prelude::{Color, Vec2};
use serde_json::Value;

use super::{Action, DrawCtx, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};
use crate::core::format::format_uptime;
use crate::core::layout::Rect;
use crate::ui::shapes::{arc, color, rounded_rect, sparkline, with_alpha};
use crate::ui::text::{Align, Weight};

#[path = "system/apps.rs"]
mod apps;
#[path = "system/docker.rs"]
mod docker;
#[path = "system/load.rs"]
pub mod load;
#[path = "system/metrics.rs"]
mod metrics;
#[path = "system/misc.rs"]
mod misc;
#[path = "system/procs.rs"]
mod procs;
#[path = "system/util.rs"]
mod util;

use metrics::{Metric, Src};
use util::{leveled, series as series_color, small, text_mid, value_unit};

/// Registers every widget of the group.
pub fn register(reg: &mut WidgetRegistry) {
    reg.register("stat", || Box::new(Stat));
    reg.register("gauge", || Box::new(Gauge));
    reg.register("chart", || Box::new(Chart));
    reg.register("meters", || Box::new(Meters::default()));
    reg.register("gpu", || Box::new(GpuCard));
    procs::register(reg);
    docker::register(reg);
    apps::register(reg);
    misc::register(reg);
}

/// Data of the `sys-x` feed (first feed of the widget) when its last sample succeeded.
fn sys_x<'a>(w: &'a WidgetView) -> Option<&'a Value> {
    w.first_feed_data()
}

fn src<'a>(w: &'a WidgetView) -> Src<'a> {
    Src {
        state: w.state,
        x: sys_x(w),
        hist: w.history,
    }
}

// ---------------------------------------------------------------------------------------------
// stat

struct Stat;

/// The metric's own colour (same as its section label), else its chart series colour.
fn metric_rgb(cx: &DrawCtx, m: Metric) -> crate::core::model::Rgb {
    crate::ui::style::label_rgb(m.label()).unwrap_or_else(|| cx.pal.series(m.color()))
}

impl WidgetImpl for Stat {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        if r.w < 8.0 || r.h < 8.0 {
            return;
        }
        let m = metrics::parse_or_cpu(w.opt_str("metric"));
        let s = src(w);
        let rd = metrics::reading(m, &s, true);
        // the number stays neutral until it needs attention; the label and the line carry the colour
        let col = leveled(cx.fg(), metrics::level(m, &rd));
        let details = w.opt_bool("details", false);

        let mut label = m.label().to_string();
        let mut sub = rd.sub.clone();
        let mut sub2 = String::new();
        if m == Metric::Swap {
            if let Some(p) = rd.pct {
                label = format!("SWAP ({p:.0}%)");
            }
        }
        if details && m == Metric::Cpu {
            if let Some(n) = s.x.and_then(|x| x["cpu"]["name"].as_str()).map(metrics::cpu_model).filter(|n| !n.is_empty()) {
                label = format!("CPU · {n}");
                sub = rd.sub.clone().split(" · ").filter(|p| p.contains('°') || p.ends_with(" W")).collect::<Vec<_>>().join(" · ");
            }
        } else if details && m == Metric::Gpu {
            if let Some(g) = s.gpu(0) {
                let name = metrics::short_gpu(g["name"].as_str().unwrap_or(""));
                let name = name.strip_prefix("GeForce ").unwrap_or(&name).to_string();
                if !name.is_empty() {
                    label = format!("GPU · {name}");
                }
                let sensors: Vec<String> = [
                    g["temp"].as_f64().map(|t| format!("{t:.0}°C")),
                    metrics::gpu_power_text(g),
                    metrics::gpu_fan_text(g),
                ]
                .into_iter()
                .flatten()
                .collect();
                if !sensors.is_empty() {
                    sub = sensors.join(" · ");
                    let more: Vec<String> = [
                        metrics::gpu_mem(g).map(|(_, u, t)| format!("{}/{} GB", metrics::gb_text(u), metrics::gb_text(t).trim_end_matches(".0"))),
                        g["clock"].as_f64().map(|c| format!("{c:.0} MHz")),
                    ]
                    .into_iter()
                    .flatten()
                    .collect();
                    sub2 = more.join(" · ");
                }
            }
        }

        let (pts, _) = metrics::series(m, &s, w.opt_f64("netMinKBps", 0.0).max(0.0) * 1000.0);
        if crate::core::i18n::lang() == "ru" {
            if m == Metric::Net { label = "Сеть".into(); sub = sub.replace("Up ", "Отдача ").replace(" ms", " мс").replace("KB/s", "КБ/с").replace("MB/s", "МБ/с").replace("GB/s", "ГБ/с").replace(" B/s", " Б/с"); }
            if m == Metric::Gpu { sub = sub.replace(" memory", ""); }
        }
        let ts = small(r);
        if r.h < 56.0 {
            // one-row tile: label on the left, value on the right
            text_mid(cx, &label, r.x, r.y + r.h / 2.0, ts, r.w * 0.45, 0.0, Weight::Regular, cx.muted());
            let size = (r.h * 0.8).clamp(12.0, 40.0);
            cx.fonts.draw_fit(&format!("{} {}", rd.text, rd.unit), r.right(), r.y + r.h / 2.0 + size * 0.32,
                size, r.w * 0.51, 1.0, Weight::Bold, col);
            return;
        }
        // Reserve the same baseline and a separate plot band for neighbouring metric tiles.
        let lines = if sub2.is_empty() { 1.0 } else { 2.0 };
        let big = ((r.h * 0.69 - ts * (1.0 + lines) - 6.0) / 0.8).clamp(13.0, 50.0);
        let base = r.y + ts + 4.0 + big * 0.81;
        let last = base + (ts + 3.0) * lines;
        let bottom = rect.bottom() - 5.0;
        let inset = (cx.radius * 0.55).clamp(4.0, 12.0);
        if last + 6.0 < bottom && rect.w > inset * 2.0 {
            let plot = Rect::new(rect.x + inset, last + 4.0, rect.w - inset * 2.0, bottom - last - 4.0);
            sparkline(plot, &pts, crate::core::history::HISTORY_LEN, 1.55, with_alpha(metric_rgb(cx, m), 0.96));
        }
        crate::ui::style::section_label(cx.fonts, &cx.pal, &label, r.x, r.y + ts, ts, r.w, 0.0);
        value_unit(cx, &rd.text, &rd.unit, r.x, base, big, r.w, col);
        for (i, line) in [sub, sub2].iter().enumerate().filter(|(_, s)| !s.is_empty()) {
            let y = base + (i + 1) as f32 * (ts + 3.0);
            if y < r.bottom() {
                let mut line = line.as_str();
                while cx.fonts.width(line, 9.0, Weight::Regular) > r.w {
                    let Some((rest, _)) = line.rsplit_once(" · ") else { break };
                    line = rest;
                }
                let size = cx.fonts.fit_size(line, ts, r.w, Weight::Regular).max(9.0);
                cx.fonts.draw_aligned(line, r.x, y, r.w, size, Align::Left, Weight::Regular, cx.muted());
            }
        }
    }

    /// Opens the page with the programs behind the load.
    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, _pos: Vec2) -> Option<Action> {
        if let Some(what) = load::behind(metrics::parse_or_cpu(cx.view.opt_str("metric"))) {
            load::open(cx.view, what, rect);
        }
        None
    }
}

// ---------------------------------------------------------------------------------------------
// gauge

struct Gauge;

impl WidgetImpl for Gauge {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        if r.w < 8.0 || r.h < 8.0 {
            return;
        }
        let m = metrics::parse_or_cpu(w.opt_str("metric"));
        let s = src(w);
        let rd = metrics::reading(m, &s, false);
        let level = metrics::level(m, &rd);
        let col = leveled(color(metric_rgb(cx, m)), level);
        let ts = small(r);
        let label_h = ts + 4.0;
        let sub_h = if rd.sub.is_empty() { 0.0 } else { ts + 4.0 };
        let side = (r.h - label_h - sub_h).min(r.w).max(10.0);
        let thick = (side * 0.13).clamp(4.0, 16.0);
        let radius = side / 2.0 - thick / 2.0;
        let (cx0, cy0) = (r.x + r.w / 2.0, r.y + side / 2.0);
        let (a0, sweep) = (std::f32::consts::PI * 0.75, std::f32::consts::PI * 1.5);
        arc(cx0, cy0, radius, thick, a0, a0 + sweep, cx.track());
        let f = (rd.pct.unwrap_or(0.0) / 100.0).clamp(0.0, 1.0) as f32;
        if f > 0.003 {
            arc(cx0, cy0, radius, thick, a0, a0 + sweep * f, col);
        }
        // value + unit centred in the ring
        let inner = (radius * 1.5).max(10.0);
        let vs = cx.fonts.fit_size(&rd.text, side * 0.3, inner * 0.8, Weight::Bold);
        let vw = cx.fonts.width(&rd.text, vs, Weight::Bold);
        let us = (vs * 0.42).max(9.0);
        let uw = if rd.unit.is_empty() { 0.0 } else { cx.fonts.width(&rd.unit, us, Weight::Regular) + 3.0 };
        let x0 = cx0 - (vw + uw) / 2.0;
        cx.fonts.draw(&rd.text, x0, cy0 + vs * 0.2, vs, Weight::Bold, cx.fg());
        if uw > 0.0 {
            cx.fonts.draw(&rd.unit, x0 + vw + 3.0, cy0 + vs * 0.2, us, Weight::Regular, cx.muted());
        }
        crate::ui::style::section_label(cx.fonts, &cx.pal, m.label(), cx0, r.y + side + ts + 1.0, ts, r.w, 0.5);
        if sub_h > 0.0 {
            cx.fonts.draw_fit(&rd.sub, cx0, r.bottom() - 1.0, ts * 0.95, r.w, 0.5, Weight::Regular, cx.muted());
        }
    }

    /// Opens the page with the programs behind the load.
    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, _pos: Vec2) -> Option<Action> {
        if let Some(what) = load::behind(metrics::parse_or_cpu(cx.view.opt_str("metric"))) {
            load::open(cx.view, what, rect);
        }
        None
    }
}

// ---------------------------------------------------------------------------------------------
// chart

struct Chart;

/// Metrics of the `metrics` option (at least CPU; unknown names dropped, duplicates kept once).
pub fn chart_metrics(w: &WidgetView) -> Vec<Metric> {
    let mut v: Vec<Metric> = Vec::new();
    if let Some(a) = w.options().get("metrics").and_then(Value::as_array) {
        for m in a.iter().filter_map(Value::as_str).filter_map(Metric::parse) {
            if !v.contains(&m) {
                v.push(m);
            }
        }
    }
    if v.is_empty() {
        v.push(Metric::Cpu);
    }
    v
}

impl WidgetImpl for Chart {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        if r.w < 8.0 || r.h < 8.0 {
            return;
        }
        let ms = chart_metrics(w);
        let s = src(w);
        let floor = w.opt_f64("netMinKBps", 0.0).max(0.0) * 1000.0;
        let ts = small(r);
        let single = ms.len() == 1;
        let all_net = ms.iter().all(|m| matches!(m, Metric::Down | Metric::Up | Metric::Net));
        let ru = crate::core::i18n::lang() == "ru";
        let title = if single && ru && ms[0] == Metric::Cpu {
            "Процессор".to_string()
        } else if single && ru && ms[0] == Metric::Gpu {
            "Графика".to_string()
        } else if single {
            ms[0].name().to_string()
        } else if all_net {
            if ru { "Сеть" } else { "Network" }.to_string()
        } else {
            ms.iter().map(|m| m.name()).collect::<Vec<_>>().join(" · ")
        };
        crate::ui::style::section_label(cx.fonts, &cx.pal, &title, r.x, r.y + ts, ts, r.w * 0.6, 0.0);
        // chip on the right: model name (single) or ping (network)
        let chip = if single {
            match ms[0] {
                Metric::Cpu => s.x.and_then(|x| x["cpu"]["name"].as_str()).map(metrics::cpu_model).unwrap_or_default(),
                Metric::Gpu | Metric::Vram | Metric::GpuTemp | Metric::HotSpot | Metric::GpuPower | Metric::GpuClock => s
                    .gpu(0)
                    .and_then(|g| g["name"].as_str())
                    .map(metrics::short_gpu)
                    .unwrap_or_default(),
                _ => String::new(),
            }
        } else if all_net {
            s.state
                .and_then(|st| st.ping.ms)
                .map(|ms| if ru { format!("Пинг {ms:.0} мс") } else { format!("Ping {ms:.0} ms") })
                .unwrap_or_default()
        } else {
            String::new()
        };
        if !chip.is_empty() {
            cx.fonts.draw_fit(&chip, r.right(), r.y + ts, ts, r.w * 0.4, 1.0, Weight::Regular, cx.muted());
        }
        // main readout row
        let mut top = r.y + ts + 6.0;
        if r.h > 70.0 {
            if single {
                let rd = metrics::reading(ms[0], &s, false);
                let big = (r.h * 0.26).clamp(14.0, 40.0);
                let base = top + big * 0.85;
                let col = leveled(cx.fg(), metrics::level(ms[0], &rd));
                let used = value_unit(cx, &rd.text, &rd.unit, r.x, base, big, r.w * 0.6, col);
                if !rd.sub.is_empty() && rd.sub != chip {
                    let sub = if ru { rd.sub.trim_end_matches(" memory") } else { &rd.sub };
                    cx.fonts.draw_fit(sub, r.x + used + 12.0, base, ts, (r.w - used - 12.0).max(10.0), 0.0, Weight::Regular, cx.muted());
                }
                top = base + 8.0;
            } else {
                let mut x = r.x;
                let mut size = (r.h * 0.12).clamp(11.0, 18.0);
                let texts: Vec<String> = ms
                    .iter()
                    .map(|m| {
                        let rd = metrics::reading(*m, &s, false);
                        let prefix = match m {
                            Metric::Down => if ru { "Приём " } else { "Down " }.to_string(),
                            Metric::Up => if ru { "Отдача " } else { "Up " }.to_string(),
                            _ => format!("{} ", m.label()),
                        };
                        format!("{prefix}{} {}", rd.text, rd.unit).trim_end().to_string()
                    })
                    .collect();
                let total = |sz: f32| texts.iter().map(|t| cx.fonts.width(t, sz, Weight::Bold) + sz).sum::<f32>();
                while size > 8.0 && total(size) > r.w + size {
                    size -= 0.5;
                }
                let base = top + size;
                for (m, text) in ms.iter().zip(&texts) {
                    let width = cx.fonts.width(text, size, Weight::Bold);
                    if x + width > r.right() + 1.0 && x > r.x {
                        break;
                    }
                    cx.fonts.draw(text, x, base, size, Weight::Bold, series_color(cx, m.color()));
                    x += width + size;
                }
                top = base + 8.0;
            }
        }
        let plot = Rect::new(r.x, top, r.w, (r.bottom() - top).max(1.0));
        for q in [0.0, 0.25, 0.5, 0.75, 1.0] {
            let y = plot.bottom() - q * plot.h;
            macroquad::prelude::draw_line(plot.x, y, plot.right(), y, 1.0, cx.track());
        }
        // each series is scaled to its own range; the corner text names the first series' scale
        let mut first_scale = None;
        for (i, m) in ms.iter().enumerate() {
            let (pts, sc) = metrics::series(*m, &s, floor);
            if i == 0 {
                first_scale = Some((*m, sc));
            }
            let col = if single { color(metric_rgb(cx, *m)) } else { series_color(cx, m.color()) };
            sparkline(plot, &pts, crate::core::history::HISTORY_LEN, 2.4, col);
        }
        if let Some((m, sc)) = first_scale {
            cx.fonts.draw_fit(&metrics::scale_text(m, sc), plot.right(), plot.y + ts, ts * 0.9, plot.w * 0.4, 1.0, Weight::Regular, cx.muted());
        }
    }

    /// Opens the page with the programs behind the load.
    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, _pos: Vec2) -> Option<Action> {
        if let Some(what) = chart_metrics(cx.view).into_iter().find_map(load::behind) {
            load::open(cx.view, what, rect);
        }
        None
    }
}

// ---------------------------------------------------------------------------------------------
// meters

/// One row of the memory/disk bars.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar {
    pub label: String,
    pub text: String,
    pub pct: f64,
    /// Palette index, `None` = neutral grey.
    pub color: Option<usize>,
}

/// Rows of the `meters` widget: RAM, SWAP, GPU memory (GPU `gpu_idx`), then the disks.
pub fn meter_rows(s: &Src, gpu_idx: usize) -> Vec<Bar> {
    let mut rows = Vec::new();
    if let Some(st) = s.state {
        if st.ram.total > 0 {
            let gb = 1024.0 * 1024.0 * 1024.0;
            rows.push(Bar {
                label: "RAM".into(),
                text: format!("{} / {} GB", metrics::r1(st.ram.used as f64 / gb), (st.ram.total as f64 / gb).round()),
                pct: st.ram.used as f64 / st.ram.total as f64 * 100.0,
                color: Some(2),
            });
        }
    }
    let rd = metrics::reading(Metric::Swap, s, false);
    if let Some(p) = rd.pct {
        rows.push(Bar { label: "SWAP".into(), text: format!("{} GB", rd.sub.trim_end_matches(" GB")), pct: p, color: Some(3) });
    }
    if let Some(g) = s.gpu(gpu_idx.min(s.gpu_count().saturating_sub(1))) {
        if let Some((kind, used, total)) = metrics::gpu_mem(g) {
            let name = metrics::short_gpu(g["name"].as_str().unwrap_or("GPU"));
            let label = format!("{} · {name}", if kind == "VRAM" { "VRAM" } else { "GPU" });
            rows.push(Bar {
                label,
                text: format!("{} / {} GB", metrics::gb_text(used), metrics::gb_text(total).trim_end_matches(".0")),
                pct: used / total * 100.0,
                color: Some(1),
            });
        }
    }
    if let Some(st) = s.state {
        for d in &st.disks {
            rows.push(Bar {
                label: if d.mount == "/" { "DISK".into() } else { d.name.clone() },
                text: format!("{:.0}%", d.percent.clamp(0.0, 100.0)),
                pct: d.percent.clamp(0.0, 100.0),
                color: None,
            });
        }
    }
    rows
}

#[derive(Default)]
struct Meters {
    gpu: usize,
    /// Where the memory of the graphics card was drawn.
    gpu_row: Option<Rect>,
}

impl WidgetImpl for Meters {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        if r.w < 8.0 || r.h < 8.0 {
            return;
        }
        let s = src(w);
        let ts = small(r);
        crate::ui::style::section_label(cx.fonts, &cx.pal, if crate::core::i18n::lang() == "ru" {"Память"} else {"Memory"}, r.x, r.y + ts, ts, r.w * 0.4, 0.0);
        let mut head_right = String::new();
        if let Some(st) = w.state {
            let up = format_uptime(st.uptime_s);
            head_right = if crate::core::i18n::lang() == "ru" {
                format!("В работе {}", up.replace('d', " д").replace('h', " ч").replace('m', " мин").replace('s', " с"))
            } else {
                format!("Up {up}")
            };
        }
        if s.gpu_count() > 1 {
            let g = s.gpu(self.gpu % s.gpu_count()).and_then(|g| g["name"].as_str()).unwrap_or("");
            head_right = format!("{} ›  {head_right}", metrics::short_gpu(g));
        }
        cx.fonts.draw_fit(&head_right, r.right(), r.y + ts, ts, r.w * 0.6, 1.0, Weight::Regular, cx.muted());
        let rows = meter_rows(&s, self.gpu % s.gpu_count().max(1));
        let top = r.y + ts + 8.0;
        let avail = r.bottom() - top;
        if rows.is_empty() || avail < 10.0 {
            return;
        }
        let row_h = (avail / rows.len() as f32).clamp(14.0, 40.0);
        let shown = ((avail / row_h + 0.001).floor() as usize).max(1).min(rows.len());
        let size = (row_h * 0.49).clamp(9.0, 15.0);
        self.gpu_row = None;
        for (i, row) in rows.iter().take(shown).enumerate() {
            let y = top + i as f32 * row_h;
            if row.label.starts_with("GPU") || row.label.starts_with("VRAM") {
                self.gpu_row = Some(Rect::new(rect.x, y, rect.w, row_h));
            }
            let vw = cx.fonts.width(&row.text, size, Weight::Bold).min(r.w * 0.5);
            cx.fonts.draw_aligned(&row.label, r.x, y + row_h * 0.3 + size * 0.35, r.w - vw - 10.0, size, Align::Left, Weight::Regular, cx.muted());
            text_mid(cx, &row.text, r.right(), y + row_h * 0.3, size, r.w * 0.5, 1.0, Weight::Bold, cx.fg());
            let bar = Rect::new(r.x, y + row_h * 0.3 + size * 0.7, r.w, (row_h * 0.16).clamp(3.0, 6.0));
            rounded_rect(bar, bar.h / 2.0, cx.track());
            let col = match row.color {
                Some(_) if row.label == "RAM" => color(crate::ui::style::PURPLE),
                Some(_) if row.label.starts_with("GPU") || row.label == "VRAM" => color(crate::ui::style::GREEN),
                Some(i) => series_color(cx, i),
                None => color([0x94, 0xa3, 0xb8]),
            };
            let f = (row.pct / 100.0).clamp(0.0, 1.0) as f32;
            if f > 0.0 {
                rounded_rect(Rect::new(bar.x, bar.y, (bar.w * f).max(bar.h), bar.h), bar.h / 2.0, leveled(col, if row.pct >= 95.0 { 2 } else { 0 }));
            }
        }
    }

    /// Opens the page with the programs that take the memory. On a computer with two graphics
    /// cards a tap on their line shows the other one.
    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        let n = cx.view.first_feed_data().and_then(|x| x["gpus"].as_array()).map_or(0, Vec::len);
        if n > 1 && self.gpu_row.is_some_and(|r| r.contains(pos.x, pos.y)) {
            self.gpu = (self.gpu + 1) % n;
        } else {
            load::open(cx.view, procs::Sort::Mem, rect);
        }
        None
    }
}

// ---------------------------------------------------------------------------------------------
// gpu details

struct GpuCard;

/// Meter rows of the GPU card, in the order of the original: memory, shared, power, temperature.
pub fn gpu_rows(g: &Value) -> Vec<Bar> {
    let mut rows = Vec::new();
    let gb = |b: f64| metrics::gb_text(b);
    let mem = metrics::gpu_mem(g);
    if let Some((kind, u, t)) = mem {
        rows.push(Bar {
            label: if kind == "VRAM" { "VRAM".into() } else { "GPU memory".into() },
            text: format!("{} / {} GB", gb(u), gb(t).trim_end_matches(".0")),
            pct: u / t * 100.0,
            color: Some(1),
        });
    }
    let integrated = g["integrated"].as_bool().unwrap_or(false);
    if let (false, Some(st), Some(su)) = (integrated, g["shared_total"].as_f64().filter(|t| *t > 0.0), g["shared_used"].as_f64()) {
        rows.push(Bar { label: "Shared memory".into(), text: format!("{} GB", gb(su)), pct: su / st * 100.0, color: None });
    }
    if let Some(p) = g["power"].as_f64() {
        let lim = g["power_limit"].as_f64().filter(|l| *l > 0.0);
        rows.push(Bar {
            label: "Power".into(),
            text: lim.map_or(format!("{p:.0} W"), |l| format!("{p:.0} / {l:.0} W")),
            pct: p / lim.unwrap_or(100.0) * 100.0,
            color: Some(3),
        });
    } else if let Some(p) = g["power_pct"].as_f64() {
        rows.push(Bar { label: "Power".into(), text: format!("{p:.0}% of limit"), pct: p, color: Some(3) });
    }
    let hottest = g["temp"].as_f64().unwrap_or(-1.0).max(g["hot_spot"].as_f64().unwrap_or(-1.0));
    if hottest >= 0.0 {
        let max = g["temp_max"].as_f64().unwrap_or(if g["hot_spot"].is_number() { 110.0 } else { 100.0 });
        rows.push(Bar { label: "Temperature".into(), text: format!("{hottest:.0} / {max:.0}°C"), pct: hottest / max * 100.0, color: Some(1) });
    }
    rows
}

/// Chips under the meters (clocks, fan, driver, source).
pub fn gpu_chips(g: &Value) -> Vec<String> {
    let mut v = Vec::new();
    if let Some(c) = g["clock"].as_f64() {
        v.push(format!("Core {c:.0} MHz"));
    }
    if let Some(c) = g["mem_clock"].as_f64() {
        v.push(format!("Memory {c:.0} MHz"));
    }
    match (g["fan"].as_f64(), g["fan_rpm"].as_f64()) {
        (Some(f), Some(r)) => v.push(format!("Fan {f:.0}% · {r:.0} rpm")),
        (Some(f), None) => v.push(format!("Fan {f:.0}%")),
        (None, Some(r)) => v.push(format!("Fan {r:.0} rpm")),
        _ => {}
    }
    if let Some(d) = g["driver"].as_str() {
        v.push(format!("Driver {d}"));
    }
    v
}

impl WidgetImpl for GpuCard {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let r = cx.inner(rect);
        if r.w < 8.0 || r.h < 8.0 {
            return;
        }
        let idx = (w.opt_str("adapter").and_then(|s| s.parse::<usize>().ok()).unwrap_or_else(|| w.opt_f64("adapter", 0.0) as usize)).min(3);
        let s = src(w);
        let ts = small(r);
        let Some(g) = s.gpu(idx) else {
            crate::ui::style::section_label(cx.fonts, &cx.pal, "GPU", r.x, r.y + ts, ts, r.w, 0.0);
            let msg = if s.x.is_none() { "Waiting…" } else if idx > 0 { "No second GPU" } else { "No GPU data" };
            cx.fonts.draw_fit(msg, r.x + r.w / 2.0, r.y + r.h / 2.0, 15.0, r.w, 0.5, Weight::Regular, cx.muted());
            return;
        };
        let vendor = match g["vendor"].as_str().unwrap_or("") {
            "nvidia" => "NVIDIA",
            "amd" => "AMD",
            "intel" => "Intel",
            "apple" => "Apple",
            _ => "GPU",
        };
        let integrated = g["integrated"].as_bool().unwrap_or(false);
        let head = if integrated { format!("{vendor} · iGPU") } else { vendor.to_string() };
        crate::ui::style::section_label(cx.fonts, &cx.pal, &head, r.x, r.y + ts, ts, r.w * 0.4, 0.0);
        cx.fonts.draw_fit(&metrics::short_gpu(g["name"].as_str().unwrap_or("")), r.right(), r.y + ts, ts, r.w * 0.6, 1.0, Weight::Regular, cx.muted());

        // big load
        let big = (r.h * 0.22).clamp(18.0, 52.0);
        let base = r.y + ts + 8.0 + big * 0.85;
        let util = g["util"].as_f64();
        let level = util.map_or(0, |u| if u >= 95.0 { 2 } else if u >= 85.0 { 1 } else { 0 });
        let col = leveled(series_color(cx, 1), level);
        let shown = util.map_or("—".to_string(), |u| format!("{u:.0}"));
        let used = value_unit(cx, &shown, "% load", r.x, base, big, r.w * 0.5, col);
        let temps: Vec<String> = [
            g["temp"].as_f64().map(|t| format!("{t:.0}°C")),
            g["hot_spot"].as_f64().map(|t| format!("hot spot {t:.0}°")),
            g["mem_temp"].as_f64().map(|t| format!("memory {t:.0}°")),
        ]
        .into_iter()
        .flatten()
        .collect();
        if !temps.is_empty() {
            cx.fonts.draw_fit(&temps.join(" · "), r.right(), base, ts * 1.1, (r.w - used - 10.0).max(20.0), 1.0, Weight::Bold, cx.fg());
        }
        let mut y = base + 10.0;
        let chips = gpu_chips(g);
        let chips_h = if chips.is_empty() || r.h < 130.0 { 0.0 } else { ts + 10.0 };
        let rows = gpu_rows(g);
        let avail = r.bottom() - chips_h - y;
        let row_h = 30.0f32.min(avail / rows.len().max(1) as f32).max(18.0);
        let fit = ((avail / row_h).floor() as usize).min(rows.len());
        for (i, row) in rows.iter().take(fit.max(if avail >= 16.0 { 1 } else { 0 })).enumerate() {
            let ry = y + i as f32 * row_h;
            let size = (row_h * 0.4).clamp(9.0, 14.0);
            let vw = cx.fonts.width(&row.text, size, Weight::Bold).min(r.w * 0.5);
            cx.fonts.draw_aligned(&row.label, r.x, ry + row_h * 0.3 + size * 0.35, r.w - vw - 10.0, size, Align::Left, Weight::Regular, cx.muted());
            text_mid(cx, &row.text, r.right(), ry + row_h * 0.3, size, r.w * 0.5, 1.0, Weight::Bold, cx.fg());
            let bar = Rect::new(r.x, ry + row_h * 0.3 + size * 0.7, r.w, 5.0);
            rounded_rect(bar, 2.5, cx.track());
            let f = (row.pct / 100.0).clamp(0.0, 1.0) as f32;
            let c: Color = match row.color {
                Some(_) if row.label == "RAM" => color(crate::ui::style::PURPLE),
                Some(_) if row.label.starts_with("GPU") || row.label == "VRAM" => color(crate::ui::style::GREEN),
                Some(i) => series_color(cx, i),
                None => color([0x64, 0x74, 0x8b]),
            };
            if f > 0.0 {
                rounded_rect(Rect::new(bar.x, bar.y, (bar.w * f).max(5.0), 5.0), 2.5, c);
            }
        }
        y = r.bottom();
        if chips_h > 0.0 {
            // chips as a single muted line, as many as fit
            let mut x = r.x;
            let size = ts * 0.95;
            for c in &chips {
                let cw = cx.fonts.width(c, size, Weight::Regular) + 12.0;
                if x + cw > r.right() {
                    break;
                }
                rounded_rect(Rect::new(x, y - chips_h + 3.0, cw, chips_h - 4.0), (chips_h - 4.0) / 2.0, cx.track());
                cx.fonts.draw(c, x + 6.0, y - 5.0 - (chips_h - 4.0 - size) / 2.0 + 1.0, size, Weight::Regular, cx.fg());
                x += cw + 5.0;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::Histories;
    use serde_json::json;

    #[test]
    fn meter_rows_cover_ram_swap_gpu_disks() {
        let st = rustbox_protocol::State {
            ram: rustbox_protocol::Ram { used: 8 << 30, total: 16 << 30, percent: 50.0 },
            disks: vec![rustbox_protocol::Disk { name: "C:".into(), mount: "C:\\".into(), percent: 40.0, ..Default::default() }],
            ..Default::default()
        };
        let x = json!({"swap": {"used": 1u64 << 30, "total": 2u64 << 30},
            "gpus": [{"name": "NVIDIA RTX", "integrated": false, "vram_used": 1u64 << 30, "vram_total": 8u64 << 30},
                     {"name": "AMD Radeon(TM) Graphics", "integrated": true, "vram_used": 0u64, "vram_total": 512u64 << 20, "shared_used": 0u64, "shared_total": 4u64 << 30}]});
        let h = Histories::default();
        let s = Src { state: Some(&st), x: Some(&x), hist: &h };
        let rows = meter_rows(&s, 0);
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["RAM", "SWAP", "VRAM · RTX", "C:"]);
        assert_eq!(rows[0].text, "8.0 / 16 GB");
        assert_eq!(rows[1].pct, 50.0);
        let second = meter_rows(&s, 1);
        assert_eq!(second[2].label, "GPU · Radeon Graphics");
        let none = Src { state: None, x: None, hist: &h };
        assert!(meter_rows(&none, 0).is_empty());
    }

    #[test]
    fn gpu_card_rows_and_chips() {
        let g = json!({"name": "RTX", "vendor": "nvidia", "integrated": false, "util": 12.0,
            "vram_used": 2u64 << 30, "vram_total": 8u64 << 30, "shared_used": 1u64 << 30, "shared_total": 16u64 << 30,
            "temp": 60.0, "hot_spot": 72.0, "power": 100.0, "power_limit": 200.0, "clock": 1500.0, "mem_clock": 7000.0,
            "fan": 40.0, "fan_rpm": 1200.0, "driver": "551.1", "source": "nvidia-smi"});
        let rows = gpu_rows(&g);
        let labels: Vec<&str> = rows.iter().map(|r| r.label.as_str()).collect();
        assert_eq!(labels, ["VRAM", "Shared memory", "Power", "Temperature"]);
        assert_eq!(rows[2].text, "100 / 200 W");
        assert_eq!(rows[3].text, "72 / 110°C");
        assert_eq!(gpu_chips(&g), ["Core 1500 MHz", "Memory 7000 MHz", "Fan 40% · 1200 rpm", "Driver 551.1"]);
        assert!(gpu_rows(&json!({"name": "x"})).is_empty());
    }

    #[test]
    fn registers_all_group_widgets() {
        let r = WidgetRegistry::with_all();
        for k in ["stat", "gauge", "chart", "meters", "gpu", "topprocs", "processes", "docker", "apps", "batteries", "computer-time", "chargecare"] {
            assert!(r.contains(k), "{k}");
        }
    }
}
