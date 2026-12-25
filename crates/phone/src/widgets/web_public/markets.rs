//! `stocks`, `crypto` and `exchange`: price rows with a trend line (stocks also as chart tiles).

use macroquad::prelude::{Color, Vec2};
use serde_json::Value;

use super::util::{
    change_color, draw_feed_state, feed_of, fmt_pct, fmt_price, line_chart, rise_fall, series, Feed, Pager,
};
use crate::core::layout::Rect;
use crate::core::model::mix;
use crate::ui::shapes::{arrow, color, rounded_rect};
use crate::ui::text::{Align, Weight};
use crate::widgets::{Action, DrawCtx, SwipeDir, TapCtx, WidgetImpl, WidgetRegistry, WidgetView};

pub fn register(reg: &mut WidgetRegistry) {
    reg.register("stocks", || Box::new(Stocks::default()));
    reg.register("crypto", || Box::new(Crypto::default()));
    reg.register("exchange", || Box::new(Exchange::default()));
}

/// One line of a price table.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Row {
    pub label: String,
    pub sub: String,
    pub price: String,
    pub pct: Option<f64>,
    pub series: Vec<f64>,
    pub error: Option<String>,
}

pub fn stock_rows(d: &Value) -> Vec<Row> {
    d["quotes"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|q| Row {
                    label: q["symbol"].as_str().unwrap_or("?").to_string(),
                    sub: q["name"].as_str().filter(|n| Some(*n) != q["symbol"].as_str()).unwrap_or("").to_string(),
                    price: q["price"].as_f64().map(fmt_price).unwrap_or_default(),
                    pct: q["pct"].as_f64(),
                    series: series(&q["series"]),
                    error: q["error"].as_str().map(String::from),
                })
                .collect()
        })
        .unwrap_or_default()
}

pub fn crypto_rows(d: &Value) -> Vec<Row> {
    let mut rows: Vec<Row> = d["coins"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|c| Row {
                    label: c["symbol"].as_str().unwrap_or("?").to_string(),
                    sub: c["name"].as_str().unwrap_or("").to_string(),
                    price: c["price"].as_f64().map(fmt_price).unwrap_or_default(),
                    pct: c["change_24h"].as_f64(),
                    series: series(&c["spark"]),
                    error: None,
                })
                .collect()
        })
        .unwrap_or_default();
    for m in d["missing"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        rows.push(Row { label: m.to_string(), error: Some("unknown coin id".into()), ..Row::default() });
    }
    rows
}

