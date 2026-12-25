//! Feed `quotas:<providers>|<on>`: usage limits of AI subscriptions.
//!
//! * Claude: the desktop app's own notes ([`super::claude_app`]) while it runs. Without it
//!   `GET api.anthropic.com/api/oauth/usage` with the OAuth token Claude Code keeps in
//!   `~/.claude/.credentials.json` (read only, never refreshed: Claude Code does that itself).
//!   That endpoint soon answers 429, so its pace is adaptive and Claude Code's own `/usage`
//!   ([`super::claude_cli`]) fills in. The last reading is kept, also across restarts.
//! * Codex: the newest `~/.codex/sessions/**/rollout-*.jsonl` files (local, nothing is sent).
//! * Ollama / Z.ai: the API key from the secret `ollama_api_key` / `zai_api_key` (or the
//!   environment variable `OLLAMA_API_KEY` / `ZAI_API_KEY`), sent to that provider only.
//!
//! Every provider is cached for a few minutes and backs off after a failure, so a widget on
//! several pages or several clients never multiplies the requests.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use serde_json::{json, Value};

use super::claude_app::{AppFile, Note};
use super::claude_cli;
use super::util::{iso_ms, mtime_ms, num, severity, tail_text};
use super::Paths;
use crate::platform::{HttpClient, Provider, ProviderCtx, Registry};

/// Base URLs (overridable so tests use a fake server).
#[derive(Clone)]
pub struct Endpoints {
    pub claude: String,
    pub ollama: String,
    pub zai: String,
    /// Claude Code's program (`None` = do not use it).
    pub claude_cli: Option<PathBuf>,
}

impl Default for Endpoints {
    fn default() -> Self {
        Endpoints {
            claude: "https://api.anthropic.com/api/oauth/usage".into(),
            ollama: "https://ollama.com/api/balance".into(),
            zai: "https://api.z.ai/api/monitor/usage/quota/limit".into(),
            claude_cli: None,
        }
    }
}

impl Endpoints {
    /// Development override: `RUSTBOX_CLAUDE_USAGE_URL`, `RUSTBOX_OLLAMA_URL`, `RUSTBOX_ZAI_URL`
    /// (http/https only). Tokens go wherever these point, so leave them unset in normal use.
    pub fn from_env() -> Endpoints {
        let mut e = Endpoints::default();
        let pick = |var: &str, slot: &mut String| {
            if let Some(v) = std::env::var(var).ok().filter(|v| super::util::split_url(v).is_some()) {
                *slot = v;
            }
        };
        pick("RUSTBOX_CLAUDE_USAGE_URL", &mut e.claude);
        // a fake endpoint must not be mixed with the real account
        e.claude_cli = (e.claude == Endpoints::default().claude).then(claude_cli::find).flatten();
        pick("RUSTBOX_OLLAMA_URL", &mut e.ollama);
        pick("RUSTBOX_ZAI_URL", &mut e.zai);
        e
    }
}

/// Providers whose card exists but cannot be read by this version.
const UNSUPPORTED: [(&str, &str); 10] = [
    ("antigravity", "Antigravity"),
    ("grok", "Grok"),
    ("opencode", "OpenCode"),
    ("opencodego", "OpenCode Go"),
    ("minimax", "MiniMax"),
    ("commandcode", "Command Code"),
    ("cline", "Cline"),
    ("vibe", "Mistral Vibe"),
    ("kiro", "Kiro"),
    ("kimi", "Kimi"),
];

const HEALTHY_MS: i64 = 180_000;
const LOCAL_MS: i64 = 30_000;
const FAILED_MS: i64 = 300_000;

/// Pause between two requests to Claude's usage endpoint; doubles while it answers 429.
const DIRECT_MIN_MS: i64 = 300_000;
const DIRECT_MAX_MS: i64 = 3_600_000;
/// Pause between two runs of Claude Code's `/usage`, and after one that failed.
const CLI_MS: i64 = 900_000;
const CLI_FAILED_MS: i64 = 1_800_000;
/// Claude's numbers are shown without a warning for this long. The desktop app writes its notes
/// every quarter of an hour.
const CLAUDE_FRESH_MS: i64 = 1_500_000;
const CLAUDE_CACHE_MAX_AGE_MS: i64 = 7 * 24 * 60 * 60 * 1000;
const CLAUDE_CACHE_FILE: &str = "claude-quota-cache.json";
/// A sample waits this long for a running refresh, then answers with what it has.
const CLAUDE_WAIT: Duration = Duration::from_secs(6);

pub(super) fn limit(
    label: &str,
    percent: f64,
    resets: Option<i64>,
    window_s: Option<i64>,
    sev: Option<&str>,
    desc: Option<String>,
) -> Value {
    let percent = percent.clamp(0.0, 100.0);
    json!({
        "label": label,
        "percent": percent,
        "resets_at": resets,
        "window_s": window_s,
        "severity": sev.unwrap_or_else(|| severity(percent)),
        "desc": desc,
    })
}

fn card(id: &str, name: &str, plan: &str, limits: Vec<Value>, extra: Option<String>, now: i64) -> Value {
    json!({ "id": id, "name": name, "plan": plan, "limits": limits, "extra": extra,
            "updated_at": now, "error": null })
}

fn error_card(id: &str, name: &str, error: &str) -> Value {
    json!({ "id": id, "name": name, "plan": "", "limits": [], "extra": null,
            "updated_at": null, "error": error })
}

fn display_name(id: &str) -> String {
    match id {
        "claude" => "Claude".into(),
        "codex" => "Codex".into(),
        "ollama" => "Ollama".into(),
        "zai" => "Z.ai".into(),
        other => UNSUPPORTED
            .iter()
            .find(|(i, _)| *i == other)
            .map_or_else(|| other.to_string(), |(_, n)| (*n).to_string()),
    }
}

// ---------------------------------------------------------------- Claude

/// `(access token, plan label, expires_at ms)` from the credentials file.
fn read_claude_credentials(path: &Path) -> Result<(String, String, Option<i64>)> {
    let text = std::fs::read_to_string(path)
        .map_err(|_| anyhow::anyhow!("Claude Code is not signed in on this PC"))?;
    let v: Value = serde_json::from_str(&text)
        .map_err(|_| anyhow::anyhow!("Claude Code's sign-in file is not readable"))?;
    let o = &v["claudeAiOauth"];
    let token = o["accessToken"]
        .as_str()
        .filter(|t| !t.is_empty())
        .ok_or_else(|| anyhow::anyhow!("Claude Code has no sign-in token (log in with `claude`)"))?;
    let plan = claude_plan(o["subscriptionType"].as_str(), o["rateLimitTier"].as_str());
    Ok((token.to_string(), plan, o["expiresAt"].as_i64()))
}

/// `(organisation, plan label)` of Claude Code's sign-in.
fn claude_membership(path: &Path) -> (Option<String>, String) {
    let text = std::fs::read_to_string(path).unwrap_or_default();
    let v: Value = serde_json::from_str(&text).unwrap_or_default();
    let o = &v["claudeAiOauth"];
    let org = o["organizationUuid"].as_str().filter(|s| !s.is_empty()).map(str::to_string);
    let plan = o.is_object().then(|| claude_plan(o["subscriptionType"].as_str(), o["rateLimitTier"].as_str()));
    (org, plan.unwrap_or_default())
}

