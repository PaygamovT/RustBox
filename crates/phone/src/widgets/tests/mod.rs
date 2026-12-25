//! Registry / tap-dispatch tests. They never draw (no GL context needed).

use std::collections::HashMap;

use rustbox_protocol::{FeedEvent, Theme, Widget};
use serde_json::{json, Value};

use macroquad::prelude::vec2;

use super::*;

struct Tappy;
impl WidgetImpl for Tappy {
    fn draw(&mut self, _cx: &mut DrawCtx, _rect: Rect, _w: &WidgetView) {}
    fn on_tap(&mut self, cx: &mut TapCtx, rect: Rect, pos: Vec2) -> Option<Action> {
        cx.toast("tapped");
        cx.put_data(json!({"x": pos.x - rect.x}));
        Some(Action::with_args("demo.bump", json!({"by": 2})))
    }
}

fn registry() -> WidgetRegistry {
    let mut r = WidgetRegistry::new();
    r.register("tappy", || Box::new(Tappy));
    r
}

fn widget(id: &str, kind: &str) -> Widget {
    Widget {
        id: id.into(),
        kind: kind.into(),
        ..Widget::default()
    }
}

fn press(host: &mut WidgetHost, w: &Widget, p: Press) -> TapOutcome {
    let theme = Theme::default();
    let (feeds, hist) = (HashMap::new(), Histories::default());
    let view = WidgetView {
        page: "home",
        widget: w,
        state: None,
        feeds: &feeds,
        data: None,
        theme: &theme,
        pal: Palette::from_theme(&theme),
        history: &hist,
        now: ClockTime::now(),
        time: 0.0,
    };
    host.press(
        p,
        Rect::new(10.0, 10.0, 100.0, 50.0),
        vec2(30.0, 20.0),
        &view,
    )
}

#[test]
fn registry_lookup() {
    let r = registry();
    assert!(r.contains("tappy") && !r.contains("nope"));
    assert!(r.create("tappy").is_some() && r.create("nope").is_none());
    assert_eq!(r.kinds(), ["tappy"]);
}

#[test]
fn builtin_groups_are_registered_by_build_rs() {
    let r = WidgetRegistry::with_all();
    for k in [
        "clock",
        "stat",
        "gauge",
        "chart",
        "meters",
        "net",
        "ping",
        "demo-counter",
    ] {
        assert!(r.contains(k), "{k} missing");
    }
}

#[test]
fn tap_becomes_an_action_request() {
    let mut host = WidgetHost::new(registry());
    let out = press(&mut host, &widget("w7", "tappy"), Press::Tap);
    let a = out.action.unwrap();
    assert_eq!(
        (a.page.as_str(), a.widget.as_str(), a.action.as_str()),
        ("home", "w7", "demo.bump")
    );
    assert_eq!(a.args, json!({"by": 2}));
    assert_eq!(out.toasts, ["tapped"]);
    assert_eq!(
        out.data_write,
        Some(("home".into(), "w7".into(), json!({"x": 20.0})))
    );
}

#[test]
fn long_press_defaults_to_nothing() {
    let mut host = WidgetHost::new(registry());
    let out = press(&mut host, &widget("w7", "tappy"), Press::Long);
    assert_eq!(out, TapOutcome::default());
}

#[test]
fn unknown_type_gets_a_placeholder_that_ignores_taps() {
    let mut host = WidgetHost::new(registry());
    let out = press(&mut host, &widget("w1", "weather"), Press::Tap);
    assert_eq!(out, TapOutcome::default());
    // the instance exists and is kept
    assert_eq!(host.instances.len(), 1);
}

#[test]
fn instances_follow_type_changes_and_config() {
    let mut host = WidgetHost::new(registry());
    assert!(press(&mut host, &widget("w", "tappy"), Press::Tap)
        .action
        .is_some());
    // same id, type changed to something unknown -> new (placeholder) instance
    assert!(press(&mut host, &widget("w", "other"), Press::Tap)
        .action
        .is_none());
    host.retain(&Config::default());
    assert!(host.instances.is_empty());
}

#[test]
fn demo_counter_taps_demo_bump() {
    let mut host = WidgetHost::new(WidgetRegistry::with_all());
    let out = press(&mut host, &widget("d", "demo-counter"), Press::Tap);
    assert_eq!(out.action.unwrap().action, "demo.bump");
}

