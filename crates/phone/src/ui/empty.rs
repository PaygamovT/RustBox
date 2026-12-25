//! What a widget shows when it has nothing to show: an icon, its name and one plain sentence.
//!
//! The widget groups only know the sentence, so the host announces the widget being drawn with
//! [`enter`] and every group's message helper ends up in [`draw`].

// false positive on this toolchain: the initializer below already is a `const` block
#![allow(clippy::missing_const_for_thread_local)]

use std::cell::RefCell;

use macroquad::prelude::Color;

use crate::core::layout::Rect;
use crate::core::phrases;
use crate::ui::icons;
use crate::ui::shapes::circle;
use crate::ui::text::{Align, Weight};
use crate::widgets::DrawCtx;

const NOWHERE: Rect = Rect {
    x: 0.0,
    y: 0.0,
    w: 0.0,
    h: 0.0,
};

thread_local! {
    static CURRENT: RefCell<(String, Rect)> = const { RefCell::new((String::new(), NOWHERE)) };
}

/// Restores the previous widget (a stack draws its children inside its own draw).
pub struct Scope((String, Rect), phrases::Scope);

impl Drop for Scope {
    fn drop(&mut self) {
        CURRENT.with(|c| std::mem::swap(&mut *c.borrow_mut(), &mut self.0));
        phrases::enter(self.1);
    }
}

