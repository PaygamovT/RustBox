//! Plex Media Server: what a Plex player (Plexamp, Plex HTD, ...) plays and its play queue, tap a track
//! to jump to it, and start audio playlists on a player. All remote control goes through the server
//! (`/player/...` with `X-Plex-Target-Client-Identifier`), the token (a secret *name* in the widget
//! options) is sent to the server the user named and nowhere else.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use super::http::{enc, secret, Body, Http};
use super::{opt_lines, opt_str, require_kind, Throttle};
use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry, SecretStore};
use crate::providers::web_accounts::net::Target;

const WRITE_GAP: Duration = Duration::from_millis(400);
const QUEUE_WINDOW: usize = 60;

/// One entry of the queue the last feed showed (what `plex.play` may jump to).
#[derive(Clone, Debug)]
struct Item {
    id: String,
    key: String,
}

#[derive(Clone, Debug, Default)]
struct Queue {
    items: Vec<Item>,
    player: String,
}

pub struct Plex {
    http: Http,
    ident: Mutex<HashMap<String, String>>,
    queue: Mutex<Queue>,
    cmd: AtomicU64,
    gap: Throttle,
}

/// `url|token secret|player` of a feed parameter or of a widget's options.
#[derive(Debug, Clone)]
struct Conn {
    base: String,
    host: String,
    port: u16,
    token_name: String,
    player: String,
}

impl Conn {
    fn new(url: &str, token_name: &str, player: &str) -> Result<Conn> {
        let t = Target::parse(url)?;
        if t.userinfo.is_some() {
            bail!("put the Plex token in a secret, not in the address");
        }
        if token_name.trim().is_empty() {
            bail!("set the Plex token secret in the widget options");
        }
        let player = player.trim();
        Ok(Conn {
            base: format!("{}://{}:{}", if t.https { "https" } else { "http" }, if t.host.contains(':') { format!("[{}]", t.host) } else { t.host.clone() }, t.port),
            host: t.host,
            port: t.port,
            token_name: token_name.trim().into(),
            player: if player.is_empty() { "auto".into() } else { player.into() },
        })
    }

    fn from_param(p: Option<&str>) -> Result<Conn> {
        let p = p.ok_or_else(|| anyhow!("the widget is not set up"))?;
        let v: Vec<&str> = p.splitn(3, '|').collect();
        if v.len() < 2 {
            bail!("set the Plex address and token secret in the widget options");
        }
        Conn::new(v[0], v[1], v.get(2).copied().unwrap_or(""))
    }

    fn of(w: &Widget) -> Result<Conn> {
        Conn::new(opt_str(w, "url"), opt_str(w, "token"), opt_str(w, "player"))
    }
}

/// Attribute of the first `<tag ...>` that contains `needle` (XML answers of the timeline poll).
fn xml_tag<'a>(xml: &'a str, tag: &str, needle: &str) -> Option<&'a str> {
    let open = format!("<{tag} ");
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        let after = &rest[i..];
        let end = after.find('>')?;
        let t = &after[..end];
        if t.contains(needle) {
            return Some(t);
        }
        rest = &after[end..];
    }
    None
}

fn xml_attr(tag: &str, name: &str) -> Option<String> {
    let pat = format!(" {name}=\"");
    let i = tag.find(&pat)? + pat.len();
    let j = tag[i..].find('"')?;
    Some(tag[i..i + j].replace("&amp;", "&").replace("&quot;", "\""))
}

/// Play queue id of a music timeline (`containerKey="/playQueues/123?own=1"`).
fn queue_id_of_timeline(xml: &str) -> Option<String> {
    let tag = xml_tag(xml, "Timeline", "type=\"music\"")?;
    let ck = xml_attr(tag, "containerKey")?;
    let id: String = ck.strip_prefix("/playQueues/")?.chars().take_while(char::is_ascii_digit).collect();
    (!id.is_empty()).then_some(id)
}

fn meta_list(v: &Value) -> Vec<Value> {
    v["MediaContainer"]["Metadata"].as_array().cloned().unwrap_or_default()
}

fn track_of(m: &Value) -> Value {
    json!({
        "id": m["ratingKey"].as_str().unwrap_or(""), "title": m["title"].as_str().unwrap_or(""),
        "artist": m["grandparentTitle"].as_str().or_else(|| m["originalTitle"].as_str()).unwrap_or(""),
        "album": m["parentTitle"].as_str().unwrap_or(""), "dur_ms": m["duration"].as_i64().unwrap_or(0),
    })
}

