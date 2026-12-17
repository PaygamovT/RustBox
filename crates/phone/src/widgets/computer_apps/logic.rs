//! Pure helpers of the computer-apps widgets (no drawing).

use serde_json::Value;

/// `61000` -> `01:01`, `3_725_000` -> `1:02:05`.
pub fn fmt_hms(ms: u64) -> String {
    let s = ms / 1000;
    let (h, m, sec) = (s / 3600, (s / 60) % 60, s % 60);
    if h > 0 {
        format!("{h}:{m:02}:{sec:02}")
    } else {
        format!("{m:02}:{sec:02}")
    }
}

/// `45` -> `45 s ago`, `600` -> `10 min ago`, `7300` -> `2 h ago`, `200000` -> `2 d ago`.
pub fn ago(secs: u64) -> String {
    match secs {
        0..=59 => format!("{secs} s ago"),
        60..=3599 => format!("{} min ago", secs / 60),
        3600..=86399 => format!("{} h ago", secs / 3600),
        _ => format!("{} d ago", secs / 86400),
    }
}

/// What to say instead of a Discord widget when the feed is not `ok`.
pub fn discord_message(d: &Value) -> Option<String> {
    let err = d["error"].as_str().unwrap_or("");
    Some(match d["state"].as_str().unwrap_or("starting") {
        "ok" => return None,
        "no_credentials" => format!("Discord is not set up. {err}"),
        "no_app" => "Discord is not running on the PC".into(),
        "needs_approval" => "Approve the connection in the Discord app on the PC".into(),
        "declined" => "The connection was declined in Discord".into(),
        "error" => format!("Discord: {err}"),
        _ => "Connecting to Discord...".into(),
    })
}

/// Index of the ticker entry shown at `time` seconds: a new one every `period` seconds, shifted by
/// `skip` taps on "next".
pub fn ticker_index(time: f64, period: f64, len: usize, skip: usize) -> usize {
    if len == 0 {
        return 0;
    }
    ((time / period.max(0.5)).floor() as usize + skip) % len
}

/// Games to show: favorites first (in the given order; entries are app ids or names, matched
/// case-insensitively), then the feed's order (most recently played first), `limit` at most.
pub fn order_games(games: &[Value], favorites: &[String], only_favorites: bool, limit: usize) -> Vec<Value> {
    let is_fav = |g: &Value| -> Option<usize> {
        let name = g["name"].as_str().unwrap_or("").to_lowercase();
        let id = g["appid"].as_u64().map(|i| i.to_string()).unwrap_or_default();
        favorites.iter().position(|f| {
            let f = f.trim().to_lowercase();
            !f.is_empty() && (f == name || f == id)
        })
    };
    let mut fav: Vec<(usize, &Value)> = games.iter().filter_map(|g| is_fav(g).map(|i| (i, g))).collect();
    fav.sort_by_key(|(i, _)| *i);
    let mut out: Vec<Value> = fav.into_iter().map(|(_, g)| g.clone()).collect();
    if !only_favorites {
        out.extend(games.iter().filter(|g| is_fav(g).is_none()).cloned());
    }
    out.truncate(limit.clamp(1, 60));
    out
}

/// Rows of a grid that fits `n` tiles into `cols` columns.
pub fn grid_rows(n: usize, cols: usize) -> usize {
    n.div_ceil(cols.max(1))
}

/// Does the "on air" light burn for this source? `mic`/`camera`/`obs`/`push` are the readings.
pub fn onair_on(source: &str, mic: bool, camera: bool, obs: bool, push: bool) -> bool {
    match source {
        "mic" => mic,
        "camera" => camera,
        "obs" => obs,
        "push" => push,
        _ => mic || camera || obs || push,
    }
}

/// Colour class of an FPS number: `0` bad, `1` ok, `2` good.
pub fn fps_class(fps: f64) -> u8 {
    if fps >= 55.0 {
        2
    } else if fps >= 30.0 {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn durations_and_ages() {
        assert_eq!(fmt_hms(61_000), "01:01");
        assert_eq!(fmt_hms(3_725_000), "1:02:05");
        assert_eq!(ago(45), "45 s ago");
        assert_eq!(ago(600), "10 min ago");
        assert_eq!(ago(7300), "2 h ago");
        assert_eq!(ago(200_000), "2 d ago");
    }

    #[test]
    fn discord_states_have_messages() {
        assert!(discord_message(&json!({ "state": "ok" })).is_none());
        assert!(discord_message(&json!({ "state": "no_app" })).unwrap().contains("not running"));
        assert!(discord_message(&json!({ "state": "no_credentials", "error": "store the id" })).unwrap().contains("store the id"));
        assert!(discord_message(&json!({})).unwrap().contains("Connecting"));
    }

    #[test]
    fn ticker_cycles_and_skips() {
        assert_eq!(ticker_index(0.0, 4.0, 3, 0), 0);
        assert_eq!(ticker_index(4.1, 4.0, 3, 0), 1);
        assert_eq!(ticker_index(4.1, 4.0, 3, 2), 0);
        assert_eq!(ticker_index(99.0, 4.0, 0, 5), 0);
    }

    #[test]
    fn favorites_come_first_in_their_order() {
        let g: Vec<Value> = [(1, "Alpha"), (2, "Beta"), (3, "Gamma"), (4, "Delta")]
            .iter()
            .map(|(i, n)| json!({ "appid": i, "name": n }))
            .collect();
        let names = |v: Vec<Value>| v.iter().map(|g| g["name"].as_str().unwrap().to_string()).collect::<Vec<_>>();
        assert_eq!(names(order_games(&g, &["gamma".into(), "2".into()], false, 10)), ["Gamma", "Beta", "Alpha", "Delta"]);
        assert_eq!(names(order_games(&g, &["gamma".into(), "2".into()], true, 10)), ["Gamma", "Beta"]);
        assert_eq!(names(order_games(&g, &[], false, 2)), ["Alpha", "Beta"]);
        assert_eq!(order_games(&g, &[], false, 0).len(), 1, "limit is at least 1");
    }

    #[test]
    fn onair_sources() {
        assert!(onair_on("both", false, true, false, false));
        assert!(!onair_on("mic", false, true, true, true));
        assert!(onair_on("push", false, false, false, true));
        assert!(!onair_on("both", false, false, false, false));
        assert_eq!(grid_rows(5, 2), 3);
        assert_eq!(fps_class(144.0), 2);
        assert_eq!(fps_class(20.0), 0);
    }
}