/// Announce the widget of this `kind` that is about to draw into `rect`.
#[must_use]
pub fn enter(kind: &str, rect: Rect) -> Scope {
    Scope(
        CURRENT.with(|c| c.replace((kind.to_string(), rect))),
        phrases::enter(phrases::scope_of(kind)),
    )
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum State {
    /// The user has to enter something in the editor.
    Setup,
    Loading,
    Problem,
    /// Nothing there right now; not a fault.
    Quiet,
}

/// Turn an agent or widget message into its kind and a sentence for people.
fn explain(text: &str) -> (State, String) {
    let text = text.trim().replace('`', "");
    let low = text.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    if low.starts_with("loading")
        || low.starts_with("waiting")
        || low.starts_with("measuring")
        || low.starts_with("reading")
    {
        return (State::Loading, "Waiting for data from the PC".into());
    }
    if let Some(name) = low
        .contains("is not set")
        .then(|| text.split('\'').nth(1))
        .flatten()
    {
        return (
            State::Setup,
            format!("Add the key {name} in this widget's options in the editor"),
        );
    }
    if has(&["not set up"]) && !low.contains("secret") && low.len() < 40 {
        return (
            State::Setup,
            "Fill in this widget's options in the editor".into(),
        );
    }
    if has(&[
        "timeout",
        "timed out",
        "connection refused",
        "error sending request",
        "dns error",
    ]) {
        return (
            State::Problem,
            "No answer. Check that the device or server is on and its address is right".into(),
        );
    }
    if has(&[
        "widget settings",
        "widget options",
        "secret",
        "in the options",
    ]) || [
        "set ", "add ", "enter ", "pick ", "write ", "turn on ", "store ",
    ]
    .iter()
    .any(|p| low.starts_with(p))
    {
        let text = text
            .replace("widget settings", "widget's options")
            .replace("widget options", "widget's options")
            .replace("the widget's options", "this widget's options");
        return (State::Setup, text);
    }
    if has(&[
        "not running",
        "not reachable",
        "unreachable",
        "cannot connect",
        "failed",
        "error",
        "no sign-in",
    ]) {
        return (State::Problem, text);
    }
    (State::Quiet, text)
}

/// Human name and icon of a widget type.
fn face(kind: &str) -> (String, &'static str) {
    let icon = match kind {
        "github" | "gitea" | "workflow-runner" => "branch",
        "github-stars" | "media-favorites" => "star",
        "llama-swap" | "hermes-office" | "quotas" | "codexbar" | "codex-quota" | "claude-quota"
        | "quotaring" | "sessions" | "code" => "code",
        "dictate" | "microphone" | "push-to-talk" | "ha-voice" | "audio-inputs" => "mic",
        "mics-camera-off" => "mic-off",
        "discord" | "discord-bar" | "discord-chat" | "discord-pings" | "discord-controls"
        | "slack" | "guba" => "chat",
        "obs" | "obs-scenes" | "obs-sources" | "obs-transition" | "obs-replay" => "video",
        "obs-recording" | "onair" | "meeting-status" => "record",
        "obs-camera" | "camera" => "camera",
        "rules" | "services" | "project-launcher" => "gear",
        "games" | "steam" | "steam-activity" | "steam-library" => "game",
        "audio-mixer" | "app-volume" | "audio-balance" | "equalizer" | "external-mixer"
        | "obs-mixer" | "osc-pad" => "sliders",
        "device-volume" | "volume" | "soundboard" | "audio-ducking" => "volume",
        "phone-audio" | "audio-outputs" | "audio-devices" | "audio-profiles" | "pc-listen" => {
            "headphones"
        }
        "audio-routing" | "mqtt" => "route",
        "panic-mute" => "volume-off",
        "brightness" | "weather" | "sun" => "sun",
        "radio" | "media" | "media-sources" | "media-remote" | "media-seek" | "lyrics"
        | "midi-pad" | "spotify-library" => "music",
        "media-modes" => "shuffle",
        "media-sleep" | "moon" => "moon",
        "media-queue" | "playlists" | "plex-queue" | "plex-playlists" | "phone-queue"
        | "checklist" | "trello" => "list",
        "jellyfin" => "play",
        "meeting-controls" | "meeting-profile" => "users",
        "focus-profile" | "inbox" => "bell",
        "meeting-timer" | "timer" | "stopwatch" | "pomodoro" | "focushistory" | "clock"
        | "worldclock" | "computer-time" => "clock",
        "alarm" => "alarm",
        "presentation" | "display-profiles" | "system-keys" | "desktops" => "screen",
        "window-layouts" => "layout",
        "macro-pad" => "bolt",
        "hotkeys" | "shortcuts" | "app-console" => "keyboard",
        "snippets" => "text",
        "script-pad" | "command" => "terminal",
        "task-runner" => "wrench",
        "dev-servers" | "pcswitch" => "laptop",
        "power-plans" | "power-controls" => "power",
        "trackpad" => "mouse",
        "clipboard" => "clipboard",
        "spectrum" | "audio-meter" | "stocks" | "crypto" | "exchange" | "stat" | "chart"
        | "gauge" | "meters" | "gpu" | "topprocs" | "processes" => "chart",
        "docker" | "app-dock" | "apps" | "phoneapps" | "plugin" | "button" => "app",
        "battery" | "batteries" | "chargecare" => "battery",
        "agenda" | "nextup" | "calendar" => "agenda",
        "mail" => "mail",
        "ha" | "hadash" => "home",
        "klipper" | "bambu" | "octoprint" => "printer",
        "feeds" | "hackernews" | "note" => "note",
        "websites" => "globe",
        "html" => "code",
        "image" | "photos" => "image",
        "push" => "chart",
        "pet" => "face",
        "forecast" | "air" => "cloud",
        "water-intake" => "drop",
        _ => "app",
    };
    let russian = crate::core::i18n::is_ru()
        .then(|| rustbox_protocol::catalogue_ru::widget_name(kind))
        .flatten();
    if let Some(name) = russian {
        return (name.to_string(), icon);
    }
    let name = match kind {
        "obs" => "OBS".into(),
        "ha" => "Home Assistant".into(),
        "ha-voice" => "Home Assistant voice".into(),
        "hadash" => "HA dashboard".into(),
        "mqtt" => "MQTT".into(),
        "midi-pad" => "MIDI pad".into(),
        "osc-pad" => "OSC pad".into(),
        "html" => "Custom HTML".into(),
        "github" => "GitHub".into(),
        "github-stars" => "GitHub stars".into(),
        "pcswitch" => "Computers".into(),
        "phoneapps" => "Phone apps".into(),
        "nextup" => "Next up".into(),
        "topprocs" => "Top processes".into(),
        "computer-time" => "Computer time".into(),
        "chargecare" => "Battery care".into(),
        "guba" => "Stock forum".into(),
        "feeds" => "News".into(),
        "hackernews" => "Hacker News".into(),
        "photos" => "Photo frame".into(),
        "octoprint" => "OctoPrint".into(),
        "codex-quota" => "Codex".into(),
        "claude-quota" => "Claude".into(),
        "quotaring" | "codexbar" | "quotas" => "AI limits".into(),
        "sessions" => "AI sessions".into(),
        _ => {
            let k = kind
                .replace('-', " ")
                .replace("obs ", "OBS ")
                .replace("plex", "Plex");
            let mut c = k.chars();
            c.next()
                .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
                .unwrap_or_default()
        }
    };
    (name, icon)
}

/// Draw `text` as the state of the current widget inside `r`.
pub fn draw(cx: &DrawCtx, r: Rect, text: &str) {
    let (kind, outer) = CURRENT.with(|c| c.borrow().clone());
    let (name, icon) = face(&kind);
    let (state, plain) = explain(text);
    // the widget's own messages, never what somebody typed: as they came, else in plain words
    let raw = text.trim().replace('`', "");
    let text = match phrases::tr(&raw) {
        t if *t == raw => phrases::tr(&plain).into_owned(),
        t => t.into_owned(),
    };
    let tint = match state {
        State::Setup => icons::tint(icon).unwrap_or(cx.accent()),
        State::Problem => Color::from_hex(0xfbbf24),
        State::Loading | State::Quiet => cx.muted(),
    };
    // a widget that already drew its own header hands over the area below it
    let headed = kind.is_empty() || r.y - outer.y > 26.0;
    let show_name = !headed && r.h >= 50.0;
    let (ts, bs) = (15.0, 12.5);
    let lh = bs * 1.35;
    let width = (r.w - 8.0).min(300.0);
    let x = r.x + (r.w - width) / 2.0;
    let lines = cx.fonts.wrap(&text, bs, width, Weight::Regular);
    let name_h = if show_name { ts * 1.5 } else { 0.0 };
    let want = lines.len().clamp(1, 4);
    let rad = ((r.h - name_h - want as f32 * lh) / 2.0 - 5.0).min(24.0);
    let icon_h = if rad >= 11.0 { rad * 2.0 + 9.0 } else { 0.0 };
    let room = (((r.h - name_h - icon_h) / lh) as usize).max(1);
    let shown = lines.len().min(room);
    let mut y = r.y + (r.h - icon_h - name_h - shown as f32 * lh) / 2.0;
    let mid = r.x + r.w / 2.0;
    if icon_h > 0.0 {
        circle(mid, y + rad, rad, Color::new(tint.r, tint.g, tint.b, 0.16));
        icons::draw(icon, mid, y + rad, rad * 1.1, tint);
        y += icon_h;
    }
    if show_name {
        cx.fonts.draw_aligned(
            &name,
            x,
            y + ts,
            width,
            ts,
            Align::Center,
            Weight::Bold,
            cx.fg(),
        );
        y += name_h;
    }
    for (i, line) in lines.iter().take(shown).enumerate() {
        let cut = i + 1 == shown && lines.len() > shown;
        let line = if cut {
            format!("{line}...")
        } else {
            line.clone()
        };
        cx.fonts.draw_aligned(
            &line,
            x,
            y + bs + i as f32 * lh,
            width,
            bs,
            Align::Center,
            Weight::Regular,
            cx.muted(),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_become_plain() {
        let (s, t) = explain("secret 'spotify_token' is not set");
        assert_eq!(s, State::Setup);
        assert_eq!(
            t,
            "Add the key spotify_token in this widget's options in the editor"
        );
        assert_eq!(explain("GET failed: timeout").0, State::Problem);
        assert_eq!(explain("Loading...").0, State::Loading);
        assert_eq!(
            explain("No friends online"),
            (State::Quiet, "No friends online".into())
        );
        assert_eq!(
            explain("Set an image address in the widget options").1,
            "Set an image address in this widget's options"
        );
        assert_eq!(
            explain("Store a GitHub access token as the secret `github_token`").0,
            State::Setup
        );
    }

    #[test]
    fn faces() {
        assert_eq!(face("obs-scenes"), ("OBS scenes".into(), "video"));
        assert_eq!(face("media-queue").0, "Media queue");
    }

    #[test]
    fn scopes_nest() {
        let r = Rect::new(0.0, 0.0, 1.0, 1.0);
        let _a = enter("stack", r);
        {
            let _b = enter("moon", r);
            assert_eq!(CURRENT.with(|c| c.borrow().0.clone()), "moon");
        }
        assert_eq!(CURRENT.with(|c| c.borrow().0.clone()), "stack");
    }
}