fn is_digits(s: &str) -> bool {
    !s.is_empty() && s.len() <= 12 && s.bytes().all(|b| b.is_ascii_digit())
}

/// A player of the server: sessions or `/clients`.
#[derive(Clone, Debug, Default, PartialEq)]
struct Player {
    name: String,
    id: String,
    address: String,
    port: u16,
    state: String,
}

impl Plex {
    pub fn new() -> Plex {
        Plex {
            http: Http::new(Duration::from_secs(5)),
            ident: Mutex::default(),
            queue: Mutex::default(),
            cmd: AtomicU64::new(1),
            gap: Throttle::default(),
        }
    }

    fn get(&self, secrets: &Arc<dyn SecretStore>, c: &Conn, path: &str, target: Option<&str>) -> Result<super::http::Reply> {
        let token = secret(secrets, &c.token_name)?;
        let mut h: Vec<(&str, &str)> = vec![
            ("Accept", "application/json"),
            ("X-Plex-Token", &token),
            ("X-Plex-Client-Identifier", "rustbox-agent"),
            ("X-Plex-Product", "RustBox"),
        ];
        if let Some(t) = target {
            h.push(("X-Plex-Target-Client-Identifier", t));
        }
        self.http.send("GET", &format!("{}{path}", c.base), None, &h, Body::None)?.ok("Plex")
    }

    fn post(&self, secrets: &Arc<dyn SecretStore>, c: &Conn, path: &str) -> Result<Value> {
        let token = secret(secrets, &c.token_name)?;
        let h = [("Accept", "application/json"), ("X-Plex-Token", token.as_str()), ("X-Plex-Client-Identifier", "rustbox-agent")];
        self.http.send("POST", &format!("{}{path}", c.base), None, &h, Body::None)?.ok("Plex")?.json()
    }

    fn command_id(&self) -> u64 {
        self.cmd.fetch_add(1, Ordering::SeqCst)
    }

    fn sessions(&self, secrets: &Arc<dyn SecretStore>, c: &Conn) -> Result<Vec<(Player, Value)>> {
        let v = self.get(secrets, c, "/status/sessions", None)?.json()?;
        Ok(meta_list(&v)
            .into_iter()
            .filter(|m| m["Player"].is_object())
            .map(|m| {
                let p = &m["Player"];
                let player = Player {
                    name: p["title"].as_str().unwrap_or("").into(),
                    id: p["machineIdentifier"].as_str().unwrap_or("").into(),
                    address: p["address"].as_str().unwrap_or("").into(),
                    port: 0,
                    state: p["state"].as_str().unwrap_or("").into(),
                };
                (player, m)
            })
            .collect())
    }