pub fn exchange_rows(d: &Value) -> Vec<Row> {
    let base = d["base"].as_str().unwrap_or("");
    let mut rows: Vec<Row> = d["rates"]
        .as_array()
        .map(|a| {
            a.iter()
                .map(|r| {
                    let rate = r["rate"].as_f64().unwrap_or(0.0);
                    Row {
                        label: r["code"].as_str().unwrap_or("?").to_string(),
                        sub: format!("1 {base}"),
                        price: if rate >= 100.0 { format!("{rate:.2}") } else { fmt_price(rate).replace(',', "") },
                        pct: r["change_pct"].as_f64(),
                        series: series(&r["trend"]),
                        error: None,
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    for u in d["unsupported"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        rows.push(Row { label: u.to_string(), error: Some("not available".into()), ..Row::default() });
    }
    rows
}

/// `"2*4"` / `"2x4"` -> (rows, columns), each 1..=6.
pub fn parse_grid(s: &str) -> (usize, usize) {
    let mut it = s.split(['*', 'x', 'X', '×']).filter_map(|p| p.trim().parse::<usize>().ok());
    match (it.next(), it.next()) {
        (Some(r), Some(c)) => (r.clamp(1, 6), c.clamp(1, 6)),
        _ => (2, 2),
    }
}

/// Draw `rows` as a table from `pager.offset`; fits as many as the height allows.
fn draw_table(cx: &DrawCtx, r: Rect, rows: &[Row], rf: (Color, Color), pager: &mut Pager) {
    pager.hits.clear();
    let fit = ((r.h / 26.0).floor() as usize).max(1);
    if pager.offset >= rows.len() {
        pager.offset = 0;
    }
    let visible: Vec<&Row> = rows.iter().skip(pager.offset).take(fit).collect();
    pager.shown = visible.len();
    let rh = (r.h / visible.len().max(1) as f32).min(54.0);
    let two_line = rh >= 36.0;
    let wide = r.w >= 230.0;
    for (i, row) in visible.iter().enumerate() {
        let y = r.y + i as f32 * rh;
        let mid = y + rh / 2.0;
        pager.hits.push((y, y + rh, pager.offset + i));
        let label_size = if two_line { 15.0 } else { 14.0 };
        let right_w = if two_line { r.w * 0.34 } else { r.w * 0.5 };
        let left_w = if wide { r.w * 0.30 } else { r.w - right_w - 6.0 };
        let base_y = if two_line { mid - 2.0 } else { mid + 5.0 };
        cx.fonts.draw_aligned(&row.label, r.x, base_y, left_w, label_size, Align::Left, Weight::Bold, cx.fg());
        if two_line && !row.sub.is_empty() {
            cx.fonts.draw_aligned(&row.sub, r.x, mid + 12.0, left_w, 10.5, Align::Left, Weight::Regular, cx.muted());
        }
        if let Some(e) = &row.error {
            cx.fonts.draw_aligned(e, r.x + left_w + 6.0, mid + 4.0, r.w - left_w - 6.0, 11.0, Align::Right, Weight::Regular, cx.muted());
            continue;
        }
        let col = change_color(cx, row.pct, rf);
        let rx = r.right() - right_w;
        if two_line {
            cx.fonts.draw_aligned(&row.price, rx, mid - 1.0, right_w, 15.0, Align::Right, Weight::Bold, cx.fg());
            if let Some(p) = row.pct {
                let txt = fmt_pct(p);
                let tw = cx.fonts.width(&txt, 11.0, Weight::Regular);
                cx.fonts.draw_aligned(&txt, rx, mid + 13.0, right_w, 11.0, Align::Right, Weight::Regular, col);
                if p != 0.0 {
                    arrow(r.right() - tw - 8.0, mid + 9.5, 7.0, p > 0.0, col);
                }
            }
        } else {
            // the change takes what the price and the name leave
            let price = cx.fonts.fit_size(&row.price, 13.0, right_w * 0.62, Weight::Bold);
            let price_w = cx.fonts.width(&row.price, price, Weight::Bold);
            cx.fonts.draw_fit(&row.price, r.right(), base_y - 1.0, 13.0, right_w * 0.62, 1.0, Weight::Bold, cx.fg());
            if let Some(p) = row.pct {
                let name_w = cx.fonts.width(&row.label, label_size, Weight::Bold).min(left_w);
                let room = r.w - price_w - name_w - 12.0;
                if room > 22.0 {
                    cx.fonts.draw_fit(&fmt_pct(p), r.right() - price_w - 6.0, base_y - 1.0, 11.0, room, 1.0, Weight::Regular, col);
                }
            }
        }
        if wide && row.series.len() > 1 {
            let sx = r.x + left_w + 10.0;
            let sw = r.w - left_w - right_w - 20.0;
            if sw > 30.0 {
                line_chart(Rect::new(sx, y + rh * 0.22, sw, rh * 0.56), &row.series, 1.6, col);
            }
        }
    }
    if rows.len() > pager.shown {
        let txt = format!("{}-{} / {}", pager.offset + 1, pager.offset + pager.shown, rows.len());
        cx.fonts.draw_aligned(&txt, r.x, r.bottom() - 1.0, r.w, 9.5, Align::Right, Weight::Regular, cx.muted());
    }
}

/// Chart tiles: `rows * cols` cells, each with symbol, price, change and the intraday line.
fn draw_tiles(cx: &DrawCtx, r: Rect, rows: &[Row], grid: (usize, usize), rf: (Color, Color)) {
    let (mut gr, mut gc) = grid;
    // shrink the grid until the tiles are readable
    while gc > 1 && r.w / (gc as f32) < 96.0 {
        gc -= 1;
    }
    while gr > 1 && r.h / (gr as f32) < 62.0 {
        gr -= 1;
    }
    let gap = 5.0;
    let (cw, ch) = ((r.w - gap * (gc - 1) as f32) / gc as f32, (r.h - gap * (gr - 1) as f32) / gr as f32);
    for (i, row) in rows.iter().take(gr * gc).enumerate() {
        let tile = Rect::new(r.x + (i % gc) as f32 * (cw + gap), r.y + (i / gc) as f32 * (ch + gap), cw, ch);
        rounded_rect(tile, 6.0, color(mix(cx.pal.card(), cx.pal.fg, 0.1)));
        let t = tile.inset(6.0);
        let col = change_color(cx, row.pct, rf);
        cx.fonts.draw_aligned(&row.label, t.x, t.y + 12.0, t.w * 0.55, 12.0, Align::Left, Weight::Bold, cx.fg());
        if let Some(e) = &row.error {
            cx.fonts.draw_aligned(e, t.x, t.y + 28.0, t.w, 10.0, Align::Left, Weight::Regular, cx.muted());
            continue;
        }
        cx.fonts.draw_aligned(&row.price, t.x, t.y + 12.0, t.w, 12.0, Align::Right, Weight::Bold, cx.fg());
        if let Some(p) = row.pct {
            cx.fonts.draw_aligned(&fmt_pct(p), t.x, t.y + 25.0, t.w, 10.5, Align::Right, Weight::Regular, col);
        }
        if !row.sub.is_empty() && t.h > 50.0 {
            cx.fonts.draw_aligned(&row.sub, t.x, t.y + 25.0, t.w * 0.55, 9.5, Align::Left, Weight::Regular, cx.muted());
        }
        let chart = Rect::new(t.x, t.y + 32.0, t.w, (t.h - 32.0).max(0.0));
        if row.series.len() > 1 {
            line_chart(chart, &row.series, 1.5, col);
        }
    }
}

fn refresh() -> Option<Action> {
    Some(Action::new("web.refresh"))
}

#[derive(Default)]
struct Stocks {
    pager: Pager,
}

impl WidgetImpl for Stocks {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let f = feed_of(w);
        if draw_feed_state(cx, rect, "Stocks", "Add symbols in the widget options", &f) {
            return;
        }
        let Feed::Data(d, _) = f else { return };
        let rows = stock_rows(d);
        let rf = rise_fall(w.opt_str("colours").unwrap_or("green-up"));
        let r = cx.inner(rect);
        if w.opt_str("mode") == Some("chart") {
            draw_tiles(cx, r, &rows, parse_grid(w.opt_str("chartGrid").unwrap_or("2*2")), rf);
        } else {
            draw_table(cx, r, &rows, rf, &mut self.pager);
        }
    }
    fn on_tap(&mut self, _: &mut TapCtx, _: Rect, _: Vec2) -> Option<Action> {
        refresh()
    }
    fn on_swipe(&mut self, cx: &mut TapCtx, _: Rect, _: Vec2, dir: SwipeDir) -> Option<Action> {
        let total = cx.view.first_feed_data().map_or(0, |d| stock_rows(d).len());
        self.pager.swipe(dir == SwipeDir::Up, total);
        None
    }
}

#[derive(Default)]
struct Crypto {
    pager: Pager,
}

impl WidgetImpl for Crypto {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let f = feed_of(w);
        if draw_feed_state(cx, rect, "Crypto", "Add CoinGecko coin ids in the widget options", &f) {
            return;
        }
        let Feed::Data(d, _) = f else { return };
        let r = cx.inner(rect);
        let head = 14.0;
        let note = format!("{} / 24 h", d["currency"].as_str().unwrap_or("").to_uppercase());
        cx.fonts.draw_pair(("Crypto", 11.0, cx.muted()), (&note, 10.0, Weight::Regular, cx.muted()), r.x, r.y + 10.0, r.w);
        let body = Rect::new(r.x, r.y + head + 4.0, r.w, r.h - head - 4.0);
        draw_table(cx, body, &crypto_rows(d), rise_fall("green-up"), &mut self.pager);
    }
    fn on_tap(&mut self, _: &mut TapCtx, _: Rect, _: Vec2) -> Option<Action> {
        refresh()
    }
    fn on_swipe(&mut self, cx: &mut TapCtx, _: Rect, _: Vec2, dir: SwipeDir) -> Option<Action> {
        let total = cx.view.first_feed_data().map_or(0, |d| crypto_rows(d).len());
        self.pager.swipe(dir == SwipeDir::Up, total);
        None
    }
}

#[derive(Default)]
struct Exchange {
    pager: Pager,
}

impl WidgetImpl for Exchange {
    fn draw(&mut self, cx: &mut DrawCtx, rect: Rect, w: &WidgetView) {
        let f = feed_of(w);
        if draw_feed_state(cx, rect, "Exchange rates", "Set a base and currencies in the widget options", &f) {
            return;
        }
        let Feed::Data(d, _) = f else { return };
        let r = cx.inner(rect);
        let head = 14.0;
        let date = d["date"].as_str().unwrap_or("");
        cx.fonts.draw_pair(("Exchange rates", 11.0, cx.muted()), (date, 10.0, Weight::Regular, cx.muted()), r.x, r.y + 10.0, r.w);
        let body = Rect::new(r.x, r.y + head + 4.0, r.w, r.h - head - 4.0);
        draw_table(cx, body, &exchange_rows(d), rise_fall("green-up"), &mut self.pager);
    }
    fn on_tap(&mut self, _: &mut TapCtx, _: Rect, _: Vec2) -> Option<Action> {
        refresh()
    }
    fn on_swipe(&mut self, cx: &mut TapCtx, _: Rect, _: Vec2, dir: SwipeDir) -> Option<Action> {
        let total = cx.view.first_feed_data().map_or(0, |d| exchange_rows(d).len());
        self.pager.swipe(dir == SwipeDir::Up, total);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stock_rows_keep_errors_and_drop_duplicate_names() {
        let d = json!({"quotes": [
            {"symbol": "AAPL", "name": "Apple Inc.", "price": 1234.5, "pct": -1.2, "series": [1, 2, 3]},
            {"symbol": "sh600519", "name": "sh600519", "price": 3.0},
            {"symbol": "BAD", "error": "No data found"}]});
        let rows = stock_rows(&d);
        assert_eq!(rows.len(), 3);
        assert_eq!((rows[0].price.as_str(), rows[0].pct, rows[0].series.len()), ("1,234.50", Some(-1.2), 3));
        assert_eq!(rows[1].sub, "");
        assert_eq!(rows[2].error.as_deref(), Some("No data found"));
        assert!(stock_rows(&json!({})).is_empty());
    }

    #[test]
    fn crypto_and_exchange_rows() {
        let c = crypto_rows(&json!({"coins": [{"symbol": "BTC", "name": "Bitcoin", "price": 65000.0, "change_24h": 2.5, "spark": [1, 2]}], "missing": ["nope"]}));
        assert_eq!((c[0].label.as_str(), c[0].price.as_str(), c[1].error.is_some()), ("BTC", "65,000.00", true));
        let e = exchange_rows(&json!({"base": "EUR", "rates": [{"code": "TRY", "rate": 41.234, "change_pct": 0.1, "trend": [40, 41]},
            {"code": "USD", "rate": 1.17, "change_pct": null}], "unsupported": ["XXX"]}));
        assert_eq!((e[0].price.as_str(), e[0].sub.as_str(), e[1].price.as_str()), ("41.23", "1 EUR", "1.17"));
        assert_eq!(e[2].error.as_deref(), Some("not available"));
    }

    #[test]
    fn grid_parsing() {
        assert_eq!(parse_grid("2*4"), (2, 4));
        assert_eq!(parse_grid(" 3 x 2 "), (3, 2));
        assert_eq!(parse_grid("9*0"), (6, 1));
        assert_eq!(parse_grid("junk"), (2, 2));
    }
}
