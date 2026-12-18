//! Tap behaviour without a GL context: what the phone sends for which tap.

use std::collections::HashMap;

use rustbox_protocol::{FeedEvent, Theme, Widget};
use serde_json::{json, Value};

use super::*;
use crate::widgets::{ClockTime, Histories, Palette, Press, TapOutcome, WidgetHost};

fn widget(kind: &str, opts: Value) -> Widget {
    Widget { id: "w1".into(), kind: kind.into(), options: opts.as_object().cloned().unwrap_or_default(), ..Widget::default() }
}

fn feed(id: &str, data: Value) -> (String, FeedEvent) {
    (id.into(), FeedEvent { id: id.into(), ok: true, data, ..FeedEvent::default() })
}

fn tap(host: &mut WidgetHost, w: &Widget, feeds: &HashMap<String, FeedEvent>, time: f64, at: Vec2) -> TapOutcome {
    let theme = Theme::default();
    let hist = Histories::default();
    let view = WidgetView {
        page: "home",
        widget: w,
        state: None,
        feeds,
        data: None,
        theme: &theme,
        pal: Palette::from_theme(&theme),
        history: &hist,
        now: ClockTime::now(),
        time,
    };
    host.press(Press::Tap, Rect::new(0.0, 0.0, 400.0, 300.0), at, &view)
}

fn host() -> WidgetHost {
    let mut r = WidgetRegistry::new();
    register(&mut r);
    WidgetHost::new(r)
}

fn view_cells(w: &Widget, feeds: &HashMap<String, FeedEvent>) -> Vec<Cell> {
    let theme = Theme::default();
    let hist = Histories::default();
    let view = WidgetView { page: "home", widget: w, state: None, feeds, data: None, theme: &theme, pal: Palette::from_theme(&theme), history: &hist, now: ClockTime::now(), time: 0.0 };
    cells::build(&view, inner(Rect::new(0.0, 0.0, 400.0, 300.0))).unwrap()
}

fn centre(c: &Cell) -> Vec2 {
    vec2(c.rect.x + c.rect.w / 2.0, c.rect.y + c.rect.h / 2.0)
}

#[test]
fn grid_tap_sends_the_index_only() {
    let w = widget("hotkeys", json!({ "items": ["Copy | ctrl+c", "Paste | ctrl+v"], "columns": 2 }));
    let feeds = HashMap::new();
    let cells = view_cells(&w, &feeds);
    let mut h = host();
    let out = tap(&mut h, &w, &feeds, 0.0, centre(&cells[1]));
    let a = out.action.unwrap();
    assert_eq!((a.action.as_str(), a.args), ("deck.run", json!({ "index": 1 })));
    assert!(tap(&mut h, &w, &feeds, 0.0, vec2(399.0, 299.0)).action.is_none(), "empty space does nothing");
}

#[test]
fn power_needs_a_second_tap() {
    let w = widget("power-controls", json!({ "enabled": true, "showSleep": false, "showRestart": false }));
    let feeds = HashMap::new();
    let cells = view_cells(&w, &feeds);
    let shut = cells.iter().find(|c| c.label == "Shut down").unwrap();
    let mut h = host();
    let first = tap(&mut h, &w, &feeds, 1.0, centre(shut)).action.unwrap();
    assert_eq!(first.args, json!({ "op": "shutdown" }));
    let second = tap(&mut h, &w, &feeds, 2.0, centre(shut)).action.unwrap();
    assert_eq!(second.args, json!({ "op": "shutdown", "confirm": true }));
    // too late: arms again
    let late = tap(&mut h, &w, &feeds, 20.0, centre(shut)).action.unwrap();
    assert_eq!(late.args, json!({ "op": "shutdown" }));
    // cancel never needs confirmation
    let cancel = cells.iter().find(|c| c.label == "Cancel").unwrap();
    assert_eq!(tap(&mut h, &w, &feeds, 21.0, centre(cancel)).action.unwrap().args, json!({ "op": "abort" }));
}

#[test]
fn power_is_off_until_enabled() {
    let w = widget("power-controls", json!({}));
    let theme = Theme::default();
    let hist = Histories::default();
    let feeds = HashMap::new();
    let view = WidgetView { page: "home", widget: &w, state: None, feeds: &feeds, data: None, theme: &theme, pal: Palette::from_theme(&theme), history: &hist, now: ClockTime::now(), time: 0.0 };
    assert!(cells::build(&view, Rect::new(0.0, 0.0, 300.0, 200.0)).is_err());
}