    /// Controllable players of the server (`/clients`).
    fn clients(&self, secrets: &Arc<dyn SecretStore>, c: &Conn) -> Vec<Player> {
        let Ok(v) = self.get(secrets, c, "/clients", None).and_then(|r| r.json()) else { return Vec::new() };
        v["MediaContainer"]["Server"]
            .as_array()
            .map(|a| {
                a.iter()
                    .map(|s| Player {
                        name: s["name"].as_str().unwrap_or("").into(),
                        id: s["machineIdentifier"].as_str().unwrap_or("").into(),
                        address: s["address"].as_str().or_else(|| s["host"].as_str()).unwrap_or("").into(),
                        port: s["port"].as_u64().unwrap_or(0) as u16,
                        state: String::new(),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    fn matches(p: &Player, want: &str) -> bool {
        want == "auto" || p.name.eq_ignore_ascii_case(want) || p.id.eq_ignore_ascii_case(want)
    }

    pub fn queue_feed(&self, secrets: &Arc<dyn SecretStore>, param: Option<&str>) -> Result<Value> {
        let c = Conn::from_param(param)?;
        let sessions = self.sessions(secrets, &c)?;
        let pick = sessions
            .iter()
            .filter(|(p, _)| Self::matches(p, &c.player))
            .find(|(_, m)| m["type"] == "track")
            .or_else(|| sessions.iter().find(|(p, _)| Self::matches(p, &c.player)));
        let Some((player, meta)) = pick else {
            *self.queue.lock().unwrap_or_else(|e| e.into_inner()) = Queue::default();
            return Ok(json!({ "connected": true, "player": null, "players": sessions.iter().map(|(p, _)| p.name.clone()).collect::<Vec<_>>(), "now": null, "queue": [] }));
        };
        let mut now = track_of(meta);
        now["pos_ms"] = json!(meta["viewOffset"].as_i64().unwrap_or(0));
        let mut queue = Vec::new();
        let mut note = Value::Null;
        let mut items = Vec::new();
        let poll = self.get(secrets, &c, &format!("/player/timeline/poll?wait=0&commandID={}", self.command_id()), Some(&player.id));
        match poll.map(|r| r.text()).ok().as_deref().and_then(queue_id_of_timeline) {
            Some(qid) => {
                let q = self.get(secrets, &c, &format!("/playQueues/{qid}?window={QUEUE_WINDOW}"), None)?.json()?;
                let selected = q["MediaContainer"]["playQueueSelectedItemID"].to_string();
                let selected = selected.trim_matches('"');
                for m in meta_list(&q).into_iter().take(QUEUE_WINDOW) {
                    let id = m["playQueueItemID"].to_string();
                    let id = id.trim_matches('"').to_string();
                    let mut t = track_of(&m);
                    t["id"] = json!(id);
                    t["current"] = json!(id == selected);
                    items.push(Item { id: id.clone(), key: m["key"].as_str().unwrap_or("").into() });
                    queue.push(t);
                }
            }
            None => note = json!("this player does not share its queue"),
        }
        *self.queue.lock().unwrap_or_else(|e| e.into_inner()) = Queue { items, player: player.id.clone() };
        Ok(json!({
            "connected": true, "player": player.name, "state": player.state, "now": now, "queue": queue, "note": note,
            "players": sessions.iter().map(|(p, _)| p.name.clone()).collect::<Vec<_>>(),
        }))
    }

    pub fn playlists_feed(&self, secrets: &Arc<dyn SecretStore>, param: Option<&str>) -> Result<Value> {
        let c = Conn::from_param(param)?;
        let v = self.get(secrets, &c, "/playlists?playlistType=audio", None)?.json()?;
        let playlists: Vec<Value> = meta_list(&v)
            .iter()
            .map(|m| json!({
                "id": m["ratingKey"].as_str().unwrap_or(""), "title": m["title"].as_str().unwrap_or(""),
                "count": m["leafCount"].as_i64().unwrap_or(0), "dur_ms": m["duration"].as_i64().unwrap_or(0),
            }))
            .collect();
        let mut players: Vec<String> = self.clients(secrets, &c).into_iter().map(|p| p.name).collect();
        for (p, _) in self.sessions(secrets, &c).unwrap_or_default() {
            if !players.contains(&p.name) {
                players.push(p.name);
            }
        }
        Ok(json!({ "connected": true, "player": c.player, "players": players, "playlists": playlists }))
    }

    fn server_id(&self, secrets: &Arc<dyn SecretStore>, c: &Conn) -> Result<String> {
        if let Some(i) = self.ident.lock().unwrap_or_else(|e| e.into_inner()).get(&c.base) {
            return Ok(i.clone());
        }
        let v = self.get(secrets, c, "/", None)?.json()?;
        let id = v["MediaContainer"]["machineIdentifier"].as_str().ok_or_else(|| anyhow!("the server did not name itself"))?.to_string();
        self.ident.lock().unwrap_or_else(|e| e.into_inner()).insert(c.base.clone(), id.clone());
        Ok(id)
    }

    fn action(&self, ctx: &ProviderCtx, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        let s = &ctx.secrets;
        match action {
            "plex.play" => {
                require_kind(w, &["plex-queue"])?;
                let c = Conn::of(w)?;
                self.gap.check(&format!("{}:play", w.id), WRITE_GAP)?;
                let id = args["id"].as_str().unwrap_or("");
                let q = self.queue.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let item = q.items.iter().find(|i| i.id == id).ok_or_else(|| anyhow!("that track is not in the queue any more"))?;
                if q.player.is_empty() {
                    bail!("no Plex player is playing");
                }
                let path = format!(
                    "/player/playback/skipTo?key={}&playQueueItemID={}&type=music&commandID={}",
                    enc(&item.key),
                    enc(&item.id),
                    self.command_id()
                );
                self.get(s, &c, &path, Some(&q.player))?;
                Ok(Value::Null)
            }
            "plex.playlist" => {
                require_kind(w, &["plex-playlists"])?;
                let c = Conn::of(w)?;
                self.gap.check(&format!("{}:playlist", w.id), WRITE_GAP)?;
                let id = args["id"].as_str().unwrap_or("");
                if !is_digits(id) {
                    bail!("bad playlist id");
                }
                let lists = self.get(s, &c, "/playlists?playlistType=audio", None)?.json()?;
                let list = meta_list(&lists)
                    .into_iter()
                    .find(|m| m["ratingKey"] == id)
                    .ok_or_else(|| anyhow!("that playlist does not exist on the server"))?;
                let allowed = opt_lines(w, "ids");
                if !allowed.is_empty()
                    && !allowed.iter().any(|a| a == id || a.eq_ignore_ascii_case(list["title"].as_str().unwrap_or("\u{0}")))
                {
                    bail!("that playlist is not enabled in this widget");
                }
                let mut players = self.clients(s, &c);
                for (p, _) in self.sessions(s, &c).unwrap_or_default() {
                    if !players.iter().any(|x| x.id == p.id) {
                        players.push(p);
                    }
                }
                let player = players
                    .into_iter()
                    .find(|p| Self::matches(p, &c.player))
                    .ok_or_else(|| anyhow!("no Plex player was found; start the player app first"))?;
                let mid = self.server_id(s, &c)?;
                let uri = format!("server://{mid}/com.plexapp.plugins.library/playlists/{id}/items");
                let pq = self.post(
                    s,
                    &c,
                    &format!("/playQueues?type=audio&uri={}&playlistID={id}&shuffle=0&repeat=0&continuous=0&own=1", enc(&uri)),
                )?;
                let qid = pq["MediaContainer"]["playQueueID"].to_string();
                let qid = qid.trim_matches('"');
                if !is_digits(qid) {
                    bail!("the server created no play queue");
                }
                let first = meta_list(&pq).first().and_then(|m| m["key"].as_str().map(String::from)).unwrap_or_default();
                let token = secret(s, &c.token_name)?;
                let container = format!("/playQueues/{qid}?own=1&window=200");
                let path = format!(
                    "/player/playback/playMedia?key={}&offset=0&machineIdentifier={}&address={}&port={}&protocol={}&token={}&containerKey={}&type=music&commandID={}",
                    enc(&first),
                    enc(&mid),
                    enc(&c.host),
                    c.port,
                    if c.base.starts_with("https") { "https" } else { "http" },
                    enc(&token),
                    enc(&container),
                    self.command_id()
                );
                self.get(s, &c, &path, Some(&player.id))?;
                Ok(Value::Null)
            }
            other => bail!("unknown action {other}"),
        }
    }
}

impl Default for Plex {
    fn default() -> Self {
        Plex::new()
    }
}

struct Feed(Arc<Plex>, &'static str, u64);
impl Provider for Feed {
    fn name(&self) -> &'static str {
        self.1
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(self.2)
    }
    fn sample(&self, ctx: &ProviderCtx, p: Option<&str>) -> Result<Value> {
        if self.1 == "plex-queue" {
            self.0.queue_feed(&ctx.secrets, p)
        } else {
            self.0.playlists_feed(&ctx.secrets, p)
        }
    }
}

struct Actions(Arc<Plex>);
impl ActionHandler for Actions {
    fn actions(&self) -> &'static [&'static str] {
        &["plex.play", "plex.playlist"]
    }
    fn handle(&self, ctx: &ProviderCtx, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        self.0.action(ctx, w, action, args)
    }
}

pub fn register(reg: &mut Registry) {
    let p = Arc::new(Plex::new());
    reg.register_provider(Box::new(Feed(p.clone(), "plex-queue", 4)));
    reg.register_provider(Box::new(Feed(p.clone(), "plex-playlists", 30)));
    reg.register_action_handler(Box::new(Actions(p)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::MemSecretStore;
    use crate::providers::web_accounts::testutil::{ctx, json as ok_json, serve, status, widget, Resp};
    use std::sync::Mutex as M;

    type Log = Arc<M<Vec<(String, String, Option<String>, Option<String>)>>>;

    const TIMELINE: &str = r#"<?xml version="1.0"?><MediaContainer commandID="1"><Timeline type="video" state="stopped"/><Timeline type="music" state="playing" containerKey="/playQueues/77?own=1&amp;window=200" ratingKey="11"/></MediaContainer>"#;

    fn fx() -> (String, Log, Arc<MemSecretStore>, tempfile::TempDir) {
        let log: Log = Arc::default();
        let l2 = log.clone();
        let base = serve(move |r| {
            l2.lock().unwrap().push((r.method.clone(), r.path.clone(), r.header("x-plex-token").map(String::from), r.header("x-plex-target-client-identifier").map(String::from)));
            match (r.method.as_str(), r.path.split('?').next().unwrap()) {
                ("GET", "/status/sessions") => ok_json(json!({ "MediaContainer": { "Metadata": [
                    { "ratingKey": "5", "type": "movie", "title": "Film", "Player": { "title": "TV", "machineIdentifier": "tv1", "state": "playing" } },
                    { "ratingKey": "11", "type": "track", "title": "Song B", "grandparentTitle": "Artist", "parentTitle": "Album", "duration": 200000, "viewOffset": 5000,
                      "Player": { "title": "Plexamp", "machineIdentifier": "amp1", "state": "playing", "address": "127.0.0.1" } } ] } })),
                ("GET", "/player/timeline/poll") => Resp { status: 200, content_type: "text/xml", body: TIMELINE.as_bytes().to_vec() },
                ("GET", "/playQueues/77") => ok_json(json!({ "MediaContainer": { "playQueueSelectedItemID": 902, "Metadata": [
                    { "playQueueItemID": 901, "ratingKey": "10", "key": "/library/metadata/10", "title": "Song A", "grandparentTitle": "Artist", "duration": 1000 },
                    { "playQueueItemID": 902, "ratingKey": "11", "key": "/library/metadata/11", "title": "Song B", "grandparentTitle": "Artist", "duration": 2000 },
                    { "playQueueItemID": 903, "ratingKey": "12", "key": "/library/metadata/12", "title": "Song C", "grandparentTitle": "Artist", "duration": 3000 } ] } })),
                ("GET", "/playlists") => ok_json(json!({ "MediaContainer": { "Metadata": [
                    { "ratingKey": "300", "title": "Chill", "leafCount": 12, "duration": 3600000 }, { "ratingKey": "301", "title": "Gym", "leafCount": 5, "duration": 1000 } ] } })),
                ("GET", "/clients") => ok_json(json!({ "MediaContainer": { "Server": [ { "name": "Plexamp", "machineIdentifier": "amp1", "address": "127.0.0.1", "port": 32500 } ] } })),
                ("GET", "/") => ok_json(json!({ "MediaContainer": { "machineIdentifier": "SERVERID" } })),
                ("POST", "/playQueues") => ok_json(json!({ "MediaContainer": { "playQueueID": 555, "Metadata": [ { "key": "/library/metadata/10" } ] } })),
                ("GET", p) if p.starts_with("/player/playback/") => status(200),
                _ => status(404),
            }
        });
        let secrets = Arc::new(MemSecretStore::new());
        secrets.set("plex", Some("PLEX-TOKEN".into())).unwrap();
        (base, log, secrets, tempfile::tempdir().unwrap())
    }

    fn store(s: &Arc<MemSecretStore>) -> Arc<dyn SecretStore> {
        s.clone()
    }

    #[test]
    fn timeline_parsing() {
        assert_eq!(queue_id_of_timeline(TIMELINE).as_deref(), Some("77"));
        assert_eq!(queue_id_of_timeline(r#"<Timeline type="video" containerKey="/playQueues/3"/>"#), None);
        assert_eq!(queue_id_of_timeline(r#"<Timeline type="music" containerKey="/library/x"/>"#), None);
        assert_eq!(queue_id_of_timeline("not xml"), None);
    }

    #[test]
    fn queue_feed_finds_the_music_player_and_its_queue() {
        let (base, log, secrets, _d) = fx();
        let p = Plex::new();
        let v = p.queue_feed(&store(&secrets), Some(&format!("{base}|plex|auto"))).unwrap();
        assert_eq!(v["player"], "Plexamp");
        assert_eq!(v["now"]["title"], "Song B");
        assert_eq!(v["now"]["pos_ms"], 5000);
        let q = v["queue"].as_array().unwrap();
        assert_eq!(q.len(), 3);
        assert_eq!(q[1]["current"], true);
        assert_eq!(q[0]["current"], false);
        let log = log.lock().unwrap();
        assert!(log.iter().all(|(_, _, tok, _)| tok.as_deref() == Some("PLEX-TOKEN")), "token goes in the header");
        assert!(log.iter().all(|(_, p, ..)| !p.contains("PLEX-TOKEN")), "never in the url");
        assert!(log.iter().any(|(_, p, _, t)| p.starts_with("/player/timeline/poll") && t.as_deref() == Some("amp1")));
    }

    #[test]
    fn named_player_filter_and_idle_server() {
        let (base, _l, secrets, _d) = fx();
        let p = Plex::new();
        let v = p.queue_feed(&store(&secrets), Some(&format!("{base}|plex|Other"))).unwrap();
        assert!(v["player"].is_null());
        assert_eq!(v["queue"], json!([]));
        assert!(p.queue_feed(&store(&secrets), Some("ftp://x|plex|")).is_err());
        assert!(p.queue_feed(&store(&secrets), Some(&format!("{base}|missing|auto"))).unwrap_err().to_string().contains("'missing' is not set"));
        assert!(p.queue_feed(&store(&secrets), Some("http://169.254.169.254|plex|auto")).is_err());
        assert!(p.queue_feed(&store(&secrets), Some("http://user:pw@127.0.0.1|plex|auto")).unwrap_err().to_string().contains("secret"));
    }

    #[test]
    fn tapping_a_track_skips_to_it_only_if_it_is_in_the_queue() {
        let (base, log, secrets, d) = fx();
        let p = Plex::new();
        let c = ctx(d.path(), secrets.clone());
        let w = widget("plex-queue", json!({ "url": base, "token": "plex", "player": "auto" }));
        p.queue_feed(&store(&secrets), Some(&format!("{base}|plex|auto"))).unwrap();
        assert!(p.action(&c, &w, "plex.play", &json!({ "id": "999" })).is_err());
        assert!(p.action(&c, &widget("stat", json!({})), "plex.play", &json!({ "id": "903" })).is_err());
        std::thread::sleep(Duration::from_millis(450));
        p.action(&c, &w, "plex.play", &json!({ "id": "903" })).unwrap();
        let log = log.lock().unwrap();
        let (_, path, _, target) = log.iter().find(|(_, p, ..)| p.starts_with("/player/playback/skipTo")).unwrap();
        assert!(path.contains("key=%2Flibrary%2Fmetadata%2F12") && path.contains("playQueueItemID=903"), "{path}");
        assert_eq!(target.as_deref(), Some("amp1"));
    }

    #[test]
    fn playlists_feed_and_start() {
        let (base, log, secrets, d) = fx();
        let p = Plex::new();
        let c = ctx(d.path(), secrets.clone());
        let v = p.playlists_feed(&store(&secrets), Some(&format!("{base}|plex|auto"))).unwrap();
        assert_eq!(v["playlists"][0]["title"], "Chill");
        assert_eq!(v["playlists"][0]["count"], 12);
        assert!(v["players"].as_array().unwrap().iter().any(|x| x == "Plexamp"));
        let w = widget("plex-playlists", json!({ "url": base, "token": "plex", "player": "Plexamp", "ids": ["Chill"] }));
        assert!(p.action(&c, &w, "plex.playlist", &json!({ "id": "301" })).unwrap_err().to_string().contains("not enabled"));
        assert!(p.action(&c, &w, "plex.playlist", &json!({ "id": "9x" })).is_err());
        assert!(p.action(&c, &w, "plex.playlist", &json!({ "id": "404" })).is_err());
        std::thread::sleep(Duration::from_millis(450));
        p.action(&c, &w, "plex.playlist", &json!({ "id": "300" })).unwrap();
        let log = log.lock().unwrap();
        assert!(log.iter().any(|(m, p, ..)| m == "POST" && p.contains("/playQueues?type=audio") && p.contains("playlistID=300")));
        let (_, path, _, target) = log.iter().find(|(_, p, ..)| p.starts_with("/player/playback/playMedia")).unwrap();
        assert!(path.contains("machineIdentifier=SERVERID") && path.contains("containerKey=%2FplayQueues%2F555"), "{path}");
        assert_eq!(target.as_deref(), Some("amp1"));
    }
}
