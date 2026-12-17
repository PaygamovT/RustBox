//! LRC parsing, lyrics cache and the LRCLIB lookup (only when the widget turns it on).

use anyhow::{bail, Result};
use serde_json::{json, Value};

use crate::platform::HttpClient;

/// Percent-encode a query value.
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Timed lines `(ms, text)` sorted by time. Lines without a stamp are ignored; one line may carry
/// several stamps (`[00:10.00][00:50.00]chorus`).
pub fn parse_lrc(text: &str) -> Vec<(i64, String)> {
    let mut out = Vec::new();
    for line in text.lines() {
        let mut rest = line.trim();
        let mut stamps = Vec::new();
        while let Some(r) = rest.strip_prefix('[') {
            let Some(end) = r.find(']') else { break };
            match parse_stamp(&r[..end]) {
                Some(ms) => stamps.push(ms),
                None => break, // tags like [ar:Artist]
            }
            rest = r[end + 1..].trim_start();
        }
        for ms in stamps {
            out.push((ms, rest.trim().to_string()));
        }
    }
    out.sort_by_key(|(t, _)| *t);
    out
}

fn parse_stamp(s: &str) -> Option<i64> {
    let (m, rest) = s.split_once(':')?;
    let m: i64 = m.trim().parse().ok()?;
    let (sec, frac) = match rest.split_once('.') {
        Some((a, b)) => (a, b),
        None => (rest, "0"),
    };
    let sec: i64 = sec.trim().parse().ok()?;
    let digits: String = frac.chars().take(3).collect();
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let ms: i64 = format!("{digits:0<3}").parse().ok()?;
    Some(m * 60_000 + sec * 1000 + ms)
}

/// What the lyrics feed says about the current track.
pub fn lyrics_value(json: &Value) -> Value {
    let synced = json["syncedLyrics"].as_str().map(parse_lrc).unwrap_or_default();
    let plain: Vec<String> = json["plainLyrics"]
        .as_str()
        .map(|p| p.lines().map(|l| l.trim().to_string()).collect())
        .unwrap_or_default();
    json!({
        "found": !synced.is_empty() || plain.iter().any(|l| !l.is_empty()),
        "instrumental": json["instrumental"].as_bool().unwrap_or(false),
        "synced": synced.iter().map(|(t, s)| json!([t, s])).collect::<Vec<_>>(),
        "plain": plain,
    })
}

/// Ask LRCLIB for one track. `Ok(None)` = not found.
pub fn lookup(http: &HttpClient, title: &str, artist: &str, album: &str, dur_s: Option<i64>) -> Result<Option<Value>> {
    if title.trim().is_empty() {
        bail!("no track");
    }
    let mut url = format!(
        "https://lrclib.net/api/get?track_name={}&artist_name={}",
        url_encode(title),
        url_encode(artist)
    );
    if !album.is_empty() {
        url.push_str(&format!("&album_name={}", url_encode(album)));
    }
    if let Some(d) = dur_s.filter(|d| *d > 0) {
        url.push_str(&format!("&duration={d}"));
    }
    match http.get_json(&url, &[]) {
        Ok(v) => Ok(Some(lyrics_value(&v))),
        Err(e) if e.to_string().contains("404") => Ok(None),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lrc_lines_and_tags() {
        let l = parse_lrc("[ar:X]\n[00:12.50]Hello\n[01:02.5][00:01]Two stamps\nplain");
        assert_eq!(
            l,
            vec![
                (1000, "Two stamps".to_string()),
                (12_500, "Hello".to_string()),
                (62_500, "Two stamps".to_string())
            ]
        );
    }

    #[test]
    fn encodes_and_builds_value() {
        assert_eq!(url_encode("a b&é"), "a%20b%26%C3%A9");
        let v = lyrics_value(&json!({"syncedLyrics": "[00:01.00]x", "plainLyrics": "x"}));
        assert_eq!(v["found"], true);
        assert_eq!(v["synced"][0], json!([1000, "x"]));
        let none = lyrics_value(&json!({"instrumental": true}));
        assert_eq!(none["found"], false);
    }
}