fn claude_plan(sub: Option<&str>, tier: Option<&str>) -> String {
    let s = match sub {
        Some("team") => "Team".to_string(),
        Some("max") => "Max".into(),
        Some("pro") => "Pro".into(),
        Some("enterprise") => "Enterprise".into(),
        Some(o) => o.to_string(),
        None => String::new(),
    };
    // `max_5x` / `max_20x`
    let mult = tier.and_then(|t| {
        t.split('_')
            .find(|p| p.len() > 1 && p.ends_with('x') && p[..p.len() - 1].chars().all(|c| c.is_ascii_digit()))
    });
    match mult {
        Some(m) if s.is_empty() => format!("Max {m}"),
        Some(m) if s == "Max" => format!("Max {m}"),
        Some(m) => format!("{s} · Max {m}"),
        None if s.is_empty() => "Claude".into(),
        None => s,
    }
}

/// The limits of an `oauth/usage` answer (new `limits[]` format, legacy `five_hour`/`seven_day`, spend).
pub fn parse_claude_limits(root: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    if let Some(list) = root["limits"].as_array() {
        for l in list {
            let kind = l["kind"].as_str().unwrap_or("");
            let model = l["scope"]["model"]["display_name"].as_str();
            let (label, window) = match kind {
                "session" => ("5-hour session".to_string(), Some(5 * 3600)),
                "weekly_all" => ("Weekly".into(), Some(7 * 86400)),
                "weekly_scoped" => (format!("Weekly · {}", model.unwrap_or("model")), Some(7 * 86400)),
                "" => ("Limit".into(), None),
                k => (k.to_string(), None),
            };
            out.push(limit(
                &label,
                num(&l["percent"]).unwrap_or(0.0),
                l["resets_at"].as_str().and_then(iso_ms),
                window,
                l["severity"].as_str(),
                None,
            ));
        }
    }
    if out.is_empty() {
        for (key, label, window) in [("five_hour", "5-hour session", 18_000), ("seven_day", "Weekly", 604_800)] {
            if root[key].is_object() {
                out.push(limit(
                    label,
                    num(&root[key]["utilization"]).unwrap_or(0.0),
                    root[key]["resets_at"].as_str().and_then(iso_ms),
                    Some(window),
                    None,
                    None,
                ));
            }
        }
    }
    if out.is_empty() && root["spend"].is_object() && root["spend"]["enabled"] != json!(false) {
        let money = |k: &str| {
            let m = &root["spend"][k];
            let minor = m["amount_minor"].as_f64()?;
            let exp = m["exponent"].as_i64().unwrap_or(2).clamp(0, 6) as i32;
            Some(minor / 10f64.powi(exp))
        };
        let (used, lim) = (money("used"), money("limit"));
        let pct = num(&root["spend"]["percent"]).or_else(|| match (used, lim) {
            (Some(u), Some(l)) if l > 0.0 => Some(u / l * 100.0),
            _ => None,
        });
        if let Some(p) = pct {
            let desc = used.zip(lim).map(|(u, l)| format!("${u:.2} / ${l:.2}"));
            out.push(limit("Monthly spend", p, None, None, root["spend"]["severity"].as_str(), desc));
        }
    }
    out
}

fn claude_extra(root: &Value) -> Option<String> {
    let x = &root["extra_usage"];
    if !x.is_object() {
        return None;
    }
    let reached = x["spend_limit_reached"].as_bool().unwrap_or(false);
    let enabled = x["is_enabled"].as_bool().unwrap_or(false);
    let util = num(&x["utilization"]).unwrap_or(0.0);
    match (reached, enabled) {
        (true, true) => Some(format!("Limit reached · Extra usage on · {util:.0}%")),
        (true, false) => Some("Limit reached".into()),
        (false, true) => Some(format!("Extra usage on · {util:.0}%")),
        _ => None,
    }
}

/// Why Claude's endpoint gave no numbers.
struct Refused {
    why: String,
    /// It asked us to slow down (seconds, when it said how long).
    throttled: Option<i64>,
}

impl From<anyhow::Error> for Refused {
    fn from(e: anyhow::Error) -> Self {
        Refused { why: e.to_string(), throttled: None }
    }
}

fn fetch_claude(http: &HttpClient, paths: &Paths, ep: &Endpoints, now: i64) -> std::result::Result<Value, Refused> {
    let (token, plan, expires) = read_claude_credentials(&paths.claude_dir().join(".credentials.json"))?;
    if expires.is_some_and(|e| e > 0 && e <= now) {
        return Err(anyhow::anyhow!("The Claude sign-in expired; it refreshes when Claude Code runs").into());
    }
    let auth = format!("Bearer {token}");
    let (status, wait, body) = http
        .get_json_status(
            &ep.claude,
            &[
                ("Authorization", &auth),
                ("anthropic-beta", "oauth-2025-04-20"),
                ("Accept", "application/json"),
            ],
        )
        .map_err(|e| anyhow::anyhow!("Could not fetch Claude quota: {}", short_error(&e)))?;
    if status != 200 {
        return Err(Refused {
            why: format!("Could not fetch Claude quota: http status {status}"),
            throttled: (status == 429).then_some(wait.unwrap_or(0) as i64),
        });
    }
    let limits = parse_claude_limits(&body);
    if limits.is_empty() {
        return Err(anyhow::anyhow!("Anthropic sent a quota reply this version does not recognize").into());
    }
    Ok(card("claude", "Claude", &plan, limits, claude_extra(&body), now))
}

/// Which account Claude Code is signed in to (a hash): its numbers survive a renewed token but
/// not a change of account.
fn claude_account(paths: &Paths) -> String {
    use sha2::{Digest, Sha256};
    let dir = paths.claude_dir();
    let file = [dir.join(".claude.json"), paths.home.join(".claude.json")].into_iter().find(|p| p.is_file());
    let id = file
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v["oauthAccount"]["accountUuid"].as_str().map(str::to_string))
        .unwrap_or_default();
    hex::encode(&Sha256::digest(id.as_bytes())[..8])
}

fn has_limits(card: &Value) -> bool {
    card["limits"].as_array().is_some_and(|l| !l.is_empty())
}

/// The reading an earlier run of the agent left. The file holds only the card and the account hash.
fn cached_claude(data_dir: &Path, account: &str, now: i64) -> Option<Value> {
    let data = std::fs::read(data_dir.join(CLAUDE_CACHE_FILE)).ok()?;
    let mut cached: Value = serde_json::from_slice(&data).ok()?;
    let card = cached["card"].take();
    let age = now.checked_sub(card["updated_at"].as_i64()?)?;
    // files of the previous version have no `account`
    let same = cached["account"].as_str().is_none_or(|a| a == account);
    (same && card["id"] == "claude" && has_limits(&card) && (0..=CLAUDE_CACHE_MAX_AGE_MS).contains(&age)).then_some(card)
}

