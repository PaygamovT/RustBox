//! Steam: friends (`steam:<key secret>|<id>`), friend activity (`steam-activity:...`) from the
//! Steam Web API, and the installed library (`steam-library`) from this PC's own Steam files.
//! Action `steam.launch {appid}`.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use super::vdf;
use crate::platform::{ActionHandler, Provider, ProviderCtx};

pub const API_BASE: &str = "https://api.steampowered.com";
const CACHE_TTL: Duration = Duration::from_secs(10);
const MAX_FRIENDS: usize = 300;
const MAX_EVENTS: usize = 30;

#[derive(Clone, Debug, PartialEq)]
pub struct Friend {
    pub id: String,
    pub name: String,
    /// Steam `personastate`: 0 offline, 1 online, 2 busy, 3 away, 4 snooze, 5 looking to trade, 6 looking to play.
    pub state: u8,
    pub game: Option<String>,
    pub last_logoff: u64,
}

impl Friend {
    fn status(&self) -> &'static str {
        if self.game.is_some() {
            return "playing";
        }
        match self.state {
            0 => "offline",
            1 => "online",
            2 => "busy",
            3 => "away",
            4 => "snooze",
            5 => "trade",
            _ => "play",
        }
    }
    fn json(&self) -> Value {
        json!({ "id": self.id, "name": self.name, "state": self.state, "status": self.status(),
                "game": self.game, "last_logoff": self.last_logoff })
    }
}

/// Shared Web API access with a small response cache (the friends and the activity widget ask
/// for the same data).
pub struct SteamApi {
    base: String,
    vanity: Mutex<HashMap<String, String>>,
    cache: Mutex<HashMap<String, (Instant, Vec<Friend>)>>,
}

impl SteamApi {
    pub fn new(base: &str) -> Arc<SteamApi> {
        Arc::new(SteamApi { base: base.trim_end_matches('/').to_string(), vanity: Mutex::default(), cache: Mutex::default() })
    }

    fn get(&self, ctx: &ProviderCtx, key: &str, path: &str, query: &str) -> Result<Value> {
        let url = format!("{}/{path}?key={key}&{query}", self.base);
        ctx.http.get_json(&url, &[]).map_err(|e| {
            let msg = ctx.secrets.redact(&format!("{e}")).replace(key, "***");
            if msg.contains("401") || msg.contains("403") {
                anyhow!("Steam refused the request: check the API key and that the friends list is public")
            } else {
                anyhow!("Steam Web API request failed: {msg}")
            }
        })
    }

    fn resolve_id(&self, ctx: &ProviderCtx, key: &str, who: &str) -> Result<String> {
        let who = who.trim();
        if who.len() == 17 && who.bytes().all(|b| b.is_ascii_digit()) {
            return Ok(who.to_string());
        }
        if let Some(id) = self.vanity.lock().unwrap().get(who) {
            return Ok(id.clone());
        }
        let v = self.get(ctx, key, "ISteamUser/ResolveVanityURL/v1/", &format!("vanityurl={}", enc(who)))?;
        let id = v["response"]["steamid"].as_str().ok_or_else(|| anyhow!("no Steam profile with that name"))?.to_string();
        self.vanity.lock().unwrap().insert(who.to_string(), id.clone());
        Ok(id)
    }

