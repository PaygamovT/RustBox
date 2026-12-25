//! Small vector icon set drawn from primitives. Android has only a colour emoji font, which cannot
//! be rasterised here, so everything with a picture goes through this file on every platform.
//!
//! An icon is a list of shapes on a 24x24 grid, separated by `;`:
//! `l x y x y ..` stroke, `r x y w h rad` rounded outline, `b x y w h rad` filled box,
//! `c x y r` circle outline, `d x y r` filled disc, `a x y r from to` arc in degrees
//! (0 = right, clockwise), `p x y ..` filled convex polygon.

use macroquad::prelude::*;

use crate::core::layout::Rect;
use crate::ui::shapes::{arc, circle, rounded_rect};

const TEAL: u32 = 0x2dd4bf;
const GREEN: u32 = 0x4ade80;
const PURPLE: u32 = 0xa78bfa;
const ORANGE: u32 = 0xfb923c;
const BLUE: u32 = 0x60a5fa;
const PINK: u32 = 0xf472b6;
const RED: u32 = 0xf87171;
const YELLOW: u32 = 0xfacc15;
const SLATE: u32 = 0x94a3b8;
const CYAN: u32 = 0x22d3ee;

/// Name, colour, shapes.
const ICONS: &[(&str, u32, &str)] = &[
    ("agenda", BLUE, "r 4 5 16 16 3;l 4 10 20 10;l 8 3 8 7;l 16 3 16 7;l 8 14 16 14;l 8 17.5 13 17.5"),
    ("alarm", ORANGE, "c 12 13 7.5;l 12 9 12 13 15 14.5;l 3 6 6 3.5;l 21 6 18 3.5"),
    ("app", PURPLE, "r 4 4 6.5 6.5 1.5;r 13.5 4 6.5 6.5 1.5;r 4 13.5 6.5 6.5 1.5;r 13.5 13.5 6.5 6.5 1.5"),
    ("battery", GREEN, "r 3 7.5 16 9 2;l 21.5 10.5 21.5 13.5;b 5.5 10 8 4 1"),
    ("bell", YELLOW, "a 12 10.5 5.5 180 360;l 6.5 10.5 6.5 15 4.5 17.5 19.5 17.5 17.5 15 17.5 10.5;a 12 18.5 2.2 10 170"),
    ("bolt", YELLOW, "p 13.5 2.5 5 13.5 11.5 13.5;p 10.5 21.5 19 10.5 12.5 10.5"),
    ("branch", PURPLE, "c 7 5.5 2.3;c 7 18.5 2.3;c 17 8 2.3;l 7 8 7 16;l 17 10.5 16 13 8 15"),
    ("camera", BLUE, "r 3 7 18 13 3;l 8 7 9.5 4 14.5 4 16 7;c 12 13.5 3.6"),
    ("cart", ORANGE, "l 3 4 6 4 8.5 15 18 15 20 7.5 7 7.5;d 9.5 19 1.6;d 17 19 1.6"),
    ("chart", TEAL, "l 4 4 4 20 20 20;l 8 15 11.5 10.5 14.5 13.5 19.5 7"),
    ("chat", PURPLE, "r 3 4 18 13 4;l 8 17 8 21 12.5 17;d 8.5 10.5 1.1;d 12 10.5 1.1;d 15.5 10.5 1.1"),
    ("check", GREEN, "l 5 12.5 10 17.5 19.5 7"),
    ("clipboard", ORANGE, "r 5 5 14 16 2.5;b 8.5 3 7 4 1.5;l 9 12 15 12;l 9 16 13 16"),
    ("clock", BLUE, "c 12 12 9;l 12 7 12 12 15.5 14"),
    ("cloud", CYAN, "a 8 14 4 90 270;a 12.5 10.5 5 190 340;a 17.5 14.5 3.5 -80 90;l 8 18 17.5 18"),
    ("code", GREEN, "l 8 7 3 12 8 17;l 16 7 21 12 16 17;l 13.5 5 10.5 19"),
    ("copy", BLUE, "r 8.5 8.5 12 12 2.5;l 5 15.5 3.5 14 3.5 5 5 3.5 14 3.5 15.5 5"),
    ("cross", RED, "l 6 6 18 18;l 18 6 6 18"),
    ("cut", RED, "c 6 6.5 2.6;c 6 17.5 2.6;l 8.3 8 20 18;l 8.3 16 20 6"),
    ("disk", BLUE, "r 4 4 16 16 2.5;l 8 4 8 9 15 9 15 4;r 8 13 8 7 1"),
    ("disc", PINK, "c 12 12 9;d 12 12 2.4;a 12 12 5.6 200 280"),
    ("door", RED, "l 13 4 5 4 5 20 13 20;l 10 12 20.5 12;l 16.5 8 20.5 12 16.5 16"),
    ("drop", CYAN, "l 12 3.5 6.8 11.5;l 12 3.5 17.2 11.5;a 12 14.5 6 -30 210"),
    ("eye", SLATE, "a 12 17 10 215 325;a 12 7 10 35 145;d 12 12 2.6"),
    ("eye-off", SLATE, "a 12 17 10 215 325;a 12 7 10 35 145;l 5 20 19 4"),
    ("face", GREEN, "c 12 12 9;d 8.8 10 1.3;d 15.2 10 1.3;a 12 12.5 4.2 25 155"),
    ("flask", PURPLE, "l 9.5 3.5 9.5 9.5 4.5 19 6 20.5 18 20.5 19.5 19 14.5 9.5 14.5 3.5;l 8 3.5 16 3.5;l 7.5 15 16.5 15"),
    ("folder", YELLOW, "l 3.5 18 3.5 6 5 4.8 9.5 4.8 11.5 7.5 19 7.5 20.5 9 20.5 18 19 19.5 5 19.5 3.5 18"),
    ("game", PURPLE, "r 2.5 7 19 11 5;l 7.5 10 7.5 15;l 5 12.5 10 12.5;d 15.5 14 1.3;d 18 11 1.3"),
    ("gear", SLATE, "c 12 12 3;c 12 12 6.6;l 12 2.5 12 5;l 12 19 12 21.5;l 2.5 12 5 12;l 19 12 21.5 12;l 5.3 5.3 7 7;l 17 17 18.7 18.7;l 5.3 18.7 7 17;l 17 7 18.7 5.3"),
    ("gauge", BLUE, "a 12 13 8.5 150 390;l 12 13 16 8.5;d 12 13 1.6"),
    ("globe", CYAN, "c 12 12 9;l 3 12 21 12;a 19 12 11.5 128 232;a 5 12 11.5 -52 52"),
    ("hand", YELLOW, "l 7 13 7 6;l 10.3 12 10.3 4;l 13.6 12 13.6 4.5;l 17 13 17 7;l 7 13 4.5 12;l 4.5 12 9 20 15 20 17 16 17 13"),
    ("heart", PINK, "a 8 9 4.2 150 330;a 16 9 4.2 210 390;l 4.3 11 12 20 19.7 11"),
    ("headphones", TEAL, "a 12 13 8.5 180 360;b 2.5 13 4.5 7.5 2;b 17 13 4.5 7.5 2"),
    ("home", ORANGE, "l 3 11.5 12 3.5 21 11.5;l 5.5 10 5.5 20 18.5 20 18.5 10;l 10 20 10 14 14 14 14 20"),
    ("image", TEAL, "r 3 4.5 18 15 3;d 8.3 9.5 1.6;l 4 17.5 9 13 12 15.5 16 11 20.5 15.5"),
    ("key", YELLOW, "c 8 15.5 4.2;l 11 12.5 19.5 4;l 16 7.5 18.8 10.3"),
    ("keyboard", BLUE, "r 2.5 6 19 12.5 2.5;d 6.5 10 1;d 10.2 10 1;d 13.8 10 1;d 17.5 10 1;l 8 14.7 16 14.7"),
    ("laptop", GREEN, "r 5 5 14 10 1.5;l 2.5 19 21.5 19"),
    ("layout", PURPLE, "r 3 4.5 18 15 2.5;l 11 4.5 11 19.5;l 11 12 21 12"),
    ("leaf", GREEN, "a 5 5 14 0 90;a 19 19 14 180 270;l 4 20 13 11"),
    ("left", BLUE, "p 16 5 16 19 6 12"),
    ("link", CYAN, "a 8 12 4.5 60 300;a 16 12 4.5 -120 120;l 9 12 15 12"),
    ("list", BLUE, "d 5 6.5 1.3;d 5 12 1.3;d 5 17.5 1.3;l 9 6.5 20 6.5;l 9 12 20 12;l 9 17.5 20 17.5"),
    ("lock", YELLOW, "a 12 9 4.5 180 360;l 7.5 9 7.5 11;l 16.5 9 16.5 11;b 5 10.5 14 10 2.5"),
    ("mail", BLUE, "r 3 5 18 14 2.5;l 4 7 12 13 20 7"),
    ("mic", GREEN, "b 9 3 6 11.5 3;a 12 11.5 6 0 180;l 12 17.5 12 21;l 8.5 21 15.5 21"),
    ("mic-off", RED, "b 9 3 6 11.5 3;a 12 11.5 6 0 180;l 12 17.5 12 21;l 8.5 21 15.5 21;l 4 20 20 3"),
    ("moon", PURPLE, "m 12 12 8.5"),
    ("mouse", BLUE, "r 6.5 3 11 18 5.5;l 12 6.5 12 10"),
    ("music", PINK, "d 7 18 2.8;d 17 16 2.8;l 9.5 18 9.5 6 19.5 4 19.5 16"),
    ("next", BLUE, "p 5.5 5.5 5.5 18.5 15 12;b 16.3 5.5 2.4 13 1"),
    ("note", YELLOW, "l 14 20 5 20 4 19 4 5 5 4 19 4 20 5 20 14 14 20;l 8 9 16 9;l 8 13 12 13"),
    ("palette", PINK, "c 12 12 9;d 8 10 1.5;d 12 7.5 1.5;d 16 10 1.5;d 9 15 1.5"),
    ("paste", TEAL, "r 5 5 14 16 2.5;b 8.5 3 7 4 1.5;l 12 10.5 12 17;l 9.3 14.5 12 17.2 14.7 14.5"),
    ("pause", ORANGE, "b 6.5 5 4 14 1.2;b 13.5 5 4 14 1.2"),
    ("pencil", ORANGE, "l 4 20 5 15.5 16 4.5 19.5 8 8.5 19 4 20;l 13.5 7 17 10.5"),
    ("phone", GREEN, "r 7 2.5 10 19 2.5;l 10.8 18.3 13.2 18.3"),
    ("play", GREEN, "p 7 4.5 7 19.5 19.5 12"),
    ("power", RED, "a 12 13 7.8 -55 235;l 12 3.5 12 11.5"),
    ("prev", BLUE, "p 18.5 5.5 18.5 18.5 9 12;b 5.3 5.5 2.4 13 1"),
    ("printer", ORANGE, "l 7 8 7 3.5 17 3.5 17 8;r 3 8 18 9 2.5;r 7 14 10 6.5 1"),
    ("record", RED, "c 12 12 9;d 12 12 4.8"),
    ("repeat", TEAL, "l 4 11 4 9 6 7 19 7;l 16 4 19 7 16 10;l 20 13 20 15 18 17 5 17;l 8 14 5 17 8 20"),
    ("restart", ORANGE, "a 12 12.5 7.8 -20 270;p 12 0.8 12 8.6 17.5 4.7"),
    ("right", BLUE, "p 8 5 8 19 18 12"),
    ("rocket", ORANGE, "l 12 2.5 8 8 8 15 16 15 16 8 12 2.5;d 12 9.5 1.7;l 8 11 4.5 15.5 8 15;l 16 11 19.5 15.5 16 15;l 12 17.5 12 21.5"),
    ("route", TEAL, "c 5.5 6.5 2.3;c 18.5 17.5 2.3;l 8 6.5 13 6.5 13 17.5 16 17.5"),
    ("screen", CYAN, "r 3 4 18 12 2;l 12 16 12 20;l 8 20 16 20"),
    ("search", BLUE, "c 10.5 10.5 6.5;l 15.5 15.5 20.5 20.5"),
    ("share", CYAN, "r 3 5 18 13 2.5;l 12 15 12 8.5;l 9 11 12 8 15 11"),
    ("shuffle", TEAL, "l 3.5 7 7.5 7 15.5 17 20 17;l 3.5 17 7.5 17 15.5 7 20 7;l 17.5 4.5 20 7 17.5 9.5;l 17.5 14.5 20 17 17.5 19.5"),
    ("sliders", TEAL, "l 6 4 6 20;l 12 4 12 20;l 18 4 18 20;d 6 15 2.7;d 12 8 2.7;d 18 13 2.7"),
    ("snow", CYAN, "l 12 3 12 21;l 4.2 7.5 19.8 16.5;l 19.8 7.5 4.2 16.5"),
    ("star", YELLOW, "l 12 3 14.7 8.8 21 9.6 16.4 14 17.6 20.3 12 17.2 6.4 20.3 7.6 14 3 9.6 9.3 8.8 12 3"),
    ("stop", RED, "b 6 6 12 12 2"),
    ("sun", YELLOW, "d 12 12 4.4;l 12 2.5 12 5;l 12 19 12 21.5;l 2.5 12 5 12;l 19 12 21.5 12;l 5.3 5.3 7 7;l 17 17 18.7 18.7;l 5.3 18.7 7 17;l 17 7 18.7 5.3"),
    ("sunrise", ORANGE, "a 12 16 4.5 180 360;l 3 16 21 16;l 12 3.5 12 8.5;l 9.5 6 12 3.5 14.5 6;l 5 9 6.5 10.5;l 19 9 17.5 10.5;l 7 20 17 20"),
    ("sunset", ORANGE, "a 12 16 4.5 180 360;l 3 16 21 16;l 12 3.5 12 8.5;l 9.5 6 12 8.5 14.5 6;l 5 9 6.5 10.5;l 19 9 17.5 10.5;l 7 20 17 20"),
    ("terminal", GREEN, "r 3 4 18 16 2.5;l 7 9 10 12 7 15;l 12.5 15.5 16.5 15.5"),
    ("text", ORANGE, "l 5 8 5 5 19 5 19 8;l 12 5 12 19;l 9 19 15 19"),
    ("thermo", CYAN, "a 12 5 2.5 180 360;l 9.5 5 9.5 13.5;l 14.5 5 14.5 13.5;a 12 17 4.2 -55 235;d 12 17 1.8;l 12 9 12 16"),
    ("trash", RED, "l 4 6.5 20 6.5;l 9 6.5 9 3.5 15 3.5 15 6.5;l 6 6.5 7 20.5 17 20.5 18 6.5"),
    ("undo", ORANGE, "l 8 4.5 4 8.5 8 12.5;l 4 8.5 14 8.5;a 14 13.8 5.3 -90 90;l 14 19.1 8 19.1"),
    ("redo", ORANGE, "l 16 4.5 20 8.5 16 12.5;l 20 8.5 10 8.5;a 10 13.8 5.3 90 270;l 10 19.1 16 19.1"),
    ("users", PURPLE, "c 9 8.5 3.6;a 9 20.5 6.5 185 355;a 16.5 9 3 -110 110;a 16 20 5.5 -70 -5"),
    ("video", RED, "r 2.5 6.5 13 11 2.5;p 17 11 21.5 7.5 21.5 16.5 17 13"),
    ("volume", TEAL, "p 3.5 9.5 7 9.5 12 5 12 19 7 14.5 3.5 14.5;a 12 12 4.5 -45 45;a 12 12 8.5 -45 45"),
    ("volume-off", RED, "p 3.5 9.5 7 9.5 12 5 12 19 7 14.5 3.5 14.5;l 15.5 9.5 20.5 14.5;l 20.5 9.5 15.5 14.5"),
    ("wind", CYAN, "l 3 8 13 8;a 13 5.5 2.5 -180 90;l 3 12.5 18 12.5;a 18 15 2.5 -90 180;l 3 17 11 17"),
    ("wrench", ORANGE, "a 16 8 4.5 -10 280;l 12.8 11.2 4.5 19.5"),
];