#[test]
fn generated_registration_for_a_dummy_group() {
    let dir = std::env::temp_dir().join(format!("rb_widgets_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for f in ["mod.rs", "zeta.rs", "alpha.rs", "notes.txt", "9bad.rs"] {
        std::fs::write(dir.join(f), "").unwrap();
    }
    let src = widgets_scan::generate(&dir);
    std::fs::remove_dir_all(&dir).ok();
    assert!(src.contains("pub mod alpha;") && src.contains("pub mod zeta;"));
    assert!(!src.contains("mod mod") && !src.contains("9bad") && !src.contains("notes"));
    let (a, z) = (
        src.find("alpha::register").unwrap(),
        src.find("zeta::register").unwrap(),
    );
    assert!(a < z, "groups are registered in sorted order");
    assert!(src.contains("pub fn register_all(reg: &mut crate::widgets::WidgetRegistry)"));
}

#[allow(dead_code)]
#[path = "../../../build/widgets_scan.rs"]
mod widgets_scan;

/// Ask a widget with `options` and stored `data` for a call for attention, or whether it hides.
fn ask<T>(
    kind: &str,
    options: Value,
    data: Value,
    feeds: &[(&str, Value)],
    f: impl Fn(&mut WidgetHost, &WidgetView) -> T,
) -> T {
    let w = Widget {
        options: options.as_object().cloned().unwrap_or_default(),
        ..widget("w", kind)
    };
    let theme = Theme::default();
    let hist = Histories::default();
    let feeds: HashMap<String, FeedEvent> = feeds
        .iter()
        .map(|(id, data)| {
            let e = FeedEvent {
                id: id.to_string(),
                data: data.clone(),
                ..FeedEvent::default()
            };
            (id.to_string(), e)
        })
        .collect();
    let data = crate::core::manager::WidgetData { rev: 1, data };
    f(
        &mut WidgetHost::new(WidgetRegistry::with_all()),
        &WidgetView {
            page: "home",
            widget: &w,
            state: None,
            feeds: &feeds,
            data: Some(&data),
            theme: &theme,
            pal: Palette::from_theme(&theme),
            history: &hist,
            now: ClockTime::now(),
            time: 0.0,
        },
    )
}

#[test]
fn timers_and_alarms_call_from_any_page() {
    let bell =
        |kind: &str, options: Value, data: Value| ask(kind, options, data, &[], |h, v| h.bell(v));
    let now = chrono::Utc::now().timestamp_millis();
    let ended = json!({"endsAt": now - 2_000, "left": 0, "total": 60_000});
    let b = bell("timer", json!({}), ended.clone()).unwrap();
    assert_eq!(
        (b.since, b.insist, b.vibrate, b.sound),
        (now - 2_000, true, true, Some(0.6))
    );
    assert_eq!(
        bell("timer", json!({"sound": false}), ended.clone())
            .unwrap()
            .sound,
        None
    );
    assert_eq!(
        bell(
            "timer",
            json!({}),
            json!({"endsAt": now + 60_000, "left": 0, "total": 60_000})
        ),
        None
    );
    // inside a stack too, where the data is kept per child
    let stack =
        json!({"widgets": [{"type": "clock"}, {"type": "timer", "options": {"soundVolume": 100}}]});
    let b = bell("stack", stack.clone(), json!({"w.1": ended})).unwrap();
    assert_eq!((b.since, b.sound), (now - 2_000, Some(1.0)));
    assert_eq!(bell("stack", stack, json!({})), None);

    let local = chrono::Local::now();
    let minute = local.format("%H:%M").to_string();
    let alarm = json!({"alarms": [{"time": minute, "on": true}]});
    let b = bell("alarm", json!({}), alarm).unwrap();
    assert!(
        b.insist && b.text == minute && (0..61_000).contains(&(now - b.since)),
        "{b:?}"
    );
    let off = json!({"alarms": [{"time": minute, "on": false}]});
    assert_eq!(bell("alarm", json!({}), off), None);
    // widgets without a clock are not even created
    assert_eq!(bell("clock", json!({}), json!({})), None);
}

#[test]
fn widgets_hide_only_when_asked_and_empty() {
    let hides = |kind: &str, options: Value, feed: (&str, Value)| {
        ask(kind, options, json!({}), &[feed], |h, v| h.hidden(v))
    };
    let on = || json!({"autoHide": true});
    let none = || ("ai-sessions", json!({"sessions": []}));
    assert!(hides("sessions", on(), none()));
    assert!(!hides("sessions", json!({}), none()), "off by default");
    let one = ("ai-sessions", json!({"sessions": [{"state": "idle"}]}));
    assert!(!hides("sessions", on(), one));
    assert!(
        !hides("sessions", on(), ("other", json!({}))),
        "nothing is known yet"
    );
    // the Discord bar hides by default, but says when it is not set up
    let id = resolve_feed_ids(&widget("w", "discord-bar"))[0].clone();
    assert!(hides(
        "discord-bar",
        json!({}),
        (&id, json!({"state": "ok", "channel": null}))
    ));
    assert!(!hides(
        "discord-bar",
        json!({}),
        (&id, json!({"state": "ok", "channel": {"name": "Games"}}))
    ));
    assert!(!hides(
        "discord-bar",
        json!({}),
        (&id, json!({"state": "unconfigured"}))
    ));
}
