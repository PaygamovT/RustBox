//! Hooks, permission prompts and notifications ("attention"): the part of RustBox that coding-agent
//! tools talk to. See `docs/HOOKS.md`.
//!
//! * `POST /api/hook/<tool>` (local listener only, header `X-RustBox-Hook-Token`) receives hook
//!   payloads; session events feed the `ai-sessions` feed, permission requests become *pending
//!   prompts* that the phone answers (`POST /api/prompt/<id>`, any authorised listener). The
//!   request waits for the answer; no answer in time means **deny** (or "ask the tool's own
//!   prompt" when the helper passed `on_timeout=ask`).
//! * The always-on feed `attention` = `{prompts: [...], notices: [...], seq}` drives the phone's
//!   prompt card and toasts. `POST /api/notify` and tool events add notices (per-source mute).
//! * State is in memory (one [`Attention`] per data dir); only the token (`hook.json`) and the
//!   mute list (`notify-mute.json`) are stored.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::Result;
use serde_json::{json, Value};

use crate::platform::{Provider, ProviderCtx, Registry};

#[path = "hooks/adapt.rs"]
pub mod adapt;

pub use adapt::{Decision, Event, Kind};

const MAX_SESSIONS: usize = 40;
const MAX_PENDING: usize = 20;
const MAX_NOTICES: usize = 30;
/// Notices younger than this are in the feed (the phone toasts each id once).
const NOTICE_FEED_MS: i64 = 120_000;
/// A session without news for this long is dropped.
const SESSION_TTL_MS: i64 = 6 * 3_600_000;

struct Sess {
    agent: String,
    id: String,
    title: String,
    state: &'static str,
    updated: i64,
}

struct Prompt {
    id: u64,
    agent: String,
    session: String,
    title: String,
    tool_name: String,
    detail: String,
    t: i64,
    expires: i64,
    decision: Option<Decision>,
}

struct Notice {
    id: u64,
    source: String,
    title: String,
    text: String,
    level: String,
    t: i64,
}

#[derive(Default)]
struct Inner {
    sessions: Vec<Sess>,
    prompts: Vec<Prompt>,
    notices: VecDeque<Notice>,
    /// `agent|session|tool` triples allowed for the rest of the session.
    always: HashSet<String>,
    muted: BTreeSet<String>,
    /// Every source seen (for the mute list), with a count.
    sources: BTreeMap<String, u64>,
    next: u64,
    seq: u64,
}

/// What `begin_prompt` decided.
pub enum Ticket {
    /// Already allowed ("always allow this session").
    Auto,
    /// Too many open prompts.
    Refused,
    Pending(u64),
}

pub struct Attention {
    inner: Mutex<Inner>,
    cv: Condvar,
}