/// Emoji and symbols people type into icon fields.
const GLYPHS: &[(&str, &str)] = &[
    ("🌙🌛🌜☾☽", "moon"),
    ("⏻⏼⭘", "power"),
    ("↻🔄⟳🔁", "restart"),
    ("✖✕❌✗", "cross"),
    ("⚡🌩", "bolt"),
    ("❄☃", "snow"),
    ("🔒🔐🔓", "lock"),
    ("🖥📺🖵", "screen"),
    ("💻", "laptop"),
    ("🛠🔧🔨🧰", "wrench"),
    ("🐙🔀🌿", "branch"),
    ("⚙", "gear"),
    ("✔✅✓", "check"),
    ("◀⬅←", "left"),
    ("▶➡→", "play"),
    ("■⏹", "stop"),
    ("⏸⏯", "pause"),
    ("⏭⏩", "next"),
    ("⏮⏪", "prev"),
    ("⏺🔴", "record"),
    ("📋", "clipboard"),
    ("✉📧📨📩📬", "mail"),
    ("🔇🔕", "volume-off"),
    ("🔊🔉🔈", "volume"),
    ("🎤🎙", "mic"),
    ("📷📸", "camera"),
    ("📹🎥🎬", "video"),
    ("🌐🌍🌎🌏", "globe"),
    ("📁📂🗂", "folder"),
    ("🏠🏡", "home"),
    ("🎵🎶♪♫🎹", "music"),
    ("🎧", "headphones"),
    ("🎮🕹", "game"),
    ("📝🗒📄", "note"),
    ("✏✎🖊", "pencil"),
    ("🔍🔎", "search"),
    ("⭐★🌟", "star"),
    ("❤♥💜", "heart"),
    ("🚀", "rocket"),
    ("💬🗨💭", "chat"),
    ("📅📆🗓", "agenda"),
    ("🗑", "trash"),
    ("📊📈📉", "chart"),
    ("🔔", "bell"),
    ("⏰", "alarm"),
    ("🕐⏱⌚", "clock"),
    ("⌨", "keyboard"),
    ("🖱", "mouse"),
    ("🖨", "printer"),
    ("🎨", "palette"),
    ("🖼", "image"),
    ("🔑🗝", "key"),
    ("☀🔆💡", "sun"),
    ("☁", "cloud"),
    ("👥👤", "users"),
    ("✋🖐", "hand"),
    ("📱", "phone"),
    ("🔗", "link"),
    ("💾", "disk"),
    ("✂", "cut"),
    ("🧪", "flask"),
    ("🛒", "cart"),
    ("💧", "drop"),
    ("🐱🤖😀🙂", "face"),
];