    /// Friends of `param` = `<key secret>|<steam id or name>`.
    pub fn friends(&self, ctx: &ProviderCtx, param: &str) -> Result<Vec<Friend>> {
        if let Some((t, f)) = self.cache.lock().unwrap().get(param) {
            if t.elapsed() < CACHE_TTL {
                return Ok(f.clone());
            }
        }
        let (secret, who) = param.split_once('|').ok_or_else(|| anyhow!("no Steam id"))?;
        let key = ctx.secrets.get(secret).filter(|k| !k.is_empty()).ok_or_else(|| anyhow!("set the secret '{secret}' to your Steam Web API key"))?;
        let id = self.resolve_id(ctx, &key, who)?;
        let list = self.get(ctx, &key, "ISteamUser/GetFriendList/v1/", &format!("steamid={id}&relationship=friend"))?;
        let ids: Vec<String> = list["friendslist"]["friends"]
            .as_array()
            .map(|a| a.iter().filter_map(|f| f["steamid"].as_str().map(String::from)).take(MAX_FRIENDS).collect())
            .unwrap_or_default();
        let mut out = Vec::new();
        for chunk in ids.chunks(100) {
            let v = self.get(ctx, &key, "ISteamUser/GetPlayerSummaries/v2/", &format!("steamids={}", chunk.join(",")))?;
            for p in v["response"]["players"].as_array().into_iter().flatten() {
                out.push(Friend {
                    id: p["steamid"].as_str().unwrap_or("").to_string(),
                    name: p["personaname"].as_str().unwrap_or("?").to_string(),
                    state: p["personastate"].as_u64().unwrap_or(0).min(6) as u8,
                    game: p["gameextrainfo"].as_str().map(String::from),
                    last_logoff: p["lastlogoff"].as_u64().unwrap_or(0),
                });
            }
        }
        out.sort_by(|a, b| {
            let rank = |f: &Friend| if f.game.is_some() { 0 } else if f.state > 0 { 1 } else { 2 };
            rank(a).cmp(&rank(b)).then(b.last_logoff.cmp(&a.last_logoff)).then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        self.cache.lock().unwrap().insert(param.to_string(), (Instant::now(), out.clone()));
        Ok(out)
    }
}

fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") })
        .collect()
}

pub struct FriendsFeed(pub Arc<SteamApi>);

impl Provider for FriendsFeed {
    fn name(&self) -> &'static str {
        "steam"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(30)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let f = self.0.friends(ctx, param.unwrap_or(""))?;
        let online = f.iter().filter(|x| x.state > 0 || x.game.is_some()).count();
        Ok(json!({ "friends": f.iter().map(Friend::json).collect::<Vec<_>>(), "online": online, "total": f.len() }))
    }
}

/// Turns changes between two friend lists into alerts.
pub fn diff(prev: &[Friend], now: &[Friend], t: u64) -> Vec<Value> {
    let mut ev = Vec::new();
    for f in now {
        let Some(p) = prev.iter().find(|p| p.id == f.id) else { continue };
        let on = |x: &Friend| x.state > 0;
        let text = if f.game != p.game && f.game.is_some() {
            Some(("play", format!("{} started playing {}", f.name, f.game.as_deref().unwrap_or(""))))
        } else if !on(p) && on(f) {
            Some(("online", format!("{} came online", f.name)))
        } else if on(p) && !on(f) {
            Some(("offline", format!("{} went offline", f.name)))
        } else if p.game.is_some() && f.game.is_none() {
            Some(("stop", format!("{} stopped playing {}", f.name, p.game.as_deref().unwrap_or(""))))
        } else {
            None
        };
        if let Some((kind, text)) = text {
            ev.push(json!({ "t": t, "id": f.id, "name": f.name, "kind": kind, "text": text }));
        }
    }
    ev
}

#[derive(Default)]
struct Track {
    prev: Option<Vec<Friend>>,
    events: Vec<Value>,
}

pub struct ActivityFeed(pub Arc<SteamApi>, Mutex<HashMap<String, Track>>);

impl ActivityFeed {
    pub fn new(api: Arc<SteamApi>) -> Self {
        ActivityFeed(api, Mutex::default())
    }
}

impl Provider for ActivityFeed {
    fn name(&self) -> &'static str {
        "steam-activity"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(30)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let param = param.unwrap_or("");
        let now = self.0.friends(ctx, param)?;
        let mut all = self.1.lock().unwrap();
        let tr = all.entry(param.to_string()).or_default();
        if let Some(prev) = &tr.prev {
            let mut new = diff(prev, &now, ctx.clock.now_ms());
            new.reverse();
            new.extend(std::mem::take(&mut tr.events));
            new.truncate(MAX_EVENTS);
            tr.events = new;
        }
        tr.prev = Some(now.clone());
        Ok(json!({ "events": tr.events, "friends": now.len() }))
    }
}

// ---------------------------------------------------------------- local library

#[derive(Clone, Debug, PartialEq)]
pub struct Game {
    pub appid: u64,
    pub name: String,
    pub last_played: u64,
    pub size: u64,
}

const SKIP: &[&str] = &["Steamworks Common Redistributables", "Steam Linux Runtime", "Proton", "Steam Controller Configs"];

