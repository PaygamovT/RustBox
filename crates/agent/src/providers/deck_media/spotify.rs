//! Spotify Web API: queue, library, playlists and "save the current track". Credentials are two secret
//! *names*: the token secret holds a refresh token (when the client-id secret exists, it is exchanged
//! for short-lived access tokens, which stay in memory) or directly an access token.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use super::http::{enc, secret, Body, Http, Reply};
use super::{base64, jpeg_thumb, opt_bool, opt_lines, opt_str, require_kind, Throttle};
use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry, SecretStore};
use crate::providers::web_accounts::net::secret as opt_secret;

const API: &str = "https://api.spotify.com/v1";
const TOKEN_URL: &str = "https://accounts.spotify.com/api/token";
const QUEUE_MAX: usize = 20;
const COVER_BUDGET: Duration = Duration::from_secs(4);
const WRITE_GAP: Duration = Duration::from_millis(300);

#[derive(Default)]
struct Lib {
    /// Ids of the playlists the last library feed listed (plus `liked`).
    playlists: Vec<String>,
    open: Option<String>,
    /// URIs of the tracks shown for `open`.
    tracks: Vec<String>,
}

pub struct Spotify {
    http: Http,
    api: String,
    token_url: String,
    /// `token secret name` -> (refresh token it came from, access token, expiry)
    access: Mutex<HashMap<String, (String, String, Instant)>>,
    covers: Mutex<HashMap<String, String>>,
    queue: Mutex<Vec<String>>,
    lib: Mutex<Lib>,
    gap: Throttle,
}

/// The two secret names a widget (or a feed parameter) carries.
#[derive(Debug, Clone, PartialEq)]
pub struct Auth {
    pub token: String,
    pub client: String,
}

impl Auth {
    fn of(w: &Widget) -> Auth {
        Auth { token: opt_str(w, "token").into(), client: opt_str(w, "client").into() }
    }

    fn from_param(p: Option<&str>) -> Result<(Auth, Vec<String>)> {
        let p = p.ok_or_else(|| anyhow!("the widget is not set up"))?;
        let v: Vec<String> = p.split('|').map(String::from).collect();
        if v.len() < 2 || v[0].is_empty() {
            bail!("set the Spotify token secret in the widget options");
        }
        Ok((Auth { token: v[0].clone(), client: v[1].clone() }, v[2..].to_vec()))
    }
}

fn friendly_error(status: u16, body: &[u8]) -> String {
    let v: Value = serde_json::from_slice(body).unwrap_or(Value::Null);
    let reason = v["error"]["reason"].as_str().unwrap_or("");
    let msg = v["error"]["message"].as_str().unwrap_or("");
    if reason == "NO_ACTIVE_DEVICE" || (status == 404 && msg.to_ascii_lowercase().contains("device")) {
        return "Spotify has no active device: start playback in Spotify first".into();
    }
    match (status, reason) {
        (_, "PREMIUM_REQUIRED") => "Spotify Premium is needed to control playback".into(),
        (401, _) => "Spotify rejected the token: connect again".into(),
        (403, _) => format!("Spotify refused: {}", if msg.is_empty() { "missing permission (scope)" } else { msg }),
        (429, _) => "Spotify is rate limiting requests".into(),
        _ => format!("Spotify answered HTTP {status}{}", if msg.is_empty() { String::new() } else { format!(": {msg}") }),
    }
}

/// Context uri from a pasted playlist/album link, uri or bare id (`playlist` assumed).
pub fn parse_context(s: &str) -> Option<String> {
    let s = s.trim();
    let valid_id = |id: &str| (5..=40).contains(&id.len()) && id.chars().all(|c| c.is_ascii_alphanumeric());
    let ok_kind = |k: &str| ["playlist", "album", "artist"].contains(&k);
    if let Some(rest) = s.strip_prefix("spotify:") {
        let (k, id) = rest.split_once(':')?;
        return (ok_kind(k) && valid_id(id)).then(|| format!("spotify:{k}:{id}"));
    }
    if let Some(rest) = s.strip_prefix("https://open.spotify.com/") {
        let path = rest.split(['?', '#']).next()?;
        let mut it = path.split('/').filter(|p| !p.is_empty());
        let mut k = it.next()?;
        if k.starts_with("intl-") {
            k = it.next()?;
        }
        let id = it.next()?;
        return (ok_kind(k) && valid_id(id)).then(|| format!("spotify:{k}:{id}"));
    }
    valid_id(s).then(|| format!("spotify:playlist:{s}"))
}

/// One `Name|link` line of the playlists widget (`None` when it holds no usable link).
pub fn parse_playlist_line(line: &str) -> Option<(String, String)> {
    let (name, link) = line.split_once('|').map_or((None, line), |(n, r)| (Some(n.trim()), r));
    let uri = parse_context(link)?;
    let name = name
        .filter(|n| !n.is_empty())
        .map_or_else(|| uri.rsplit(':').next().unwrap_or("").to_string(), String::from);
    Some((name, uri))
}