/// Windows that ended since the reading start again from zero.
fn roll_over(card: &mut Value, now: i64) {
    for l in card["limits"].as_array_mut().into_iter().flatten() {
        if l["resets_at"].as_i64().is_some_and(|r| r <= now) {
            l["percent"] = json!(0.0);
            l["severity"] = json!("normal");
            l["resets_at"] = Value::Null;
        }
    }
}

/// Claude's numbers and when each of the two sources may be asked again (unix ms).
#[derive(Default)]
struct Claude {
    card: Option<Value>,
    error: Option<String>,
    loaded: bool,
    busy: bool,
    next_at: i64,
    direct_at: i64,
    direct_wait: i64,
    cli_at: i64,
    signed_in: Option<i64>,
    account: String,
    /// Organisation Claude Code is signed in to, and its plan.
    org: Option<String>,
    plan: String,
    app: AppFile,
    /// When the five-hour and the weekly window end, from a source that says so.
    ends: [Option<i64>; 2],
}

/// Labels of the two limits every source knows.
const CLAUDE_LIMITS: [&str; 2] = ["5-hour session", "Weekly"];

/// When the two windows of a card end; estimates do not count.
fn window_ends(card: &Value) -> [Option<i64>; 2] {
    CLAUDE_LIMITS.map(|label| {
        let list = card["limits"].as_array()?;
        let l = list.iter().find(|l| l["label"] == label && l["about"] != true)?;
        l["resets_at"].as_i64()
    })
}

impl Claude {
    /// Take the desktop app's note unless something newer is known.
    fn take_note(&mut self, r: &Note, now: i64) {
        if self.card.as_ref().is_some_and(|c| c["updated_at"].as_i64().unwrap_or(0) >= r.at) {
            return;
        }
        // the exact ends belong to Claude Code's account
        let ends = if self.org.as_ref() == Some(&r.org) { self.ends } else { [None; 2] };
        let near = |end: &i64| r.resets_about.is_none_or(|a| (end - a).abs() <= 25 * 60_000);
        let exact = ends[0].filter(|e| *e > now && r.five_hour > 0.0).filter(near);
        let mut session = limit(CLAUDE_LIMITS[0], r.five_hour, exact.or(r.resets_about), Some(18_000), None, None);
        if exact.is_none() && r.resets_about.is_some() {
            session["about"] = json!(true);
        }
        let weekly = limit(CLAUDE_LIMITS[1], r.weekly, ends[1].filter(|e| *e > now), Some(604_800), None, None);
        self.card = Some(card("claude", "Claude", &self.plan, vec![session, weekly], None, r.at));
        self.error = None;
    }

    /// The numbers are fresh, but not when the windows end: worth a question to the endpoint.
    fn ends_unknown(&self, now: i64) -> bool {
        let Some(list) = self.card.as_ref().and_then(|c| c["limits"].as_array()) else {
            return true;
        };
        list.iter()
            .filter(|l| l["percent"].as_f64().unwrap_or(0.0) > 0.0)
            .any(|l| l["about"] == true || l["resets_at"].as_i64().is_none_or(|r| r <= now))
    }

    /// What the widget gets: the last reading, with the reason next to it once it is old.
    fn shown(&self, now: i64) -> Value {
        let Some(mut c) = self.card.clone() else {
            return error_card("claude", "Claude", self.error.as_deref().unwrap_or("waiting"));
        };
        roll_over(&mut c, now);
        if now - c["updated_at"].as_i64().unwrap_or(0) > CLAUDE_FRESH_MS {
            c["error"] = json!(self.error.as_deref().unwrap_or("waiting"));
        }
        c
    }
}

/// One round: the endpoint when it may be asked, else (or when it refuses) Claude Code.
fn refresh_claude(state: &Mutex<Claude>, http: &HttpClient, data_dir: &Path, paths: &Paths, ep: &Endpoints, now: i64) {
    let (direct_due, cli_due, mut wait) = {
        let s = lock(state);
        (s.direct_at <= now, s.cli_at <= now, s.direct_wait.max(DIRECT_MIN_MS))
    };
    let (mut card, mut error, mut direct_at, mut cli_at) = (None, None, None, None);
    if direct_due {
        match fetch_claude(http, paths, ep, now) {
            Ok(c) => {
                card = Some(c);
                wait = (wait / 2).max(DIRECT_MIN_MS);
            }
            Err(r) => {
                if let Some(s) = r.throttled {
                    wait = (wait * 2).max(s * 1000).min(DIRECT_MAX_MS);
                }
                error = Some(r.why);
            }
        }
        direct_at = Some(now + wait);
    }
    let signed_in = read_claude_credentials(&paths.claude_dir().join(".credentials.json"));
    if let (None, true, Some(cli), Ok((_, plan, _))) = (&card, cli_due, &ep.claude_cli, &signed_in) {
        match claude_cli::limits(cli, data_dir, now) {
            Ok(l) => {
                card = Some(self::card("claude", "Claude", plan, l, None, now));
                cli_at = Some(now + CLI_MS);
            }
            Err(e) => {
                error.get_or_insert_with(|| e.to_string());
                cli_at = Some(now + CLI_FAILED_MS);
            }
        }
    }
    let mut s = lock(state);
    s.busy = false;
    s.direct_wait = wait;
    s.direct_at = direct_at.unwrap_or(s.direct_at);
    s.cli_at = cli_at.unwrap_or(s.cli_at);
    let next = match (&card, &ep.claude_cli) {
        (Some(_), _) => now + DIRECT_MIN_MS,
        (None, Some(_)) => s.direct_at.min(s.cli_at),
        (None, None) => s.direct_at,
    };
    s.next_at = next.max(now + 60_000);
    match card {
        Some(c) => {
            let data = json!({ "account": s.account, "card": c });
            s.ends = window_ends(&c);
            s.card = Some(c);
            s.error = None;
            drop(s);
            if let Ok(bytes) = serde_json::to_vec(&data) {
                let _ = crate::store::write_atomic(&data_dir.join(CLAUDE_CACHE_FILE), &bytes);
            }
        }
        None => s.error = error.or(s.error.take()),
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// An HTTP error cut short (ureq errors never carry request headers, but be safe).
fn short_error(e: &anyhow::Error) -> String {
    e.to_string().chars().take(120).collect()
}

// ---------------------------------------------------------------- Codex

fn newest_rollouts(root: &Path, take: usize) -> Vec<(i64, PathBuf)> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<(i64, PathBuf)>) {
        let Ok(rd) = std::fs::read_dir(dir) else { return };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < 5 {
                    walk(&p, depth + 1, out);
                }
            } else if p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("rollout-") && n.ends_with(".jsonl"))
            {
                if let Some(t) = mtime_ms(&p) {
                    out.push((t, p));
                }
            }
        }
    }
    let mut v = Vec::new();
    walk(root, 0, &mut v);
    v.sort_by_key(|f| std::cmp::Reverse(f.0));
    v.truncate(take);
    v
}

/// Does this `rate_limits` object say anything? Some answers carry it without a single window
/// (seen with `limit_id: "premium"`).
fn has_reading(rl: &Value) -> bool {
    rl["primary"].is_object()
        || rl["secondary"].is_object()
        || rl["credits"]["has_credits"].as_bool() == Some(true)
        || rl["credits"]["unlimited"].as_bool() == Some(true)
}