impl Attention {
    pub fn new(muted: BTreeSet<String>) -> Attention {
        Attention {
            inner: Mutex::new(Inner { muted, ..Inner::default() }),
            cv: Condvar::new(),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Record a non-permission event and raise notices where the user should know.
    pub fn event(&self, agent: &str, ev: &Event, now: i64) {
        let mut g = self.lock();
        let state = match ev.kind {
            Kind::Working | Kind::Start => {
                if ev.kind == Kind::Start {
                    "idle"
                } else {
                    "working"
                }
            }
            Kind::Waiting | Kind::Permission => "waiting",
            Kind::Idle | Kind::End => "idle",
        };
        if ev.kind == Kind::End {
            g.sessions.retain(|s| !(s.agent == agent && s.id == ev.session));
            g.always.retain(|k| !k.starts_with(&format!("{agent}|{}|", ev.session)));
        } else {
            Self::touch(&mut g, agent, ev, state, now);
        }
        let name = adapt::display_name(agent).to_string();
        match ev.kind {
            Kind::Idle => Self::notice(&mut g, agent, &format!("{name}: {} finished", ev.title), "", "info", now),
            Kind::Waiting => {
                let text = if ev.detail.is_empty() { "waiting for you" } else { &ev.detail };
                let title = format!("{name}: {} needs you", ev.title);
                Self::notice(&mut g, agent, &title, text, "warn", now);
            }
            _ => {}
        }
        g.seq += 1;
    }

    fn touch(g: &mut Inner, agent: &str, ev: &Event, state: &'static str, now: i64) {
        g.sessions.retain(|s| now - s.updated < SESSION_TTL_MS);
        if let Some(s) = g.sessions.iter_mut().find(|s| s.agent == agent && s.id == ev.session) {
            s.state = state;
            s.updated = now;
            s.title.clone_from(&ev.title);
        } else {
            g.sessions.push(Sess { agent: agent.into(), id: ev.session.clone(), title: ev.title.clone(), state, updated: now });
            if g.sessions.len() > MAX_SESSIONS {
                g.sessions.sort_by_key(|s| std::cmp::Reverse(s.updated));
                g.sessions.truncate(MAX_SESSIONS);
            }
        }
    }

    fn notice(g: &mut Inner, source: &str, title: &str, text: &str, level: &str, now: i64) {
        *g.sources.entry(source.to_string()).or_default() += 1;
        if g.muted.contains(source) {
            return;
        }
        g.next += 1;
        let id = g.next;
        g.notices.push_back(Notice {
            id,
            source: source.into(),
            title: adapt::clean(title, 80),
            text: adapt::clean(text, 200),
            level: if matches!(level, "warn" | "error") { level.into() } else { "info".into() },
            t: now,
        });
        while g.notices.len() > MAX_NOTICES {
            g.notices.pop_front();
        }
    }

    /// A message from `POST /api/notify` (or any other source). Muted sources are counted, not shown.
    pub fn notify(&self, source: &str, title: &str, text: &str, level: &str, now: i64) {
        let mut g = self.lock();
        Self::notice(&mut g, &adapt::clean(source, 30), title, text, level, now);
        g.seq += 1;
    }

    /// Open a permission prompt (or auto-allow it).
    pub fn begin_prompt(&self, agent: &str, ev: &Event, now: i64, ttl: Duration) -> Ticket {
        let mut g = self.lock();
        let key = format!("{agent}|{}|{}", ev.session, ev.tool_name);
        if g.always.contains(&key) {
            return Ticket::Auto;
        }
        if g.prompts.len() >= MAX_PENDING {
            return Ticket::Refused;
        }
        Self::touch(&mut g, agent, ev, "waiting", now);
        g.next += 1;
        let id = g.next;
        g.prompts.push(Prompt {
            id,
            agent: agent.into(),
            session: ev.session.clone(),
            title: ev.title.clone(),
            tool_name: ev.tool_name.clone(),
            detail: ev.detail.clone(),
            t: now,
            expires: now + ttl.as_millis() as i64,
            decision: None,
        });
        g.seq += 1;
        Ticket::Pending(id)
    }

    /// Answer a prompt from the phone. `false` = unknown, answered or expired.
    pub fn decide(&self, id: u64, d: Decision) -> bool {
        let mut g = self.lock();
        let Some(i) = g.prompts.iter().position(|p| p.id == id && p.decision.is_none()) else {
            return false;
        };
        if d == Decision::Always {
            let p = &g.prompts[i];
            let key = format!("{}|{}|{}", p.agent, p.session, p.tool_name);
            g.always.insert(key);
        }
        g.prompts[i].decision = Some(d);
        g.seq += 1;
        self.cv.notify_all();
        true
    }

    /// Block until the prompt is answered (`Some`) or `timeout` passes (`None`). Removes it.
    pub fn wait(&self, id: u64, timeout: Duration) -> Option<Decision> {
        let end = Instant::now() + timeout;
        let mut g = self.lock();
        loop {
            if let Some(i) = g.prompts.iter().position(|p| p.id == id) {
                if let Some(d) = g.prompts[i].decision {
                    let p = g.prompts.remove(i);
                    if let Some(s) = g.sessions.iter_mut().find(|s| s.agent == p.agent && s.id == p.session) {
                        s.state = "working";
                    }
                    g.seq += 1;
                    return Some(d);
                }
            } else {
                return None;
            }
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                g.prompts.retain(|p| p.id != id);
                g.seq += 1;
                return None;
            }
            g = self.cv.wait_timeout(g, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    pub fn pending(&self) -> usize {
        self.lock().prompts.iter().filter(|p| p.decision.is_none()).count()
    }

    /// The `attention` feed.
    pub fn feed(&self, now: i64) -> Value {
        let g = self.lock();
        let prompts: Vec<Value> = g
            .prompts
            .iter()
            .filter(|p| p.decision.is_none())
            .map(|p| {
                json!({ "id": p.id, "agent": p.agent, "session": p.session, "title": p.title,
                        "tool": p.tool_name, "detail": p.detail, "t": p.t, "expires": p.expires })
            })
            .collect();
        let notices: Vec<Value> = g
            .notices
            .iter()
            .filter(|n| now - n.t < NOTICE_FEED_MS)
            .map(|n| json!({ "id": n.id, "source": n.source, "title": n.title, "text": n.text, "level": n.level, "t": n.t }))
            .collect();
        json!({ "prompts": prompts, "notices": notices, "seq": g.seq })
    }

    /// Sessions reported by hooks, in the shape of the `ai-sessions` rows.
    pub fn session_rows(&self, now: i64) -> Vec<Value> {
        let g = self.lock();
        g.sessions
            .iter()
            .filter(|s| now - s.updated < SESSION_TTL_MS)
            .map(|s| {
                let pending = g.prompts.iter().filter(|p| p.decision.is_none() && p.agent == s.agent && p.session == s.id).count();
                json!({ "agent": s.agent, "id": s.id, "title": s.title, "branch": Value::Null,
                        "state": s.state, "updated": s.updated, "pending": pending, "hooked": true })
            })
            .collect()
    }

    pub fn sources(&self) -> Vec<Value> {
        let g = self.lock();
        let mut names: BTreeSet<&String> = g.sources.keys().collect();
        names.extend(g.muted.iter());
        names
            .into_iter()
            .map(|n| json!({ "name": n, "muted": g.muted.contains(n), "count": g.sources.get(n).copied().unwrap_or(0) }))
            .collect()
    }

    pub fn set_muted(&self, muted: BTreeSet<String>) {
        self.lock().muted = muted;
    }
}

/// Merge hook-reported sessions into an `ai-sessions` value (hooks win over transcript guesses).
pub fn merge_sessions(att: &Attention, v: &mut Value, now: i64) {
    let hooked = att.session_rows(now);
    if hooked.is_empty() {
        return;
    }
    let Some(rows) = v["sessions"].as_array_mut() else { return };
    rows.retain(|r| !hooked.iter().any(|h| h["agent"] == r["agent"] && h["id"] == r["id"]));
    rows.extend(hooked);
    let rank = |s: &Value| match s["state"].as_str() {
        Some("waiting") => 0,
        Some("working") => 1,
        _ => 2,
    };
    rows.sort_by(|a, b| rank(a).cmp(&rank(b)).then(b["updated"].as_i64().cmp(&a["updated"].as_i64())));
    rows.truncate(MAX_SESSIONS);
}

// ---- per data dir registry, token and mute file ------------------------------------------------

/// The [`Attention`] of a data dir (created on first use, mute list loaded from disk).
pub fn attention_for(dir: &Path) -> Arc<Attention> {
    static ALL: OnceLock<Mutex<HashMap<PathBuf, Arc<Attention>>>> = OnceLock::new();
    let mut m = ALL.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    m.entry(dir.to_path_buf()).or_insert_with(|| Arc::new(Attention::new(load_muted(dir)))).clone()
}

pub fn load_muted(dir: &Path) -> BTreeSet<String> {
    std::fs::read(dir.join("notify-mute.json"))
        .ok()
        .and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok())
        .unwrap_or_default()
        .into_iter()
        .collect()
}

pub fn save_muted(dir: &Path, muted: &BTreeSet<String>) -> std::io::Result<()> {
    let v: Vec<&String> = muted.iter().collect();
    std::fs::write(dir.join("notify-mute.json"), serde_json::to_vec(&v)?)
}

/// `hook.json` = `{port, token}`: written by the agent at start for `rustbox-hook` (the token is
/// created once and kept). Returns the token.
pub fn write_hook_info(dir: &Path, port: u16) -> std::io::Result<String> {
    let old = read_hook_info(dir).map(|(_, t)| t).filter(|t| t.len() >= 32);
    let token = old.unwrap_or_else(crate::store::generate_key);
    let body = serde_json::to_vec(&json!({ "port": port, "token": token }))?;
    let tmp = dir.join("hook.json.tmp");
    std::fs::write(&tmp, body)?;
    std::fs::rename(&tmp, dir.join("hook.json"))?;
    Ok(token)
}

pub fn read_hook_info(dir: &Path) -> Option<(u16, String)> {
    let v: Value = serde_json::from_slice(&std::fs::read(dir.join("hook.json")).ok()?).ok()?;
    Some((v["port"].as_u64()? as u16, v["token"].as_str()?.to_string()))
}

/// Constant-time check of a presented hook token.
pub fn token_ok(dir: &Path, presented: &str) -> bool {
    use subtle::ConstantTimeEq;
    let Some((_, t)) = read_hook_info(dir) else { return false };
    !presented.is_empty() && t.as_bytes().ct_eq(presented.as_bytes()).into()
}

struct AttentionFeed;

impl Provider for AttentionFeed {
    fn name(&self) -> &'static str {
        "attention"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, ctx: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        Ok(attention_for(&ctx.data_dir).feed(ctx.clock.now_ms() as i64))
    }
}

pub fn register(reg: &mut Registry) {
    reg.register_provider(Box::new(AttentionFeed));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(kind: Kind, tool: &str) -> Event {
        Event { kind, session: "s1".into(), title: "app".into(), tool_name: tool.into(), detail: "ls".into() }
    }

    #[test]
    fn prompt_allow_deny_always_and_timeout() {
        let a = Arc::new(Attention::new(BTreeSet::new()));
        let e = ev(Kind::Permission, "Bash");
        let Ticket::Pending(id) = a.begin_prompt("claude", &e, 1000, Duration::from_secs(5)) else { panic!() };
        assert_eq!(a.feed(1000)["prompts"][0]["tool"], "Bash");
        let a2 = a.clone();
        let h = std::thread::spawn(move || a2.wait(id, Duration::from_secs(5)));
        std::thread::sleep(Duration::from_millis(50));
        assert!(a.decide(id, Decision::Always));
        assert!(!a.decide(id, Decision::Deny), "answered once");
        assert_eq!(h.join().unwrap(), Some(Decision::Always));
        assert_eq!(a.pending(), 0);
        // the same tool in the same session is now allowed without asking; another tool is not
        assert!(matches!(a.begin_prompt("claude", &e, 2000, Duration::from_secs(1)), Ticket::Auto));
        let other = ev(Kind::Permission, "Write");
        let Ticket::Pending(id2) = a.begin_prompt("claude", &other, 2000, Duration::from_secs(1)) else { panic!() };
        // default deny = no answer: wait returns None and the prompt is gone
        assert_eq!(a.wait(id2, Duration::from_millis(30)), None);
        assert_eq!(a.pending(), 0);
        assert!(!a.decide(id2, Decision::Allow));
        // the session ending forgets "always"
        a.event("claude", &ev(Kind::End, ""), 3000);
        assert!(matches!(a.begin_prompt("claude", &e, 3000, Duration::from_secs(1)), Ticket::Pending(_)));
    }

    #[test]
    fn pending_prompts_are_capped() {
        let a = Attention::new(BTreeSet::new());
        for _ in 0..MAX_PENDING {
            assert!(matches!(a.begin_prompt("codex", &ev(Kind::Permission, "x"), 0, Duration::from_secs(1)), Ticket::Pending(_)));
        }
        assert!(matches!(a.begin_prompt("codex", &ev(Kind::Permission, "x"), 0, Duration::from_secs(1)), Ticket::Refused));
    }

    #[test]
    fn sessions_notices_and_mute() {
        let a = Attention::new(BTreeSet::new());
        a.event("claude", &ev(Kind::Working, ""), 10);
        a.event("claude", &ev(Kind::Idle, ""), 20);
        let rows = a.session_rows(30);
        assert_eq!((rows.len(), rows[0]["state"].as_str()), (1, Some("idle")));
        let f = a.feed(30);
        assert_eq!(f["notices"][0]["title"], "Claude Code: app finished");
        a.set_muted(["claude".to_string()].into());
        a.event("claude", &ev(Kind::Idle, ""), 40);
        a.notify("backup", "done", "ok", "info", 41);
        let f = a.feed(50);
        assert_eq!(f["notices"].as_array().unwrap().len(), 2, "muted claude notice not added: {f}");
        let src = a.sources();
        assert!(src.iter().any(|s| s["name"] == "claude" && s["muted"] == true && s["count"] == 2));
        // old notices leave the feed
        assert_eq!(a.feed(41 + NOTICE_FEED_MS)["notices"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn merge_prefers_hooks_and_sorts_waiting_first() {
        let a = Attention::new(BTreeSet::new());
        a.event("claude", &ev(Kind::Working, ""), 100);
        let mut v = json!({"sessions": [
            {"agent": "claude", "id": "s1", "title": "from log", "state": "idle", "updated": 1},
            {"agent": "codex", "id": "c", "title": "x", "state": "working", "updated": 5}]});
        merge_sessions(&a, &mut v, 200);
        let rows = v["sessions"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows.iter().find(|r| r["id"] == "s1").unwrap()["title"], "app");
    }

    #[test]
    fn token_and_mutes_on_disk() {
        let d = tempfile::tempdir().unwrap();
        let t = write_hook_info(d.path(), 8765).unwrap();
        assert_eq!(write_hook_info(d.path(), 9000).unwrap(), t, "token is kept");
        assert_eq!(read_hook_info(d.path()), Some((9000, t.clone())));
        assert!(token_ok(d.path(), &t) && !token_ok(d.path(), "nope") && !token_ok(d.path(), ""));
        save_muted(d.path(), &["a".to_string()].into()).unwrap();
        assert_eq!(load_muted(d.path()), ["a".to_string()].into());
    }
}