#[test]
fn services_buttons_follow_allow_stop() {
    let items = json!(["Spool | Spooler"]);
    let feeds: HashMap<_, _> = [feed("deck-services:Spool | Spooler", json!({ "supported": true, "services": [{ "name": "Spooler", "state": "running" }] }))].into();
    let ro = widget("services", json!({ "items": items }));
    let buttons = |w: &Widget| view_cells(w, &feeds).iter().filter(|c| c.small).count();
    assert_eq!(buttons(&ro), 1);
    let rw = widget("services", json!({ "items": items, "allowStop": true }));
    assert_eq!(buttons(&rw), 3);
    assert_eq!(view_cells(&rw, &feeds)[0].tone, Tone::Ok);
    let stop = view_cells(&rw, &feeds).into_iter().find(|c| c.icon == "■").unwrap();
    let mut h = host();
    let a = tap(&mut h, &rw, &feeds, 0.0, centre(&stop)).action.unwrap();
    assert_eq!(a.args, json!({ "index": 0, "op": "stop" }));
    let b = tap(&mut h, &rw, &feeds, 1.0, centre(&stop)).action.unwrap();
    assert_eq!(b.args["confirm"], true);
}

#[test]
fn dev_server_tap_starts_then_stops_with_confirmation() {
    let w = widget("dev-servers", json!({ "items": ["Web | run:npm run dev | C:/p"] }));
    let none = HashMap::new();
    let mut h = host();
    let c = view_cells(&w, &none);
    assert_eq!(tap(&mut h, &w, &none, 0.0, centre(&c[0])).action.unwrap().action, "deck.run");
    let running: HashMap<_, _> = [feed("deck-jobs", json!({ "jobs": { "w1:0": { "state": "running", "since_ms": 1 } } }))].into();
    let c = view_cells(&w, &running);
    assert_eq!(c[0].tone, Tone::Running);
    let first = tap(&mut h, &w, &running, 1.0, centre(&c[0])).action.unwrap();
    assert_eq!((first.action.as_str(), first.args), ("deck.stop", json!({ "index": 0 })));
    let second = tap(&mut h, &w, &running, 2.0, centre(&c[0])).action.unwrap();
    assert_eq!(second.args["confirm"], true);
}

#[test]
fn plans_desktops_and_status_text() {
    let feeds: HashMap<_, _> = [
        feed("deck-plans", json!({ "supported": true, "plans": [{ "guid": "g1", "name": "Balanced", "active": true }, { "guid": "g2", "name": "Saver", "active": false }] })),
        feed("deck-desktops", json!({ "supported": true, "current": 1, "total": 3 })),
        feed("deck-jobs", json!({ "supported": true, "jobs": { "w1:0": { "state": "ok", "code": 0, "since_ms": 30000, "tail": "" } } })),
    ]
    .into();
    let p = widget("power-plans", json!({}));
    let c = view_cells(&p, &feeds);
    assert_eq!((c.len(), c[0].tone), (2, Tone::Active));
    let mut h = host();
    assert_eq!(tap(&mut h, &p, &feeds, 0.0, centre(&c[1])).action.unwrap().args, json!({ "guid": "g2" }));
    let d = widget("desktops", json!({ "count": 3 }));
    let c = view_cells(&d, &feeds);
    assert_eq!(c[1].tone, Tone::Active);
    assert_eq!(tap(&mut h, &d, &feeds, 0.0, centre(&c[2])).action.unwrap().args, json!({ "op": "goto", "index": 2 }));
    let t = widget("task-runner", json!({ "items": ["Test | run:cargo test | C:/p"] }));
    assert_eq!(view_cells(&t, &feeds)[0].sub, "passed 30 s ago");
    // workflows ask twice
    let wf = widget("workflow-runner", json!({ "items": ["CI | o/r | ci.yml | main"] }));
    let c = view_cells(&wf, &feeds);
    assert!(tap(&mut h, &wf, &feeds, 0.0, centre(&c[0])).action.unwrap().args.get("confirm").is_none());
    assert_eq!(tap(&mut h, &wf, &feeds, 1.0, centre(&c[0])).action.unwrap().args["confirm"], true);
}

#[test]
fn every_kind_is_registered_and_shows_a_hint_when_empty() {
    let mut r = WidgetRegistry::new();
    register(&mut r);
    let theme = Theme::default();
    let hist = Histories::default();
    let feeds = HashMap::new();
    for k in KINDS {
        assert!(r.contains(k), "{k}");
        let w = widget(k, json!({}));
        let view = WidgetView { page: "home", widget: &w, state: None, feeds: &feeds, data: None, theme: &theme, pal: Palette::from_theme(&theme), history: &hist, now: ClockTime::now(), time: 0.0 };
        let res = cells::build(&view, Rect::new(0.0, 0.0, 300.0, 200.0));
        // every kind answers with cells or a message, never panics
        if let Ok(c) = res {
            assert!(c.iter().all(|c| c.rect.w > 0.0 && c.rect.h > 0.0), "{k}");
        }
    }
}