/// Reads the codex card from the newest session log with limits; also the details of the latest
/// local session.
fn read_codex(files: &[(i64, PathBuf)], now: i64) -> Result<(Value, Option<Value>)> {
    let mut latest: Option<Value> = None;
    for (mtime, file) in files {
        let mtime = *mtime;
        // a long answer or a screenshot can push the last reading far from the end of the file
        let text = [512 * 1024, 12 * 1024 * 1024].iter().find_map(|n| tail_text(file, *n).filter(|t| t.contains("\"rate_limits\":{")));
        let Some(text) = text else { continue };
        let mut rate: Option<Value> = None;
        let mut empty = false;
        let mut tokens: Option<Value> = None;
        let mut model: Option<String> = None;
        for line in text.lines().rev() {
            if rate.is_none() && line.contains("\"rate_limits\"") {
                if let Ok(v) = serde_json::from_str::<Value>(line) {
                    let rl = &v["payload"]["rate_limits"];
                    if rl.is_object() {
                        if tokens.is_none() && v["payload"]["info"].is_object() {
                            tokens = Some(v["payload"]["info"].clone());
                        }
                        if has_reading(rl) {
                            rate = Some(rl.clone());
                        } else {
                            empty = true;
                        }
                    }
                }
            }
            if model.is_none() && line.contains("\"turn_context\"") {
                if let Ok(v) = serde_json::from_str::<Value>(line) {
                    model = v["payload"]["model"].as_str().map(String::from);
                }
            }
            if rate.is_some() && model.is_some() {
                break;
            }
        }
        if rate.is_none() && !empty {
            continue;
        }
        if latest.is_none() {
            let cwd = super::util::head_line(file, 64 * 1024)
                .and_then(|l| serde_json::from_str::<Value>(&l).ok())
                .and_then(|v| v["payload"]["cwd"].as_str().map(String::from));
            latest = Some(json!({
                "model": model,
                // only the folder name, never the full path
                "folder": cwd.as_deref().and_then(|c| c.rsplit(['/', '\\']).find(|p| !p.is_empty())),
                "context_used": tokens.as_ref().and_then(|t| num(&t["last_token_usage"]["total_tokens"])),
                "context_window": tokens.as_ref().and_then(|t| num(&t["model_context_window"])),
                "updated_at": mtime,
            }));
        }
        let Some(rl) = rate else { continue };
        let mut limits = Vec::new();
        for key in ["primary", "secondary"] {
            let w = &rl[key];
            if !w.is_object() {
                continue;
            }
            let mins = num(&w["window_minutes"]).unwrap_or(0.0) as i64;
            let label = match mins {
                300 => "5-hour".to_string(),
                10080 => "Weekly".into(),
                m if m >= 1440 => format!("{}-day", m / 1440),
                m if m > 0 => format!("{}-hour", m / 60),
                _ => key.to_string(),
            };
            let mut resets = w["resets_at"]
                .as_i64()
                .map(|s| s * 1000)
                .or_else(|| num(&w["resets_in_seconds"]).map(|s| mtime + (s * 1000.0) as i64));
            let mut pct = num(&w["used_percent"]).unwrap_or(0.0);
            // a window that already rolled over since the log line was written starts from zero again
            if resets.is_some_and(|r| r <= now) {
                pct = 0.0;
                resets = None;
            }
            limits.push(limit(&label, pct, resets, (mins > 0).then_some(mins * 60), None, None));
        }
        let c = &rl["credits"];
        let extra = if c["unlimited"].as_bool() == Some(true) {
            Some("Credits: unlimited".to_string())
        } else if c["has_credits"].as_bool() == Some(true) {
            num(&c["balance"]).map(|b| format!("Credits: {b:.0}"))
        } else {
            None
        };
        let plan = rl["plan_type"].as_str().map_or_else(|| "Codex".into(), capitalize);
        return Ok((card("codex", "Codex", &plan, limits, extra, mtime), latest));
    }
    anyhow::bail!("No Codex rate-limit data in the recent sessions")
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().collect::<String>() + c.as_str())
}

// ---------------------------------------------------------------- key based providers

fn api_key(ctx: &ProviderCtx, secret: &str, var: &str) -> Option<String> {
    ctx.secrets
        .get(secret)
        .or_else(|| std::env::var(var).ok())
        .map(|k| k.trim().to_string())
        .filter(|k| !k.is_empty())
}

fn window_label(sec: Option<i64>) -> &'static str {
    match sec.map(|s| s as f64 / 86400.0) {
        Some(d) if (6.0..=8.0).contains(&d) => "Weekly",
        Some(d) if (27.0..=32.0).contains(&d) => "Monthly",
        _ => "Credits",
    }
}

type Reading = (Vec<Value>, Option<String>, Option<String>);

/// Parses `GET ollama.com/api/balance` into `(limits, extra, plan)`.
pub fn parse_ollama(body: &Value, now: i64) -> Option<Reading> {
    let inc = &body["included"];
    let usd = |v: &Value| num(v).filter(|n| *n >= 0.0);
    let mut limits = Vec::new();
    let mut plan = None;
    match (usd(&inc["allowance_usd"]), usd(&inc["balance_usd"])) {
        (Some(allow), Some(bal)) if allow > 0.0 => {
            let from = inc["period"]["from"].as_str().and_then(iso_ms);
            let until = inc["period"]["until"].as_str().and_then(iso_ms);
            let window = from
                .zip(until)
                .filter(|(f, u)| u > f && *f <= now)
                .map(|(f, u)| (u - f) / 1000);
            limits.push(limit(window_label(window), (allow - bal) / allow * 100.0, until, window, None, None));
            plan = Some(format!("${bal:.2} left"));
        }
        _ => {
            for (key, label, w) in [("session", "Session", None), ("weekly", "Weekly", Some(7 * 86400))] {
                if let Some(rem) = num(&inc[key]["remaining_percent"]) {
                    limits.push(limit(label, 100.0 - rem, inc[key]["resets_at"].as_str().and_then(iso_ms), w, None, None));
                }
            }
        }
    }
    let purchased = usd(&body["purchased"]["balance_usd"]);
    if limits.is_empty() && purchased.is_none() {
        return None;
    }
    let extra = purchased
        .filter(|p| *p > 0.0 || limits.is_empty())
        .map(|p| format!("Purchased ${p:.2}"));
    Some((limits, extra, plan))
}

/// Parses `GET api.z.ai/api/monitor/usage/quota/limit` into `(limits, plan)`.
pub fn parse_zai(body: &Value) -> Option<(Vec<Value>, Option<String>)> {
    let d = &body["data"];
    let list = d["limits"].as_array()?;
    let mut out = Vec::new();
    for (unit, label) in [(3, "5-hour"), (6, "Weekly")] {
        let Some(e) = list.iter().find(|l| num(&l["unit"]) == Some(f64::from(unit))) else { continue };
        let Some(p) = num(&e["percentage"]) else { continue };
        let n = num(&e["number"]).unwrap_or(0.0) as i64;
        let window = if unit == 3 { n * 3600 } else { n * 7 * 86400 };
        let reset = num(&e["nextResetTime"]).filter(|r| *r > 0.0).map(|r| r as i64);
        out.push(limit(label, p, reset, (window > 0).then_some(window), None, None));
    }
    if out.is_empty() {
        return None;
    }
    let plan = d["level"].as_str().map(str::trim).filter(|l| !l.is_empty()).map(String::from);
    Some((out, plan))
}