/// Words in a label or an action, most specific icon first. A word matches a token of the text
/// that starts with it.
const WORDS: &[(&str, &str)] = &[
    ("unmute", "volume"),
    ("mute", "volume-off"),
    ("deafen", "headphones"),
    ("mic", "mic"),
    ("микрофон", "mic"),
    ("camera", "camera"),
    ("cam", "camera"),
    ("webcam", "camera"),
    ("камера", "camera"),
    ("share", "share"),
    ("hand", "hand"),
    ("leave", "door"),
    ("exit", "door"),
    ("quit", "door"),
    ("end", "stop"),
    ("blank", "eye-off"),
    ("copy", "copy"),
    ("копир", "copy"),
    ("paste", "paste"),
    ("встав", "paste"),
    ("cut", "cut"),
    ("undo", "undo"),
    ("отмен", "undo"),
    ("redo", "redo"),
    ("save", "disk"),
    ("сохран", "disk"),
    ("find", "search"),
    ("search", "search"),
    ("поиск", "search"),
    ("delete", "trash"),
    ("remove", "trash"),
    ("reset", "restart"),
    ("restart", "restart"),
    ("reload", "restart"),
    ("refresh", "restart"),
    ("pause", "pause"),
    ("paused", "pause"),
    ("play", "play"),
    ("start", "play"),
    ("run", "play"),
    ("stop", "stop"),
    ("next", "next"),
    ("prev", "prev"),
    ("shuffle", "shuffle"),
    ("repeat", "repeat"),
    ("record", "record"),
    ("rec", "record"),
    ("live", "record"),
    ("stream", "video"),
    ("volume", "volume"),
    ("sound", "volume"),
    ("звук", "volume"),
    ("audio", "volume"),
    ("music", "music"),
    ("музык", "music"),
    ("spotify", "music"),
    ("chrome", "globe"),
    ("firefox", "globe"),
    ("msedge", "globe"),
    ("browser", "globe"),
    ("браузер", "globe"),
    ("web", "globe"),
    ("site", "globe"),
    ("http", "globe"),
    ("https", "globe"),
    ("github", "branch"),
    ("git", "branch"),
    ("terminal", "terminal"),
    ("терминал", "terminal"),
    ("wt", "terminal"),
    ("cmd", "terminal"),
    ("powershell", "terminal"),
    ("shell", "terminal"),
    ("files", "folder"),
    ("folder", "folder"),
    ("explorer", "folder"),
    ("downloads", "folder"),
    ("файл", "folder"),
    ("папк", "folder"),
    ("notepad", "note"),
    ("блокнот", "note"),
    ("notes", "note"),
    ("paint", "palette"),
    ("mspaint", "palette"),
    ("figma", "palette"),
    ("photoshop", "palette"),
    ("mail", "mail"),
    ("outlook", "mail"),
    ("почт", "mail"),
    ("telegram", "chat"),
    ("discord", "chat"),
    ("slack", "chat"),
    ("whatsapp", "chat"),
    ("chat", "chat"),
    ("teams", "users"),
    ("zoom", "video"),
    ("obs", "video"),
    ("video", "video"),
    ("steam", "game"),
    ("game", "game"),
    ("calc", "app"),
    ("calendar", "agenda"),
    ("code", "code"),
    ("vscode", "code"),
    ("api", "code"),
    ("build", "wrench"),
    ("lint", "check"),
    ("test", "flask"),
    ("deploy", "rocket"),
    ("release", "rocket"),
    ("server", "laptop"),
    ("lock", "lock"),
    ("sleep", "moon"),
    ("shutdown", "power"),
    ("screenshot", "camera"),
    ("screen", "screen"),
    ("display", "screen"),
    ("print", "printer"),
    ("date", "agenda"),
    ("time", "clock"),
    ("focus", "bell"),
    ("home", "home"),
    ("light", "sun"),
    ("greet", "chat"),
    ("hello", "chat"),
];