fn track_json(t: &Value) -> Option<Value> {
    let uri = t["uri"].as_str()?;
    let kind = t["type"].as_str().unwrap_or("track");
    if kind != "track" && kind != "episode" {
        return None;
    }
    let artist = if kind == "episode" {
        t["show"]["name"].as_str().unwrap_or("").to_string()
    } else {
        t["artists"]
            .as_array()
            .map(|a| a.iter().filter_map(|x| x["name"].as_str()).collect::<Vec<_>>().join(", "))
            .unwrap_or_default()
    };
    let images = if kind == "episode" { &t["images"] } else { &t["album"]["images"] };
    Some(json!({
        "id": t["id"].as_str().unwrap_or(""), "uri": uri, "name": t["name"].as_str().unwrap_or(""),
        "artist": artist, "album": t["album"]["name"].as_str().unwrap_or(""),
        "dur_ms": t["duration_ms"].as_i64().unwrap_or(0), "image": small_image(images),
    }))
}

/// URL of the smallest image that is at least 64 px wide (images come biggest first).
fn small_image(images: &Value) -> Value {
    let arr = images.as_array().cloned().unwrap_or_default();
    let pick = arr.iter().rev().find(|i| i["width"].as_i64().unwrap_or(64) >= 64).or_else(|| arr.first());
    pick.and_then(|i| i["url"].as_str()).map_or(Value::Null, |u| json!(u))
}

impl Spotify {
    pub fn new(api: &str, token_url: &str) -> Spotify {
        Spotify {
            http: Http::new(Duration::from_secs(5)),
            api: api.trim_end_matches('/').into(),
            token_url: token_url.into(),
            access: Mutex::default(),
            covers: Mutex::default(),
            queue: Mutex::default(),
            lib: Mutex::default(),
            gap: Throttle::default(),
        }
    }

    fn token(&self, secrets: &Arc<dyn SecretStore>, a: &Auth) -> Result<String> {
        let tok = secret(secrets, &a.token)?;
        let Some(client) = opt_secret(secrets, &a.client) else { return Ok(tok) };
        {
            let g = self.access.lock().unwrap_or_else(|e| e.into_inner());
            if let Some((refresh, access, exp)) = g.get(&a.token) {
                if *refresh == tok && *exp > Instant::now() + Duration::from_secs(60) {
                    return Ok(access.clone());
                }
            }
        }
        let form = format!("grant_type=refresh_token&refresh_token={}&client_id={}", enc(&tok), enc(&client));
        let r = self.http.send("POST", &self.token_url, None, &[], Body::Form(&form))?;
        if r.status != 200 {
            bail!("Spotify did not accept the refresh token (HTTP {}): connect again", r.status);
        }
        let v = r.json()?;
        let access = v["access_token"].as_str().ok_or_else(|| anyhow!("Spotify sent no access token"))?.to_string();
        let ttl = v["expires_in"].as_u64().unwrap_or(3600);
        let mut refresh = tok;
        if let Some(new) = v["refresh_token"].as_str().filter(|n| !n.is_empty() && *n != refresh) {
            // Spotify may rotate the refresh token: keep the new one
            if secrets.set(&a.token, Some(new.to_string())).is_ok() {
                refresh = new.to_string();
            }
        }
        self.access
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(a.token.clone(), (refresh, access.clone(), Instant::now() + Duration::from_secs(ttl)));
        Ok(access)
    }

    fn forget(&self, a: &Auth) {
        self.access.lock().unwrap_or_else(|e| e.into_inner()).remove(&a.token);
    }

    /// API call with the token; one retry after a 401 (the access token may have expired early).
    fn call(&self, secrets: &Arc<dyn SecretStore>, a: &Auth, method: &str, path: &str, body: Body) -> Result<Reply> {
        let url = format!("{}{path}", self.api);
        let mut retried = false;
        loop {
            let t = self.token(secrets, a)?;
            let b = match &body {
                Body::None => Body::None,
                Body::Json(v) => Body::Json(v),
                Body::Form(f) => Body::Form(f),
            };
            let r = self.http.send(method, &url, Some(&t), &[], b)?;
            if r.status == 401 && !retried && opt_secret(secrets, &a.client).is_some() {
                retried = true;
                self.forget(a);
                continue;
            }
            return if (200..300).contains(&r.status) { Ok(r) } else { Err(anyhow!(friendly_error(r.status, &r.body))) };
        }
    }

    fn get_json(&self, secrets: &Arc<dyn SecretStore>, a: &Auth, path: &str) -> Result<Value> {
        self.call(secrets, a, "GET", path, Body::None)?.json()
    }