fn fetch_keyed(ctx: &ProviderCtx, id: &str, ep: &Endpoints, now: i64) -> Result<Value> {
    let (name, secret, var, url, default_plan) = match id {
        "ollama" => ("Ollama", "ollama_api_key", "OLLAMA_API_KEY", &ep.ollama, "Ollama Cloud"),
        _ => ("Z.ai", "zai_api_key", "ZAI_API_KEY", &ep.zai, "GLM Coding Plan"),
    };
    let key = api_key(ctx, secret, var)
        .ok_or_else(|| anyhow::anyhow!("Store an API key as the secret `{secret}` (or set {var})"))?;
    let auth = format!("Bearer {key}");
    let body = ctx
        .http
        .get_json(url, &[("Authorization", &auth), ("Accept", "application/json")])
        .map_err(|e| anyhow::anyhow!("Could not fetch {name} quota: {}", short_error(&e)))?;
    if id == "ollama" {
        let (limits, extra, plan) = parse_ollama(&body, now)
            .ok_or_else(|| anyhow::anyhow!("Ollama sent a reply this version does not recognize"))?;
        Ok(card(id, name, plan.as_deref().unwrap_or(default_plan), limits, extra, now))
    } else {
        let (limits, plan) = parse_zai(&body)
            .ok_or_else(|| anyhow::anyhow!("Z.ai sent a reply this version does not recognize"))?;
        Ok(card(id, name, plan.as_deref().unwrap_or(default_plan), limits, None, now))
    }
}

// ---------------------------------------------------------------- feed

#[derive(Default)]
struct Slot {
    card: Option<Value>,
    next_at: i64,
}

struct Quotas {
    paths: Paths,
    ep: Endpoints,
    slots: Mutex<HashMap<String, Slot>>,
    codex_session: Mutex<Option<Value>>,
    /// Codex logs the last answer was read from; unchanged files are not read again.
    codex_seen: Mutex<Option<CodexSeen>>,
    claude: Arc<Mutex<Claude>>,
}

type CodexSeen = (Vec<(i64, PathBuf)>, (Value, Option<Value>));

impl Quotas {
    fn new(paths: Paths, ep: Endpoints) -> Quotas {
        Quotas { paths, ep, slots: Mutex::default(), codex_session: Mutex::default(), codex_seen: Mutex::default(), claude: Arc::default() }
    }

    /// Never blocks for long and never starts two refreshes at once, however many feeds ask.
    fn claude_card(&self, ctx: &ProviderCtx, now: i64) -> Value {
        let credentials = self.paths.claude_dir().join(".credentials.json");
        let signed_in = mtime_ms(&credentials);
        let (start, noted) = {
            let mut s = lock(&self.claude);
            if !s.loaded || s.signed_in != signed_in {
                let account = claude_account(&self.paths);
                if s.loaded && s.account != account {
                    (s.card, s.ends) = (None, [None; 2]);
                }
                if !s.loaded {
                    s.card = cached_claude(&ctx.data_dir, &account, now);
                    s.ends = s.card.as_ref().map(window_ends).unwrap_or_default();
                }
                (s.org, s.plan) = claude_membership(&credentials);
                // a new or renewed sign-in is tried at once
                (s.loaded, s.signed_in, s.account) = (true, signed_in, account);
                (s.next_at, s.direct_at) = (0, 0);
                s.error = None;
            }
            let note = s.app.note(&self.paths.claude_app_dirs());
            let note = note.filter(|r| (-60_000..=CLAUDE_FRESH_MS).contains(&(now - r.at)));
            let due = match &note {
                // the app does the work: at most ask when the windows end, once per window
                Some(r) => {
                    s.take_note(r, now);
                    s.org.as_ref() == Some(&r.org) && s.ends_unknown(now) && s.direct_at <= now
                }
                None => s.next_at <= now,
            };
            let start = !s.busy && due;
            s.busy |= start;
            (start, note.is_some())
        };
        if start {
            let (tx, rx) = mpsc::channel();
            let (state, http, dir) = (self.claude.clone(), ctx.http.clone(), ctx.data_dir.clone());
            let (paths, mut ep) = (self.paths.clone(), self.ep.clone());
            if noted {
                ep.claude_cli = None; // no other program for a detail
            }
            let spawned = std::thread::Builder::new().name("rustbox-claude".into()).spawn(move || {
                refresh_claude(&state, &http, &dir, &paths, &ep, now);
                let _ = tx.send(());
            });
            match spawned {
                Ok(_) => {
                    let _ = rx.recv_timeout(CLAUDE_WAIT);
                }
                Err(_) => lock(&self.claude).busy = false,
            }
        }
        // another feed may be asking right now: with nothing to show yet, wait for its answer
        let until = std::time::Instant::now() + CLAUDE_WAIT;
        loop {
            let s = lock(&self.claude);
            if !s.busy || s.card.is_some() || std::time::Instant::now() >= until {
                return s.shown(now);
            }
            drop(s);
            std::thread::sleep(Duration::from_millis(40));
        }
    }

    fn codex_card(&self, now: i64) -> Result<Value> {
        let root = self.paths.codex_dir().join("sessions");
        if !root.is_dir() {
            anyhow::bail!("No Codex sessions on this PC");
        }
        let files = newest_rollouts(&root, 12);
        let mut seen = lock(&self.codex_seen);
        if seen.as_ref().is_none_or(|(f, _)| *f != files) {
            let read = read_codex(&files, now)?;
            *seen = Some((files, read));
        }
        let (mut card, session) = seen.as_ref().map(|(_, r)| r.clone()).unwrap_or_default();
        roll_over(&mut card, now);
        *lock(&self.codex_session) = session;
        Ok(card)
    }

    fn card_for(&self, ctx: &ProviderCtx, id: &str, now: i64) -> Value {
        if let Some((_, name)) = UNSUPPORTED.iter().find(|(i, _)| *i == id) {
            return error_card(id, name, "Not supported by RustBox yet");
        }
        if id == "claude" {
            return self.claude_card(ctx, now);
        }
        if !matches!(id, "codex" | "ollama" | "zai") {
            return error_card(id, &display_name(id), "Unknown provider");
        }
        let (prev, due) = {
            let slots = lock(&self.slots);
            let s = slots.get(id);
            (s.and_then(|s| s.card.clone()), s.is_none_or(|s| s.next_at <= now))
        };
        if !due {
            return prev.unwrap_or_else(|| error_card(id, &display_name(id), "waiting"));
        }
        let local = id == "codex";
        let result = if local { self.codex_card(now) } else { fetch_keyed(ctx, id, &self.ep, now) };
        let (card, delay) = match result {
            Ok(c) => (c, if local { LOCAL_MS } else { HEALTHY_MS }),
            Err(e) => {
                // keep the last good reading next to the error
                let mut c = prev.filter(has_limits).unwrap_or_else(|| error_card(id, &display_name(id), ""));
                roll_over(&mut c, now);
                c["error"] = json!(e.to_string());
                (c, if local { LOCAL_MS } else { FAILED_MS })
            }
        };
        lock(&self.slots).insert(id.to_string(), Slot { card: Some(card.clone()), next_at: now + delay });
        card
    }
}