fn entry(name: &str) -> Option<&'static (&'static str, u32, &'static str)> {
    ICONS.iter().find(|i| i.0 == name)
}

/// The icon's own colour.
pub fn tint(name: &str) -> Option<Color> {
    entry(name).map(|i| Color::from_hex(i.1))
}

/// Icon for a typed emoji / symbol, or for an icon name.
pub fn from_glyph(glyph: &str) -> Option<&'static str> {
    let first = glyph.chars().next()?;
    GLYPHS
        .iter()
        .find(|(set, _)| set.contains(first))
        .map(|g| g.1)
        .or_else(|| entry(glyph.trim()).map(|i| i.0))
}

/// Icon guessed from the label first, then from the action behind it.
pub fn guess(label: &str, action: &str) -> Option<&'static str> {
    [label, action].iter().find_map(|text| {
        let text = text.to_lowercase();
        let tokens: Vec<&str> = text
            .split(|c: char| !c.is_alphanumeric())
            .filter(|t| !t.is_empty())
            .collect();
        tokens.iter().find_map(|t| {
            WORDS
                .iter()
                // short words must match whole, longer ones may be a stem ("recording")
                .find(|(w, _)| {
                    if w.chars().count() >= 4 {
                        t.starts_with(w)
                    } else {
                        t == w
                    }
                })
                .map(|w| w.1)
        })
    })
}