    fn image_allowed(&self, url: &str) -> bool {
        let host_of = |u: &str| u.split("://").nth(1).map(|r| r.split(['/', '?']).next().unwrap_or("").to_ascii_lowercase());
        let Some(h) = host_of(url) else { return false };
        let name = h.split(':').next().unwrap_or("");
        let cdn = url.starts_with("https://") && (name.ends_with(".scdn.co") || name.ends_with(".spotifycdn.com"));
        cdn || host_of(&self.api) == Some(h)
    }

    /// Thumbnails of `items` (`(key, url)`), cached by url, fetched within a time budget.
    fn covers(&self, items: &[(String, String)]) -> Value {
        let start = Instant::now();
        let mut out = serde_json::Map::new();
        for (key, url) in items {
            if out.contains_key(key) || !self.image_allowed(url) {
                continue;
            }
            let hit = self.covers.lock().unwrap_or_else(|e| e.into_inner()).get(url).cloned();
            let b64 = match hit {
                Some(b) => Some(b),
                None if start.elapsed() < COVER_BUDGET => self
                    .http
                    .get(url, None, &[])
                    .ok()
                    .filter(|r| r.status == 200 && r.body.len() < 1_000_000)
                    .and_then(|r| jpeg_thumb(&r.body, 96))
                    .map(|j| base64(&j)),
                None => None,
            };
            if let Some(b) = b64 {
                let mut c = self.covers.lock().unwrap_or_else(|e| e.into_inner());
                if c.len() > 300 {
                    c.clear();
                }
                c.insert(url.clone(), b.clone());
                out.insert(key.clone(), json!(b));
            }
        }
        Value::Object(out)
    }

    fn cover_items(tracks: &[Value]) -> Vec<(String, String)> {
        tracks
            .iter()
            .filter_map(|t| Some((t["id"].as_str()?.to_string(), t["image"].as_str()?.to_string())))
            .collect()
    }

    // ------------------------------------------------------------ feeds

    pub fn queue_feed(&self, secrets: &Arc<dyn SecretStore>, param: Option<&str>) -> Result<Value> {
        let (a, rest) = Auth::from_param(param)?;
        let covers = rest.first().is_none_or(|c| c != "false");
        let q = self.call(secrets, &a, "GET", "/me/player/queue", Body::None)?.json()?;
        let player = self
            .call(secrets, &a, "GET", "/me/player", Body::None)
            .and_then(|r| r.json())
            .unwrap_or(Value::Null);
        let playing = track_json(&q["currently_playing"]);
        let queue: Vec<Value> = q["queue"]
            .as_array()
            .map(|a| a.iter().filter_map(track_json).take(QUEUE_MAX).collect())
            .unwrap_or_default();
        {
            let mut uris: Vec<String> = playing
                .iter()
                .chain(queue.iter())
                .filter_map(|t| t["uri"].as_str().map(String::from))
                .collect();
            uris.dedup();
            *self.queue.lock().unwrap_or_else(|e| e.into_inner()) = uris;
        }
        let all: Vec<Value> = playing.iter().cloned().chain(queue.iter().cloned()).collect();
        Ok(json!({
            "connected": true, "playing": playing, "queue": queue,
            "is_playing": player["is_playing"].as_bool().unwrap_or(false),
            "device": player["device"]["name"],
            "covers": if covers { self.covers(&Self::cover_items(&all)) } else { json!({}) },
        }))
    }

    pub fn now_feed(&self, secrets: &Arc<dyn SecretStore>, param: Option<&str>) -> Result<Value> {
        let (a, _) = Auth::from_param(param)?;
        let v = self
            .call(secrets, &a, "GET", "/me/player/currently-playing?additional_types=track", Body::None)?
            .json()?;
        let track = track_json(&v["item"]);
        let id = track.as_ref().and_then(|t| t["id"].as_str()).filter(|i| !i.is_empty()).map(String::from);
        let saved = match (&id, v["currently_playing_type"].as_str()) {
            (Some(id), Some("track")) => self
                .get_json(secrets, &a, &format!("/me/tracks/contains?ids={}", enc(id)))
                .ok()
                .and_then(|c| c[0].as_bool()),
            _ => None,
        };
        Ok(json!({
            "connected": true, "track": track, "saved": saved,
            "is_playing": v["is_playing"].as_bool().unwrap_or(false),
            "context": v["context"]["uri"],
        }))
    }