impl Provider for Quotas {
    fn name(&self) -> &'static str {
        "quotas"
    }

    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(30)
    }

    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let param = param.unwrap_or("");
        let (list, on) = param.split_once('|').unwrap_or((param, "true"));
        if on == "false" || list.is_empty() {
            return Ok(json!({ "providers": [], "codex_session": null }));
        }
        let now = ctx.clock.now_ms() as i64;
        let mut seen = Vec::new();
        let mut cards = Vec::new();
        for id in list.split(',').map(str::trim).filter(|s| !s.is_empty()) {
            if seen.contains(&id) {
                continue;
            }
            seen.push(id);
            cards.push(self.card_for(ctx, id, now));
        }
        let session = if seen.contains(&"codex") { self.codex_session.lock().unwrap().clone() } else { None };
        Ok(json!({ "providers": cards, "codex_session": session }))
    }
}

pub fn register(reg: &mut Registry, paths: Paths, ep: Endpoints) {
    reg.register_provider(Box::new(Quotas::new(paths, ep)));
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::platform::{HttpClient, MemSecretStore, SecretStore, WidgetDataStore};
    use crate::server::ManualClock;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    /// Fake server: `route(path, authorization header) -> (status, body)`.
    pub(crate) fn serve(route: impl Fn(&str, &str) -> (u16, String) + Send + 'static) -> String {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { break };
                let mut buf = [0u8; 8192];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).to_string();
                // drain a request body (POST) before answering, or the client sees a reset
                let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(60)));
                while s.read(&mut buf).is_ok_and(|n| n > 0) {}
                let path = req.split_whitespace().nth(1).unwrap_or("/").to_string();
                let auth = req
                    .lines()
                    .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
                    .and_then(|l| l.split_once(':').map(|x| x.1.trim().to_string()))
                    .unwrap_or_default();
                let (code, body) = route(&path, &auth);
                let head = format!(
                    "HTTP/1.1 {code} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = s.write_all(head.as_bytes());
                let _ = s.write_all(body.as_bytes());
            }
        });
        format!("http://{addr}")
    }

    pub(crate) fn ctx(dir: &Path, secrets: Arc<MemSecretStore>, now: u64) -> ProviderCtx {
        ProviderCtx {
            secrets,
            data_dir: dir.into(),
            widget_data: Arc::new(WidgetDataStore::open(dir).unwrap()),
            http: HttpClient::default(),
            clock: Arc::new(ManualClock::new(now)),
        }
    }

    pub(crate) fn write(path: &Path, text: &str) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    const USAGE: &str = r#"{"limits":[
        {"kind":"session","percent":42.5,"resets_at":"2030-01-01T05:00:00Z","severity":"normal"},
        {"kind":"weekly_all","percent":81,"resets_at":"2030-01-05T00:00:00Z"},
        {"kind":"weekly_scoped","percent":10,"scope":{"model":{"display_name":"Opus"}}}],
        "extra_usage":{"is_enabled":true,"utilization":12.4}}"#;

    fn quotas(home: &Path, ep: Endpoints) -> Quotas {
        Quotas::new(Paths { home: home.into() }, ep)
    }

    #[test]
    fn claude_limits_and_plan() {
        let v: Value = serde_json::from_str(USAGE).unwrap();
        let l = parse_claude_limits(&v);
        assert_eq!(l.len(), 3);
        assert_eq!(l[0]["label"], "5-hour session");
        assert_eq!(l[1]["severity"], "warning");
        assert_eq!(l[2]["label"], "Weekly · Opus");
        assert_eq!(claude_extra(&v).unwrap(), "Extra usage on · 12%");
        assert_eq!(claude_plan(Some("max"), Some("default_claude_max_5x")), "Max 5x");
        assert_eq!(claude_plan(Some("team"), None), "Team");
        let legacy: Value = serde_json::from_str(
            r#"{"five_hour":{"utilization":3,"resets_at":"2030-01-01T00:00:00Z"},"seven_day":{"utilization":50}}"#,
        )
        .unwrap();
        assert_eq!(parse_claude_limits(&legacy).len(), 2);
    }

    #[test]
    fn claude_sends_the_token_only_to_the_endpoint_and_never_leaks_it() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        write(
            &home.join(".claude/.credentials.json"),
            r#"{"claudeAiOauth":{"accessToken":"sk-ant-secret-token","expiresAt":9999999999999,"subscriptionType":"pro"}}"#,
        );
        let url = serve(|path, auth| {
            assert_eq!(path, "/usage");
            if auth == "Bearer sk-ant-secret-token" {
                (200, USAGE.to_string())
            } else {
                (401, "{}".into())
            }
        });
        let q = quotas(&home, Endpoints { claude: format!("{url}/usage"), ..Endpoints::default() });
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()), 1_000);
        let d = q.sample(&c, Some("claude|true")).unwrap();
        let card = &d["providers"][0];
        assert_eq!(card["plan"], "Pro");
        assert_eq!(card["limits"][0]["percent"], 42.5);
        assert!(card["error"].is_null());
        assert!(!d.to_string().contains("secret-token"));
    }

    #[test]
    fn claude_failure_keeps_the_last_reading_and_backs_off() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        write(
            &home.join(".claude/.credentials.json"),
            r#"{"claudeAiOauth":{"accessToken":"tok","subscriptionType":"max"}}"#,
        );
        let hits = Arc::new(AtomicUsize::new(0));
        let h2 = hits.clone();
        let url = serve(move |_, _| {
            if h2.fetch_add(1, Ordering::SeqCst) == 0 {
                (200, USAGE.to_string())
            } else {
                (429, "{}".into())
            }
        });
        let q = quotas(&home, Endpoints { claude: format!("{url}/u"), ..Endpoints::default() });
        let secrets = Arc::new(MemSecretStore::new());
        q.sample(&ctx(dir.path(), secrets.clone(), 1_000), Some("claude|true")).unwrap();
        // within the cache window: no second request
        q.sample(&ctx(dir.path(), secrets.clone(), 60_000), Some("claude|true")).unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        let d = q.sample(&ctx(dir.path(), secrets.clone(), 302_000), Some("claude|true")).unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        let card = &d["providers"][0];
        assert_eq!(card["limits"][0]["percent"], 42.5, "old reading kept");
        assert!(card["error"].is_null(), "a recent reading needs no warning");
        // the endpoint asked for a break: the pause doubled to ten minutes
        q.sample(&ctx(dir.path(), secrets.clone(), 800_000), Some("claude|true")).unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        // an old reading stays, but says why
        let d = q.sample(&ctx(dir.path(), secrets, 1_700_000), Some("claude|true")).unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 3);
        assert_eq!(d["providers"][0]["limits"][0]["percent"], 42.5);
        assert!(d["providers"][0]["error"].as_str().unwrap().contains("429"));
        // Starting a new agent instance during a throttling period retains the reading.
        let restarted = quotas(&home, Endpoints { claude: format!("{url}/u"), ..Endpoints::default() });
        let d = restarted.sample(&ctx(dir.path(), Arc::new(MemSecretStore::new()), 1_700_000), Some("claude|true")).unwrap();
        assert_eq!(d["providers"][0]["limits"][0]["percent"], 42.5);
        // Claude Code renews its token every few hours: that must not blank the widget
        write(&home.join(".claude/.credentials.json"), r#"{"claudeAiOauth":{"accessToken":"renewed-token","subscriptionType":"max"}}"#);
        let _ = std::fs::File::options().write(true).open(home.join(".claude/.credentials.json")).unwrap()
            .set_modified(std::time::SystemTime::now() + Duration::from_secs(5));
        let d = q.sample(&ctx(dir.path(), Arc::new(MemSecretStore::new()), 1_701_000), Some("claude|true")).unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 5, "tried at once");
        assert_eq!(d["providers"][0]["limits"][0]["percent"], 42.5);
    }

    /// The desktop app's notes come first: no request while they are fresh, except for the end of a
    /// window, and Claude Code is not started at all.
    #[test]
    fn notes_of_the_desktop_app_come_first() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("home");
        const T: i64 = 1_798_178_665_000; // 15:04:25 in Seoul, the window ends at 20:00
        let minute = 60_000;
        let note = |samples: &[(i64, u32, u32)]| {
            let list: Vec<Value> = samples.iter().map(|(t, fh, sd)| json!({"t": t, "org": "org-1", "u": {"fh": fh, "sd": sd}})).collect();
            let path = home.join("Claude/plan-usage-history.json");
            write(&path, &json!({"version": 2, "samples": list}).to_string());
            let time = std::time::SystemTime::UNIX_EPOCH + Duration::from_millis(samples.last().unwrap().0 as u64);
            std::fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
        };
        write(
            &home.join(".claude/.credentials.json"),
            r#"{"claudeAiOauth":{"accessToken":"tok","subscriptionType":"pro","organizationUuid":"org-1"}}"#,
        );
        let hits = Arc::new(AtomicUsize::new(0));
        let h2 = hits.clone();
        let url = serve(move |_, _| match h2.fetch_add(1, Ordering::SeqCst) {
            0 => (429, "{}".into()),
            _ => (200, r#"{"limits":[{"kind":"session","percent":12,"resets_at":"2026-12-25T11:00:00Z"},{"kind":"weekly_all","percent":3,"resets_at":"2026-12-28T08:00:00Z"}]}"#.into()),
        });
        // a program that must not be started
        let cli = dir.path().join(if cfg!(windows) { "claude.exe" } else { "claude" });
        write(&cli, "not a program");
        let q = quotas(&home, Endpoints { claude: format!("{url}/u"), claude_cli: Some(cli), ..Endpoints::default() });
        let ask = |now: i64| q.sample(&ctx(dir.path(), Arc::new(MemSecretStore::new()), now as u64), Some("claude|true")).unwrap()["providers"][0].clone();

        note(&[(T, 0, 0), (T + 15 * minute, 8, 1)]);
        let c = ask(T + 16 * minute);
        assert_eq!((c["limits"][0]["percent"].as_f64(), c["limits"][1]["percent"].as_f64()), (Some(8.0), Some(1.0)));
        assert_eq!((c["plan"].as_str(), c["error"].is_null()), (Some("Pro"), true));
        // the endpoint was busy: the end of the window is an estimate, and says so
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!((c["limits"][0]["resets_at"].as_i64(), c["limits"][0]["about"] == true), (iso_ms("2026-12-25T11:00:00Z"), true));
        assert!(c["limits"][1]["resets_at"].is_null());
        // later it answers: exact ends, and its newer numbers
        let c = ask(T + 27 * minute);
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert_eq!((c["limits"][0]["percent"].as_f64(), c["limits"][0]["about"].is_null()), (Some(12.0), true));
        // from now on the notes are enough for this window
        for (i, fh) in [(2, 15), (3, 22), (4, 28), (5, 38)] {
            note(&[(T, 0, 0), (T + 15 * minute, 8, 1), (T + i * 15 * minute, fh, 4)]);
            let c = ask(T + i * 15 * minute + minute);
            assert_eq!((c["limits"][0]["percent"].as_f64(), c["error"].is_null()), (Some(f64::from(fh)), true));
            assert_eq!(c["limits"][0]["resets_at"].as_i64(), iso_ms("2026-12-25T11:00:00Z"));
            assert_eq!(c["limits"][1]["resets_at"].as_i64(), iso_ms("2026-12-28T08:00:00Z"));
        }
        assert_eq!(hits.load(Ordering::SeqCst), 2, "no further requests");
        // the app was closed: after a while the endpoint is asked again
        let c = ask(T + 110 * minute);
        assert_eq!((hits.load(Ordering::SeqCst), c["limits"][0]["percent"].as_f64()), (3, Some(12.0)));
    }

    #[test]
    fn several_feeds_share_one_request() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("h");
        write(&home.join(".claude/.credentials.json"), r#"{"claudeAiOauth":{"accessToken":"t"}}"#);
        let hits = Arc::new(AtomicUsize::new(0));
        let h2 = hits.clone();
        let url = serve(move |_, _| {
            h2.fetch_add(1, Ordering::SeqCst);
            (200, USAGE.to_string())
        });
        let q = quotas(&home, Endpoints { claude: format!("{url}/u"), ..Endpoints::default() });
        std::thread::scope(|s| {
            for _ in 0..4 {
                s.spawn(|| {
                    let d = q.sample(&ctx(dir.path(), Arc::new(MemSecretStore::new()), 1_000), Some("claude|true")).unwrap();
                    assert_eq!(d["providers"][0]["limits"][0]["percent"], 42.5, "every feed gets the answer");
                });
            }
        });
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_finished_window_starts_from_zero() {
        let mut c = card("claude", "Claude", "", vec![limit("5-hour", 97.0, Some(1_000), Some(18_000), None, None), limit("Weekly", 60.0, Some(9_000), None, None, None)], None, 1);
        roll_over(&mut c, 5_000);
        assert_eq!((c["limits"][0]["percent"].as_f64(), c["limits"][0]["severity"].as_str()), (Some(0.0), Some("normal")));
        assert_eq!(c["limits"][1]["percent"], 60.0);
    }

    #[test]
    fn codex_reading_behind_a_huge_line_is_found() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("h");
        let rl = r#"{"type":"event_msg","payload":{"type":"token_count","rate_limits":{"primary":{"used_percent":33.0,"window_minutes":300}}}}"#;
        let image = format!(r#"{{"type":"response_item","payload":"{}"}}"#, "A".repeat(900 * 1024));
        write(&home.join(".codex/sessions/2026/05/01/rollout-a.jsonl"), &format!("{rl}\n{image}\n"));
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()), 2_000_000);
        let d = quotas(&home, Endpoints::default()).sample(&c, Some("codex|true")).unwrap();
        assert_eq!(d["providers"][0]["limits"][0]["percent"], 33.0);
    }

    #[test]
    fn claude_without_sign_in_or_expired() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("h");
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()), 5_000);
        let d = quotas(&home, Endpoints::default()).sample(&c, Some("claude|true")).unwrap();
        assert!(d["providers"][0]["error"].as_str().unwrap().contains("not signed in"));
        write(&home.join(".claude/.credentials.json"), r#"{"claudeAiOauth":{"accessToken":"t","expiresAt":10}}"#);
        let d = quotas(&home, Endpoints::default()).sample(&c, Some("claude|true")).unwrap();
        assert!(d["providers"][0]["error"].as_str().unwrap().contains("expired"));
    }

    #[test]
    fn a_new_sign_in_is_tried_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("h");
        let url = serve(|_, _| (200, USAGE.to_string()));
        let q = quotas(&home, Endpoints { claude: format!("{url}/u"), ..Endpoints::default() });
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()), 1_000);
        let d = q.sample(&c, Some("claude|true")).unwrap();
        assert!(d["providers"][0]["error"].is_string());
        write(&home.join(".claude/.credentials.json"), r#"{"claudeAiOauth":{"accessToken":"t"}}"#);
        let d = q.sample(&c, Some("claude|true")).unwrap();
        assert!(d["providers"][0]["error"].is_null(), "no waiting for the back-off");
    }

    #[test]
    fn codex_reads_the_newest_session_log() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("h");
        let s = home.join(".codex/sessions/2026/05/01");
        let meta = r#"{"type":"session_meta","payload":{"cwd":"C:\\work\\my-project"}}"#;
        let ctxl = r#"{"type":"turn_context","payload":{"model":"gpt-5-codex"}}"#;
        let rl = r#"{"type":"event_msg","payload":{"type":"token_count","info":{"model_context_window":200000,"last_token_usage":{"total_tokens":50000}},"rate_limits":{"plan_type":"plus","primary":{"used_percent":33.0,"window_minutes":300,"resets_at":4102444800},"secondary":{"used_percent":90.0,"window_minutes":10080,"resets_at":1000},"credits":{"has_credits":true,"balance":"12"}}}}"#;
        write(&s.join("rollout-a.jsonl"), &format!("{meta}\n{ctxl}\n{rl}\n"));
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()), 2_000_000);
        let d = quotas(&home, Endpoints::default()).sample(&c, Some("codex|true")).unwrap();
        let card = &d["providers"][0];
        assert_eq!(card["plan"], "Plus");
        assert_eq!(card["limits"][0]["label"], "5-hour");
        assert_eq!(card["limits"][0]["percent"], 33.0);
        // the weekly window rolled over (resets_at in the past) -> back to zero
        assert_eq!(card["limits"][1]["label"], "Weekly");
        assert_eq!(card["limits"][1]["percent"], 0.0);
        assert_eq!(card["extra"], "Credits: 12");
        assert_eq!(d["codex_session"]["model"], "gpt-5-codex");
        assert_eq!(d["codex_session"]["folder"], "my-project");
        assert_eq!(d["codex_session"]["context_window"], 200000.0);
    }

    #[test]
    fn codex_answers_without_limits_are_passed_over() {
        let dir = tempfile::tempdir().unwrap();
        let line = |primary: &str, tokens: u32| {
            format!(
                r#"{{"payload":{{"type":"token_count","info":{{"last_token_usage":{{"total_tokens":{tokens}}}}},"rate_limits":{{"primary":{primary},"secondary":null,"credits":{{"has_credits":false,"balance":"0"}},"plan_type":"plus"}}}}}}"#
            )
        };
        let full = r#"{"used_percent":33.0,"window_minutes":300,"resets_at":4102444800}"#;
        let (new, old) = (dir.path().join("new.jsonl"), dir.path().join("old.jsonl"));
        // the newest session has only empty answers: the limits come from the one before
        write(&new, &(line("null", 7) + "\n"));
        write(&old, &format!("{}\n{}\n", line(full, 1), line("null", 2)));
        let files = [(20, new.clone()), (10, old)];
        let (card, session) = read_codex(&files, 1).unwrap();
        assert_eq!(card["limits"][0]["percent"], 33.0);
        assert_eq!(card["updated_at"], 10);
        assert_eq!(session.unwrap()["context_used"], 7.0);
        assert!(read_codex(&files[..1], 1).is_err());
    }

    #[test]
    fn keyed_providers_use_secrets_and_report_missing_keys() {
        let dir = tempfile::tempdir().unwrap();
        let url = serve(|path, auth| match (path, auth) {
            ("/ollama", "Bearer ok-key") => (
                200,
                r#"{"included":{"allowance_usd":20,"balance_usd":15,"period":{"from":"2026-01-01T00:00:00Z","until":"2026-02-01T00:00:00Z"}},"purchased":{"balance_usd":4}}"#.into(),
            ),
            ("/zai", "Bearer z-key") => (
                200,
                r#"{"data":{"level":"pro","limits":[{"unit":3,"number":5,"percentage":20,"nextResetTime":4102444800000},{"unit":6,"number":1,"percentage":55}]}}"#.into(),
            ),
            _ => (401, "{}".into()),
        });
        let q = quotas(
            dir.path(),
            Endpoints { ollama: format!("{url}/ollama"), zai: format!("{url}/zai"), ..Endpoints::default() },
        );
        let secrets = Arc::new(MemSecretStore::new());
        let t0 = 1_769_900_000_000;
        let d = q.sample(&ctx(dir.path(), secrets.clone(), t0), Some("ollama,zai|true")).unwrap();
        assert!(d["providers"][0]["error"].as_str().unwrap().contains("ollama_api_key"));
        secrets.set("ollama_api_key", Some("ok-key".to_string())).unwrap();
        secrets.set("zai_api_key", Some("z-key".to_string())).unwrap();
        let d = q
            .sample(&ctx(dir.path(), secrets, t0 + 400_000), Some("ollama,zai|true"))
            .unwrap();
        let o = &d["providers"][0];
        assert_eq!(o["limits"][0]["label"], "Monthly");
        assert_eq!(o["limits"][0]["percent"], 25.0);
        assert_eq!(o["extra"], "Purchased $4.00");
        let z = &d["providers"][1];
        assert_eq!(z["plan"], "pro");
        assert_eq!(z["limits"][1]["label"], "Weekly");
        assert_eq!(z["limits"][1]["percent"], 55.0);
        assert!(!d.to_string().contains("z-key"));
    }

    #[test]
    fn off_flag_unsupported_and_unknown_providers() {
        let dir = tempfile::tempdir().unwrap();
        let q = quotas(dir.path(), Endpoints::default());
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()), 1);
        assert_eq!(q.sample(&c, Some("claude,codex|false")).unwrap()["providers"].as_array().unwrap().len(), 0);
        let d = q.sample(&c, Some("grok,nope,grok|true")).unwrap();
        assert_eq!(d["providers"].as_array().unwrap().len(), 2);
        assert_eq!(d["providers"][0]["error"], "Not supported by RustBox yet");
    }
}