/// A stable colour for things without an icon (monogram tiles).
pub fn hashed_tint(text: &str) -> Color {
    const SET: [u32; 8] = [BLUE, TEAL, PURPLE, ORANGE, PINK, GREEN, YELLOW, CYAN];
    let h = text
        .bytes()
        .fold(7u32, |a, b| a.wrapping_mul(31).wrapping_add(u32::from(b)));
    Color::from_hex(SET[(h >> 3) as usize % SET.len()])
}

/// Draw icon `name` centred on `(cx, cy)` in a `size` square; `false` when there is no such icon.
pub fn draw(name: &str, cx: f32, cy: f32, size: f32, col: Color) -> bool {
    let Some(icon) = entry(name) else {
        return false;
    };
    let k = size / 24.0;
    let t = 2.0 * k;
    let (ox, oy) = (cx - size / 2.0, cy - size / 2.0);
    for shape in icon.2.split(';') {
        let (op, rest) = shape.split_at(1);
        let mut v = [0.0f32; 32];
        let mut n = 0;
        for (slot, word) in v.iter_mut().zip(rest.split_ascii_whitespace()) {
            *slot = word.parse().unwrap_or(0.0);
            n += 1;
        }
        let v = &v[..n];
        let at = |i: usize| vec2(ox + v[i * 2] * k, oy + v[i * 2 + 1] * k);
        match op {
            "l" => stroke(n / 2, at, t, col),
            "p" => {
                for i in 1..(n / 2).saturating_sub(1) {
                    draw_triangle(at(0), at(i), at(i + 1), col);
                }
            }
            "c" => arc(
                at(0).x,
                at(0).y,
                v[2] * k,
                t,
                0.0,
                std::f32::consts::TAU,
                col,
            ),
            "d" => circle(at(0).x, at(0).y, v[2] * k, col),
            "a" => arc(
                at(0).x,
                at(0).y,
                v[2] * k,
                t,
                v[3].to_radians(),
                v[4].to_radians(),
                col,
            ),
            "b" => rounded_rect(
                Rect::new(at(0).x, at(0).y, v[2] * k, v[3] * k),
                v[4] * k,
                col,
            ),
            "r" => outline(at(0).x, at(0).y, v[2] * k, v[3] * k, v[4] * k, t, col),
            "m" => crescent(at(0).x, at(0).y, v[2] * k, col),
            _ => {}
        }
    }
    true
}