    pub fn lib_feed(&self, secrets: &Arc<dyn SecretStore>, param: Option<&str>) -> Result<Value> {
        let (a, rest) = Auth::from_param(param)?;
        let covers = rest.first().is_none_or(|c| c != "false");
        let pl = self.get_json(secrets, &a, "/me/playlists?limit=30")?;
        let liked_total = self
            .get_json(secrets, &a, "/me/tracks?limit=1")
            .map(|v| v["total"].as_i64().unwrap_or(0))
            .unwrap_or(0);
        let mut playlists = vec![json!({ "id": "liked", "name": "Liked Songs", "total": liked_total, "image": null })];
        for p in pl["items"].as_array().cloned().unwrap_or_default() {
            let Some(id) = p["id"].as_str() else { continue };
            playlists.push(json!({
                "id": id, "name": p["name"].as_str().unwrap_or(""), "total": p["tracks"]["total"].as_i64().unwrap_or(0),
                "image": small_image(&p["images"]),
            }));
        }
        let open = {
            let mut l = self.lib.lock().unwrap_or_else(|e| e.into_inner());
            l.playlists = playlists.iter().filter_map(|p| p["id"].as_str().map(String::from)).collect();
            l.open.clone()
        };
        let mut tracks = Vec::new();
        let mut open_json = Value::Null;
        if let Some(id) = open.filter(|id| playlists.iter().any(|p| p["id"] == id.as_str())) {
            let path = if id == "liked" {
                "/me/tracks?limit=50".to_string()
            } else {
                format!("/playlists/{}/tracks?limit=50&additional_types=track", enc(&id))
            };
            let v = self.get_json(secrets, &a, &path)?;
            tracks = v["items"]
                .as_array()
                .map(|a| a.iter().filter_map(|i| track_json(&i["track"])).collect())
                .unwrap_or_default();
            let name = playlists
                .iter()
                .find(|p| p["id"] == id.as_str())
                .map_or("", |p| p["name"].as_str().unwrap_or(""));
            open_json = json!({ "id": id, "name": name, "tracks": tracks });
            self.lib.lock().unwrap_or_else(|e| e.into_inner()).tracks =
                tracks.iter().filter_map(|t| t["uri"].as_str().map(String::from)).collect();
        } else {
            let mut l = self.lib.lock().unwrap_or_else(|e| e.into_inner());
            l.open = None;
            l.tracks.clear();
        }
        let covers_json = if covers {
            let mut items = Self::cover_items(&tracks);
            items.extend(
                playlists
                    .iter()
                    .filter_map(|p| Some((format!("pl:{}", p["id"].as_str()?), p["image"].as_str()?.to_string()))),
            );
            self.covers(&items)
        } else {
            json!({})
        };
        Ok(json!({ "connected": true, "playlists": playlists, "open": open_json, "covers": covers_json }))
    }

    // ------------------------------------------------------------ actions

    fn action(&self, ctx: &ProviderCtx, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        let a = Auth::of(w);
        let s = &ctx.secrets;
        let write = |what: &str| self.gap.check(&format!("{}:{what}", w.id), WRITE_GAP);
        match action {
            "spotify.open" => {
                require_kind(w, &["spotify-library"])?;
                let id = args["id"].as_str().unwrap_or("");
                let mut l = self.lib.lock().unwrap_or_else(|e| e.into_inner());
                if id.is_empty() {
                    l.open = None;
                } else if l.playlists.iter().any(|p| p == id) {
                    l.open = Some(id.to_string());
                } else {
                    bail!("that playlist is not in the list");
                }
                Ok(Value::Null)
            }
            "spotify.play" => {
                require_kind(w, &["media-queue", "spotify-library"])?;
                write("play")?;
                let uri = args["uri"].as_str().unwrap_or("");
                let body = if w.kind == "media-queue" {
                    if !self.queue.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|u| u == uri) {
                        bail!("that track is not in the queue any more");
                    }
                    json!({ "uris": [uri] })
                } else {
                    let l = self.lib.lock().unwrap_or_else(|e| e.into_inner());
                    let Some(idx) = l.tracks.iter().position(|u| u == uri) else {
                        bail!("that track is not in the list any more")
                    };
                    match l.open.as_deref() {
                        Some("liked") => json!({ "uris": l.tracks[idx..].iter().take(50).collect::<Vec<_>>() }),
                        Some(id) => json!({ "context_uri": format!("spotify:playlist:{id}"), "offset": { "uri": uri } }),
                        None => bail!("open a playlist first"),
                    }
                };
                self.call(s, &a, "PUT", "/me/player/play", Body::Json(&body))?;
                Ok(Value::Null)
            }
            "spotify.control" => {
                require_kind(w, &["media-queue"])?;
                if !opt_bool(w, "controls", true) {
                    bail!("the player buttons are switched off");
                }
                write("control")?;
                match args["op"].as_str().unwrap_or("") {
                    "next" => self.call(s, &a, "POST", "/me/player/next", Body::None)?,
                    "prev" => self.call(s, &a, "POST", "/me/player/previous", Body::None)?,
                    "play_pause" => {
                        let st = self.get_json(s, &a, "/me/player").unwrap_or(Value::Null);
                        let path = if st["is_playing"].as_bool().unwrap_or(false) {
                            "/me/player/pause"
                        } else {
                            "/me/player/play"
                        };
                        self.call(s, &a, "PUT", path, Body::None)?
                    }
                    other => bail!("unknown operation '{other}'"),
                };
                Ok(Value::Null)
            }
            "spotify.playlist" => {
                require_kind(w, &["playlists"])?;
                write("playlist")?;
                // the index counts the widget's non-empty lines, like the phone does
                let lines = opt_lines(w, "items");
                let i = args["index"].as_u64().unwrap_or(u64::MAX) as usize;
                let (_, uri) = lines
                    .get(i)
                    .and_then(|l| parse_playlist_line(l))
                    .ok_or_else(|| anyhow!("that playlist is not configured"))?;
                self.call(s, &a, "PUT", "/me/player/play", Body::Json(&json!({ "context_uri": uri })))?;
                Ok(Value::Null)
            }
            "spotify.save" => {
                require_kind(w, &["media-favorites"])?;
                write("save")?;
                let cur = self.get_json(s, &a, "/me/player/currently-playing")?;
                let id = cur["item"]["id"].as_str().filter(|_| cur["currently_playing_type"] == "track");
                let Some(id) = id else { bail!("nothing from the Spotify library is playing") };
                let q = format!("/me/tracks?ids={}", enc(id));
                let save = match args["save"].as_bool() {
                    Some(b) => b,
                    None => !self.get_json(s, &a, &format!("/me/tracks/contains?ids={}", enc(id)))?[0]
                        .as_bool()
                        .unwrap_or(false),
                };
                self.call(s, &a, if save { "PUT" } else { "DELETE" }, &q, Body::None)?;
                Ok(json!(save))
            }
            other => bail!("unknown action {other}"),
        }
    }
}