/// Steam's install folder, when there is one.
pub fn steam_root() -> Option<PathBuf> {
    let mut c: Vec<PathBuf> = Vec::new();
    // development hook: a stand-in Steam folder (screenshots, manual tests)
    if let Some(p) = std::env::var_os("RUSTBOX_STEAM_ROOT").filter(|p| !p.is_empty()) {
        c.push(PathBuf::from(p));
    }
    #[cfg(windows)]
    {
        if let Some(p) = registry_steam_path() {
            c.push(PathBuf::from(p));
        }
        for v in ["ProgramFiles(x86)", "ProgramFiles"] {
            if let Some(p) = std::env::var_os(v) {
                c.push(PathBuf::from(p).join("Steam"));
            }
        }
    }
    if let Some(h) = dirs::home_dir() {
        c.push(h.join(".local/share/Steam"));
        c.push(h.join(".steam/steam"));
        c.push(h.join("Library/Application Support/Steam"));
    }
    c.into_iter().find(|p| p.join("steamapps").is_dir())
}

#[cfg(windows)]
fn registry_steam_path() -> Option<String> {
    use std::process::Command;
    let out = Command::new("reg").args(["query", r"HKCU\Software\Valve\Steam", "/v", "SteamPath"]).output().ok()?;
    parse_reg_value(&String::from_utf8_lossy(&out.stdout))
}

/// The data of the first `REG_SZ` line of `reg query` output.
pub fn parse_reg_value(out: &str) -> Option<String> {
    out.lines().find_map(|l| {
        let (_, v) = l.trim().split_once("REG_SZ")?;
        let v = v.trim();
        (!v.is_empty()).then(|| v.to_string())
    })
}

/// Library folders: Steam's own plus every `path` of `libraryfolders.vdf`.
pub fn library_folders(root: &Path) -> Vec<PathBuf> {
    let mut v = vec![root.to_path_buf()];
    let file = [root.join("steamapps/libraryfolders.vdf"), root.join("config/libraryfolders.vdf")].into_iter().find(|p| p.is_file());
    if let Some(Ok(text)) = file.map(std::fs::read_to_string) {
        let doc = vdf::parse(&text);
        if let Some(lf) = doc.get("libraryfolders") {
            for (_, e) in lf.children() {
                let path = e.str_of("path").or_else(|| e.text());
                if let Some(p) = path {
                    let p = PathBuf::from(p);
                    if !v.contains(&p) {
                        v.push(p);
                    }
                }
            }
        }
    }
    v
}

/// Installed games of every library folder, most recently played first.
pub fn scan_library(root: &Path) -> Vec<Game> {
    let mut games = Vec::new();
    for lib in library_folders(root) {
        let Ok(rd) = std::fs::read_dir(lib.join("steamapps")) else { continue };
        for e in rd.flatten() {
            let n = e.file_name().to_string_lossy().to_string();
            if !(n.starts_with("appmanifest_") && n.ends_with(".acf")) {
                continue;
            }
            let Ok(meta) = e.metadata() else { continue };
            if meta.len() > 1 << 20 {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(e.path()) else { continue };
            if let Some(g) = parse_manifest(&text) {
                if !games.iter().any(|x: &Game| x.appid == g.appid) {
                    games.push(g);
                }
            }
        }
    }
    games.sort_by(|a, b| b.last_played.cmp(&a.last_played).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
    games
}

pub fn parse_manifest(text: &str) -> Option<Game> {
    let doc = vdf::parse(text);
    let s = doc.get("AppState")?;
    let appid: u64 = s.str_of("appid")?.parse().ok()?;
    let name = s.str_of("name")?.to_string();
    if SKIP.iter().any(|k| name.starts_with(k)) {
        return None;
    }
    let num = |k: &str| s.str_of(k).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    // StateFlags bit 4 = fully installed
    if num("StateFlags") & 4 == 0 {
        return None;
    }
    Some(Game { appid, name, last_played: num("LastPlayed"), size: num("SizeOnDisk") })
}

pub struct LibraryFeed;

impl Provider for LibraryFeed {
    fn name(&self) -> &'static str {
        "steam-library"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(60)
    }
    fn sample(&self, _ctx: &ProviderCtx, _param: Option<&str>) -> Result<Value> {
        let Some(root) = steam_root() else {
            return Ok(json!({ "supported": false, "games": [] }));
        };
        let games = scan_library(&root);
        Ok(json!({ "supported": true,
            "games": games.iter().take(200).map(|g| json!({ "appid": g.appid, "name": g.name, "last_played": g.last_played, "size": g.size })).collect::<Vec<_>>() }))
    }
}

pub struct LaunchAction;

/// Start `steam://rungameid/<id>` through the shell's URL handler.
fn open_steam_url(appid: u64) -> Result<()> {
    let url = format!("steam://rungameid/{appid}");
    #[cfg(windows)]
    let status = std::process::Command::new("cmd").args(["/C", "start", "", &url]).status();
    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("open").arg(&url).status();
    #[cfg(all(unix, not(target_os = "macos")))]
    let status = std::process::Command::new("xdg-open").arg(&url).status();
    let status = status.context("could not start Steam")?;
    if !status.success() {
        bail!("could not start Steam");
    }
    Ok(())
}

impl ActionHandler for LaunchAction {
    fn actions(&self) -> &'static [&'static str] {
        &["steam.launch"]
    }
    fn handle(&self, _ctx: &ProviderCtx, w: &Widget, _a: &str, args: &Value) -> Result<Value> {
        launch_checked(w, args, open_steam_url)
    }
}