fn stroke(n: usize, at: impl Fn(usize) -> Vec2, t: f32, col: Color) {
    for i in 0..n {
        let a = at(i);
        circle(a.x, a.y, t / 2.0, col);
        if i + 1 < n {
            let b = at(i + 1);
            draw_line(a.x, a.y, b.x, b.y, t, col);
        }
    }
}

fn outline(x: f32, y: f32, w: f32, h: f32, r: f32, t: f32, col: Color) {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (x1, y1) = (x + w, y + h);
    draw_line(x + r, y, x1 - r, y, t, col);
    draw_line(x + r, y1, x1 - r, y1, t, col);
    draw_line(x, y + r, x, y1 - r, t, col);
    draw_line(x1, y + r, x1, y1 - r, t, col);
    for (cx, cy, a) in [
        (x1 - r, y1 - r, 0.0),
        (x + r, y1 - r, FRAC_PI_2),
        (x + r, y + r, PI),
        (x1 - r, y + r, PI + FRAC_PI_2),
    ] {
        crate::ui::style::fill_arc(cx, cy, r, t, a, a + FRAC_PI_2, col);
    }
}

/// Crescent: the strip between a big arc and a flatter one with the same ends.
pub fn crescent(cx: f32, cy: f32, r: f32, col: Color) {
    use std::f32::consts::PI;
    const N: usize = 32;
    let (a0, a1) = (0.05 * PI, 1.45 * PI);
    let end = |a: f32| vec2(cx + r * a.cos(), cy + r * a.sin());
    let (p0, p1) = (end(a0), end(a1));
    let out = vec2(cx, cy) - (p0 + p1) / 2.0;
    let at = |i: usize| {
        let f = i as f32 / N as f32;
        (
            end(a0 + (a1 - a0) * f),
            p0 + (p1 - p0) * f + out * 1.6 * (PI * f).sin(),
        )
    };
    for i in 0..N {
        let ((o0, i0), (o1, i1)) = (at(i), at(i + 1));
        draw_triangle(o0, i0, o1, col);
        draw_triangle(i0, o1, i1, col);
    }
}