struct Feed(Arc<Spotify>, &'static str, u64);
impl Provider for Feed {
    fn name(&self) -> &'static str {
        self.1
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(self.2)
    }
    fn sample(&self, ctx: &ProviderCtx, p: Option<&str>) -> Result<Value> {
        match self.1 {
            "spotify-queue" => self.0.queue_feed(&ctx.secrets, p),
            "spotify-lib" => self.0.lib_feed(&ctx.secrets, p),
            _ => self.0.now_feed(&ctx.secrets, p),
        }
    }
}

struct Actions(Arc<Spotify>);
impl ActionHandler for Actions {
    fn actions(&self) -> &'static [&'static str] {
        &["spotify.open", "spotify.play", "spotify.control", "spotify.playlist", "spotify.save"]
    }
    fn handle(&self, ctx: &ProviderCtx, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        self.0.action(ctx, w, action, args)
    }
}

pub fn register(reg: &mut Registry) {
    // development hooks (a fake server for screenshots and tests)
    let api = std::env::var("RUSTBOX_SPOTIFY_API").unwrap_or_else(|_| API.into());
    let tok = std::env::var("RUSTBOX_SPOTIFY_TOKEN_URL").unwrap_or_else(|_| TOKEN_URL.into());
    let s = Arc::new(Spotify::new(&api, &tok));
    reg.register_provider(Box::new(Feed(s.clone(), "spotify-queue", 5)));
    reg.register_provider(Box::new(Feed(s.clone(), "spotify-lib", 15)));
    reg.register_provider(Box::new(Feed(s.clone(), "spotify-now", 5)));
    reg.register_action_handler(Box::new(Actions(s)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::MemSecretStore;
    use crate::providers::web_accounts::testutil::{ctx, json as ok_json, serve, status, widget, Resp};
    use std::sync::Mutex as M;

    type Log = Arc<M<Vec<(String, String, String, Option<String>)>>>;

    fn track(id: &str, name: &str, base: &str) -> Value {
        json!({ "id": id, "uri": format!("spotify:track:{id}"), "type": "track", "name": name, "duration_ms": 1000,
            "artists": [{ "name": "A" }, { "name": "B" }],
            "album": { "name": "Alb", "images": [{ "url": format!("{base}/img/big.jpg"), "width": 640 }, { "url": format!("{base}/img/s.jpg"), "width": 64 }] } })
    }

    struct Fx {
        base: String,
        log: Log,
        dir: tempfile::TempDir,
        secrets: Arc<MemSecretStore>,
        sp: Arc<Spotify>,
    }

    fn fx(extra: impl Fn(&str, &str) -> Option<Resp> + Send + Sync + 'static) -> Fx {
        let log: Log = Arc::default();
        let l2 = log.clone();
        let base_cell: Arc<M<String>> = Arc::default();
        let b2 = base_cell.clone();
        let base = serve(move |r| {
            l2.lock().unwrap().push((r.method.clone(), r.path.clone(), r.body.clone(), r.header("authorization").map(String::from)));
            if let Some(x) = extra(&r.method, &r.path) {
                return x;
            }
            let base = b2.lock().unwrap().clone();
            match (r.method.as_str(), r.path.split('?').next().unwrap()) {
                ("GET", "/v1/me/player/queue") => ok_json(json!({ "currently_playing": track("c1", "Now", &base), "queue": [track("q1", "Next", &base), { "type": "ad", "uri": "x" }] })),
                ("GET", "/v1/me/player") => ok_json(json!({ "is_playing": true, "device": { "name": "PC" } })),
                ("GET", "/v1/me/player/currently-playing") => ok_json(json!({ "item": track("c1", "Now", &base), "currently_playing_type": "track", "is_playing": true, "context": { "uri": "spotify:playlist:abcde" } })),
                ("GET", "/v1/me/tracks/contains") => ok_json(json!([false])),
                ("GET", "/v1/me/playlists") => ok_json(json!({ "items": [{ "id": "pl1", "name": "Mix", "tracks": { "total": 3 }, "images": [] }] })),
                ("GET", "/v1/me/tracks") => ok_json(json!({ "total": 7, "items": [{ "track": track("l1", "Liked", &base) }, { "track": track("l2", "Liked2", &base) }] })),
                ("GET", "/v1/playlists/pl1/tracks") => ok_json(json!({ "items": [{ "track": track("p1", "InPl", &base) }] })),
                ("GET", p) if p.starts_with("/img/") => Resp { status: 200, content_type: "image/jpeg", body: crate::providers::web_accounts::testutil::jpeg(200, 200) },
                ("POST", "/token") => ok_json(json!({ "access_token": "ACCESS1", "expires_in": 3600 })),
                ("PUT" | "POST" | "DELETE", _) => status(204),
                _ => status(404),
            }
        });
        *base_cell.lock().unwrap() = base.clone();
        let secrets = Arc::new(MemSecretStore::new());
        let dir = tempfile::tempdir().unwrap();
        let sp = Arc::new(Spotify::new(&format!("{base}/v1"), &format!("{base}/token")));
        Fx { base, log, dir, secrets, sp }
    }

    fn store(f: &Fx) -> Arc<dyn SecretStore> {
        f.secrets.clone()
    }

    #[test]
    fn parses_links() {
        assert_eq!(parse_context("https://open.spotify.com/playlist/37i9dQZF1DXcBWIGoYBM5M?si=x").unwrap(), "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M");
        assert_eq!(parse_context("https://open.spotify.com/intl-de/album/4aawyAB9vmqN3uQ7FjRGTy").unwrap(), "spotify:album:4aawyAB9vmqN3uQ7FjRGTy");
        assert_eq!(parse_context("spotify:playlist:37i9dQZF1DXcBWIGoYBM5M").unwrap(), "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M");
        assert_eq!(parse_context("37i9dQZF1DXcBWIGoYBM5M").unwrap(), "spotify:playlist:37i9dQZF1DXcBWIGoYBM5M");
        assert!(parse_context("spotify:track:37i9dQZF1DXcBWIGoYBM5M").is_none(), "only collections");
        assert!(parse_context("https://evil.example/playlist/abcdefgh").is_none());
        assert!(parse_context("../../x").is_none());
        assert_eq!(parse_playlist_line("Morning|spotify:playlist:abcde12345"), Some(("Morning".into(), "spotify:playlist:abcde12345".into())));
        assert_eq!(parse_playlist_line("abcde12345"), Some(("abcde12345".into(), "spotify:playlist:abcde12345".into())));
        assert_eq!(parse_playlist_line("junk|!!"), None);
    }

    #[test]
    fn queue_feed_maps_tracks_covers_and_sends_the_bearer_token() {
        let f = fx(|_, _| None);
        f.secrets.set("sp", Some("TOKEN-VALUE".into())).unwrap();
        let v = f.sp.queue_feed(&store(&f), Some("sp||true")).unwrap();
        assert_eq!(v["playing"]["name"], "Now");
        assert_eq!(v["playing"]["artist"], "A, B");
        assert_eq!(v["queue"].as_array().unwrap().len(), 1, "ads are dropped");
        assert_eq!(v["queue"][0]["uri"], "spotify:track:q1");
        assert!(v["covers"]["c1"].as_str().unwrap().len() > 100, "cover thumbnail present");
        assert_eq!(v["is_playing"], true);
        let log = f.log.lock().unwrap();
        assert!(log.iter().any(|(_, p, _, a)| p == "/v1/me/player/queue" && a.as_deref() == Some("Bearer TOKEN-VALUE")));
        assert!(log.iter().any(|(_, p, _, a)| p == "/img/s.jpg" && a.is_none()), "covers are fetched without the token");
    }

    #[test]
    fn covers_can_be_switched_off_and_missing_secret_is_an_error_without_values() {
        let f = fx(|_, _| None);
        assert!(f.sp.queue_feed(&store(&f), Some("sp||true")).unwrap_err().to_string().contains("'sp' is not set"));
        f.secrets.set("sp", Some("T".into())).unwrap();
        let v = f.sp.queue_feed(&store(&f), Some("sp||false")).unwrap();
        assert_eq!(v["covers"], json!({}));
        assert!(f.sp.queue_feed(&store(&f), None).is_err());
        assert!(f.sp.queue_feed(&store(&f), Some("|")).is_err());
    }

    #[test]
    fn refresh_token_is_exchanged_and_rotation_is_stored() {
        let f = fx(|m, p| (m == "POST" && p == "/token").then(|| ok_json(json!({ "access_token": "ACCESS1", "expires_in": 3600, "refresh_token": "NEWREFRESH" }))));
        f.secrets.set("sp", Some("OLDREFRESH".into())).unwrap();
        f.secrets.set("spc", Some("CLIENTID".into())).unwrap();
        f.sp.queue_feed(&store(&f), Some("sp|spc|false")).unwrap();
        f.sp.queue_feed(&store(&f), Some("sp|spc|false")).unwrap();
        let log = f.log.lock().unwrap();
        let tok: Vec<_> = log.iter().filter(|(m, p, ..)| m == "POST" && p == "/token").collect();
        assert_eq!(tok.len(), 1, "access token is cached");
        assert!(tok[0].2.contains("grant_type=refresh_token") && tok[0].2.contains("client_id=CLIENTID") && tok[0].2.contains("refresh_token=OLDREFRESH"));
        assert!(log.iter().any(|(_, p, _, a)| p == "/v1/me/player/queue" && a.as_deref() == Some("Bearer ACCESS1")));
        drop(log);
        assert_eq!(f.secrets.get("sp").unwrap(), "NEWREFRESH");
    }

    #[test]
    fn auth_errors_are_friendly_and_never_contain_the_token() {
        let f = fx(|_, p| p.starts_with("/v1/me/player/queue").then(|| status(401)));
        f.secrets.set("sp", Some("SECRET-XYZ".into())).unwrap();
        let e = f.sp.queue_feed(&store(&f), Some("sp||false")).unwrap_err().to_string();
        assert!(e.contains("connect again"), "{e}");
        assert!(!e.contains("SECRET-XYZ"));
        assert!(friendly_error(404, br#"{"error":{"reason":"NO_ACTIVE_DEVICE","message":"x"}}"#).contains("no active device"));
        assert!(friendly_error(403, br#"{"error":{"reason":"PREMIUM_REQUIRED"}}"#).contains("Premium"));
    }

    #[test]
    fn library_open_and_play_inside_the_playlist() {
        let f = fx(|_, _| None);
        f.secrets.set("sp", Some("T".into())).unwrap();
        let c = ctx(f.dir.path(), f.secrets.clone());
        let w = widget("spotify-library", json!({ "token": "sp", "client": "" }));
        let v = f.sp.lib_feed(&store(&f), Some("sp||false")).unwrap();
        assert_eq!(v["playlists"][0]["id"], "liked");
        assert_eq!(v["playlists"][1]["name"], "Mix");
        assert!(v["open"].is_null());
        assert!(f.sp.action(&c, &w, "spotify.open", &json!({ "id": "nope" })).is_err());
        f.sp.action(&c, &w, "spotify.open", &json!({ "id": "pl1" })).unwrap();
        let v = f.sp.lib_feed(&store(&f), Some("sp||false")).unwrap();
        assert_eq!(v["open"]["tracks"][0]["uri"], "spotify:track:p1");
        assert!(f.sp.action(&c, &w, "spotify.play", &json!({ "uri": "spotify:track:evil" })).is_err());
        std::thread::sleep(Duration::from_millis(350));
        f.sp.action(&c, &w, "spotify.play", &json!({ "uri": "spotify:track:p1" })).unwrap();
        let put = {
            let log = f.log.lock().unwrap();
            log.iter().find(|(m, p, ..)| m == "PUT" && p == "/v1/me/player/play").unwrap().clone()
        };
        let body: Value = serde_json::from_str(&put.2).unwrap();
        assert_eq!(body["context_uri"], "spotify:playlist:pl1");
        assert_eq!(body["offset"]["uri"], "spotify:track:p1");
        std::thread::sleep(Duration::from_millis(350));
        f.sp.action(&c, &w, "spotify.open", &json!({ "id": "liked" })).unwrap();
        f.sp.lib_feed(&store(&f), Some("sp||false")).unwrap();
        f.sp.action(&c, &w, "spotify.play", &json!({ "uri": "spotify:track:l2" })).unwrap();
        let log = f.log.lock().unwrap();
        let last = log.iter().rev().find(|(m, p, ..)| m == "PUT" && p == "/v1/me/player/play").unwrap();
        assert_eq!(serde_json::from_str::<Value>(&last.2).unwrap()["uris"], json!(["spotify:track:l2"]));
    }

    #[test]
    fn queue_play_is_limited_to_the_queue_and_wrong_widgets_are_refused() {
        let f = fx(|_, _| None);
        f.secrets.set("sp", Some("T".into())).unwrap();
        let c = ctx(f.dir.path(), f.secrets.clone());
        let w = widget("media-queue", json!({ "token": "sp", "controls": true }));
        f.sp.queue_feed(&store(&f), Some("sp||false")).unwrap();
        assert!(f.sp.action(&c, &w, "spotify.play", &json!({ "uri": "spotify:track:zzz" })).is_err());
        std::thread::sleep(Duration::from_millis(350));
        f.sp.action(&c, &w, "spotify.play", &json!({ "uri": "spotify:track:q1" })).unwrap();
        assert!(f.sp.action(&c, &widget("stat", json!({})), "spotify.play", &json!({ "uri": "spotify:track:q1" })).is_err());
        assert!(f.sp.action(&c, &w, "spotify.play", &json!({ "uri": "spotify:track:q1" })).unwrap_err().to_string().contains("too fast"));
        std::thread::sleep(Duration::from_millis(350));
        let off = widget("media-queue", json!({ "token": "sp", "controls": false }));
        assert!(f.sp.action(&c, &off, "spotify.control", &json!({ "op": "next" })).is_err());
        f.sp.action(&c, &w, "spotify.control", &json!({ "op": "next" })).unwrap();
        assert!(f.log.lock().unwrap().iter().any(|(m, p, ..)| m == "POST" && p == "/v1/me/player/next"));
    }

    #[test]
    fn favorites_saves_and_removes_the_current_track() {
        let f = fx(|_, _| None);
        f.secrets.set("sp", Some("T".into())).unwrap();
        let c = ctx(f.dir.path(), f.secrets.clone());
        let w = widget("media-favorites", json!({ "token": "sp" }));
        let now = f.sp.now_feed(&store(&f), Some("sp|")).unwrap();
        assert_eq!(now["saved"], false);
        assert_eq!(now["context"], "spotify:playlist:abcde");
        assert_eq!(f.sp.action(&c, &w, "spotify.save", &Value::Null).unwrap(), json!(true), "toggle saves when not saved");
        std::thread::sleep(Duration::from_millis(350));
        assert_eq!(f.sp.action(&c, &w, "spotify.save", &json!({ "save": false })).unwrap(), json!(false));
        let log = f.log.lock().unwrap();
        assert!(log.iter().any(|(m, p, ..)| m == "PUT" && p == "/v1/me/tracks?ids=c1"));
        assert!(log.iter().any(|(m, p, ..)| m == "DELETE" && p == "/v1/me/tracks?ids=c1"));
    }

    #[test]
    fn playlists_play_only_configured_entries() {
        let f = fx(|_, _| None);
        f.secrets.set("sp", Some("T".into())).unwrap();
        let c = ctx(f.dir.path(), f.secrets.clone());
        let w = widget("playlists", json!({ "token": "sp", "items": ["Morning|spotify:playlist:abcde12345", "junk"] }));
        assert!(f.sp.action(&c, &w, "spotify.playlist", &json!({ "index": 1 })).is_err(), "unparsable line is not an entry");
        std::thread::sleep(Duration::from_millis(350));
        f.sp.action(&c, &w, "spotify.playlist", &json!({ "index": 0 })).unwrap();
        let log = f.log.lock().unwrap();
        let put = log.iter().find(|(m, p, ..)| m == "PUT" && p == "/v1/me/player/play").unwrap();
        assert_eq!(serde_json::from_str::<Value>(&put.2).unwrap(), json!({ "context_uri": "spotify:playlist:abcde12345" }));
    }

    #[test]
    fn cover_urls_outside_spotify_are_not_fetched() {
        let f = fx(|_, _| None);
        assert!(f.sp.image_allowed("https://i.scdn.co/image/abc"));
        assert!(!f.sp.image_allowed("http://i.scdn.co/image/abc"));
        assert!(!f.sp.image_allowed("https://evil.example/x.jpg"));
        assert!(!f.sp.image_allowed("https://169.254.169.254/x"));
        assert!(f.sp.image_allowed(&format!("{}/img/a.jpg", f.base)), "the configured api host is trusted");
    }
}