/// Validation of a launch request; `run` starts the game. Separate so tests do not start Steam.
pub fn launch_checked(w: &Widget, args: &Value, run: impl Fn(u64) -> Result<()>) -> Result<Value> {
    if w.kind != "steam-library" || w.options.get("allowLaunch").and_then(Value::as_bool) != Some(true) {
        bail!("starting games is turned off in the widget's settings");
    }
    let appid = args["appid"].as_u64().ok_or_else(|| anyhow!("no game given"))?;
    let root = steam_root().ok_or_else(|| anyhow!("Steam is not installed on this computer"))?;
    if !scan_library(&root).iter().any(|g| g.appid == appid) {
        bail!("that game is not installed");
    }
    run(appid)?;
    Ok(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::platform::{HttpClient, MemSecretStore, SecretStore, WidgetDataStore};
    use crate::server::ManualClock;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    fn serve(route: impl Fn(&str) -> String + Send + 'static) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let body = route(&path);
                let head = format!("HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len());
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(body.as_bytes());
            }
        });
        format!("http://{addr}")
    }

    fn ctx(secrets: Arc<MemSecretStore>) -> ProviderCtx {
        let dir = std::env::temp_dir();
        ProviderCtx {
            secrets,
            data_dir: dir.clone(),
            widget_data: Arc::new(WidgetDataStore::open(dir.join("rb-steam-test")).unwrap()),
            http: HttpClient::default(),
            clock: Arc::new(ManualClock::new(5000)),
        }
    }

    fn stub(second_round: Arc<Mutex<bool>>) -> String {
        serve(move |p| {
            if p.contains("GetFriendList") {
                assert!(p.contains("steamid=76561198000000001"), "{p}");
                json!({ "friendslist": { "friends": [ { "steamid": "2" }, { "steamid": "3" } ] } }).to_string()
            } else if p.contains("ResolveVanityURL") {
                json!({ "response": { "steamid": "76561198000000001", "success": 1 } }).to_string()
            } else if p.contains("GetPlayerSummaries") {
                let late = *second_round.lock().unwrap();
                json!({ "response": { "players": [
                    { "steamid": "2", "personaname": "Ann", "personastate": 1, "lastlogoff": 100,
                      "gameextrainfo": if late { Some("Portal 2") } else { None } },
                    { "steamid": "3", "personaname": "Bob", "personastate": if late { 0 } else { 1 }, "lastlogoff": 200 } ] } }).to_string()
            } else {
                "{}".into()
            }
        })
    }

    #[test]
    fn friends_resolve_vanity_sort_and_never_leak_the_key() {
        let flag = Arc::new(Mutex::new(true));
        let base = stub(flag);
        let secrets = Arc::new(MemSecretStore::new());
        secrets.set("steam_api_key", Some("KEY123".into())).unwrap();
        let c = ctx(secrets);
        let api = SteamApi::new(&base);
        let out = FriendsFeed(api).sample(&c, Some("steam_api_key|gabe")).unwrap();
        assert_eq!(out["total"], 2);
        assert_eq!(out["friends"][0]["name"], "Ann"); // in game first
        assert_eq!(out["friends"][0]["status"], "playing");
        assert_eq!(out["friends"][1]["status"], "offline");
    }

    #[test]
    fn missing_key_is_a_clear_error() {
        let c = ctx(Arc::new(MemSecretStore::new()));
        let api = SteamApi::new("http://127.0.0.1:1");
        let e = FriendsFeed(api).sample(&c, Some("steam_api_key|76561198000000001")).unwrap_err().to_string();
        assert!(e.contains("steam_api_key"));
    }

    #[test]
    fn unreachable_api_error_does_not_contain_the_key() {
        let secrets = Arc::new(MemSecretStore::new());
        secrets.set("k", Some("SECRETKEY".into())).unwrap();
        let c = ctx(secrets);
        let api = SteamApi::new("http://127.0.0.1:1");
        let e = FriendsFeed(api).sample(&c, Some("k|76561198000000001")).unwrap_err().to_string();
        assert!(!e.contains("SECRETKEY"), "{e}");
    }

    #[test]
    fn activity_reports_changes_after_the_first_sample() {
        let flag = Arc::new(Mutex::new(false));
        let base = stub(flag.clone());
        let secrets = Arc::new(MemSecretStore::new());
        secrets.set("k", Some("KEY".into())).unwrap();
        let c = ctx(secrets);
        let api = SteamApi::new(&base);
        let act = ActivityFeed::new(api.clone());
        let first = act.sample(&c, Some("k|76561198000000001")).unwrap();
        assert_eq!(first["events"].as_array().unwrap().len(), 0);
        *flag.lock().unwrap() = true;
        api.cache.lock().unwrap().clear();
        let second = act.sample(&c, Some("k|76561198000000001")).unwrap();
        let texts: Vec<&str> = second["events"].as_array().unwrap().iter().map(|e| e["text"].as_str().unwrap()).collect();
        assert!(texts.contains(&"Ann started playing Portal 2"), "{texts:?}");
        assert!(texts.contains(&"Bob went offline"), "{texts:?}");
    }

    #[test]
    fn library_scan_reads_manifests_and_extra_folders() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("Steam");
        let extra = d.path().join("Games");
        std::fs::create_dir_all(root.join("steamapps")).unwrap();
        std::fs::create_dir_all(extra.join("steamapps")).unwrap();
        let vdf = format!("\"libraryfolders\"\n{{\n \"0\" {{ \"path\" \"{}\" }}\n \"1\" {{ \"path\" \"{}\" }}\n}}", root.to_string_lossy().replace('\\', "\\\\"), extra.to_string_lossy().replace('\\', "\\\\"));
        std::fs::write(root.join("steamapps/libraryfolders.vdf"), vdf).unwrap();
        let acf = |id: u32, name: &str, flags: u32, lp: u64| format!("\"AppState\"\n{{\n \"appid\" \"{id}\"\n \"name\" \"{name}\"\n \"StateFlags\" \"{flags}\"\n \"LastPlayed\" \"{lp}\"\n \"SizeOnDisk\" \"1000\"\n}}");
        std::fs::write(root.join("steamapps/appmanifest_620.acf"), acf(620, "Portal 2", 4, 50)).unwrap();
        std::fs::write(extra.join("steamapps/appmanifest_730.acf"), acf(730, "Counter-Strike 2", 4, 90)).unwrap();
        std::fs::write(extra.join("steamapps/appmanifest_1.acf"), acf(1, "Half installed", 1026, 0)).unwrap();
        std::fs::write(extra.join("steamapps/appmanifest_228980.acf"), acf(228980, "Steamworks Common Redistributables", 4, 0)).unwrap();
        std::fs::write(extra.join("steamapps/appmanifest_9.acf"), "not vdf at all {{").unwrap();
        let g = scan_library(&root);
        assert_eq!(g.iter().map(|x| x.name.as_str()).collect::<Vec<_>>(), ["Counter-Strike 2", "Portal 2"]);
    }

    #[test]
    fn reg_output_is_parsed() {
        let out = "\r\nHKEY_CURRENT_USER\\Software\\Valve\\Steam\r\n    SteamPath    REG_SZ    c:/program files (x86)/steam\r\n";
        assert_eq!(parse_reg_value(out).unwrap(), "c:/program files (x86)/steam");
    }

    #[test]
    fn launch_needs_the_option_and_an_installed_game() {
        let mut w = Widget { kind: "steam-library".into(), ..Widget::default() };
        let never = |_: u64| -> Result<()> { panic!("must not start a game") };
        assert!(launch_checked(&w, &json!({ "appid": 620 }), never).is_err());
        w.options.insert("allowLaunch".into(), json!(true));
        assert!(launch_checked(&w, &json!({ "appid": "620; calc" }), never).is_err());
        assert!(launch_checked(&w, &json!({}), never).is_err());
        let mut other = w.clone();
        other.kind = "steam".into();
        assert!(launch_checked(&other, &json!({ "appid": 620 }), never).is_err());
    }
}