/// Background of a tinted tile: `col` laid over `base`, opaque (no dark corners).
pub fn tile_fill(base: Color, col: Color, amount: f32) -> Color {
    let mix = |b: f32, t: f32| b * (1.0 - amount) + t * amount;
    Color::new(
        mix(base.r, col.r),
        mix(base.g, col.g),
        mix(base.b, col.b),
        1.0,
    )
}

/// First letter of `label` in a coloured disc, for tiles nobody gave an icon.
pub fn monogram(
    fonts: &crate::ui::text::Fonts,
    label: &str,
    cx: f32,
    cy: f32,
    size: f32,
    col: Color,
) {
    use crate::ui::text::Weight;
    let Some(ch) = label.chars().find(|c| c.is_alphanumeric()) else {
        return;
    };
    let ch: String = ch.to_uppercase().collect();
    let ts = size * 0.62;
    circle(cx, cy, size / 2.0, Color::new(col.r, col.g, col.b, 0.28));
    fonts.draw_fit(&ch, cx, cy + ts * 0.36, ts, size, 0.5, Weight::Bold, col);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tables_point_at_real_icons() {
        for (_, name) in GLYPHS.iter().chain(WORDS) {
            assert!(entry(name).is_some(), "{name}");
        }
    }

    #[test]
    fn shapes_are_well_formed() {
        for (name, _, shapes) in ICONS {
            for s in shapes.split(';') {
                let (op, rest) = s.split_at(1);
                let v: Vec<f32> = rest
                    .split_ascii_whitespace()
                    .map(|w| w.parse().unwrap_or_else(|_| panic!("{name}: {s}")))
                    .collect();
                let ok = match op {
                    "l" | "p" => v.len() >= 4 && v.len().is_multiple_of(2) && v.len() <= 32,
                    "r" | "b" | "a" => v.len() == 5,
                    "c" | "d" | "m" => v.len() == 3,
                    _ => false,
                };
                assert!(ok, "{name}: {s}");
            }
        }
    }

    #[test]
    fn guesses() {
        assert_eq!(guess("Mute", "keys:ctrl+m"), Some("volume-off"));
        assert_eq!(guess("Mic \u{b7} live", ""), Some("mic"));
        assert_eq!(guess("Work", "open:https://example.com"), Some("globe"));
        assert_eq!(guess("Блокнот", ""), Some("note"));
        assert_eq!(guess("Weekend", ""), None);
        assert_eq!(from_glyph("🌙"), Some("moon"));
        assert_eq!(from_glyph("rocket"), Some("rocket"));
        assert_eq!(from_glyph(""), None);
    }
}
