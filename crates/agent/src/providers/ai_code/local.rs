//! Feeds `llama-swap:<url>`, `hermes-office` and `ai-sessions`: things on this PC or in its local
//! network that need no account. Everything is read only.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Result};
use serde_json::{json, Value};

use super::util::{clean_base, head_line, mtime_ms, num, tail_text, url_encode};
use super::Paths;
use crate::platform::{Provider, ProviderCtx, Registry};

// ---------------------------------------------------------------- llama-swap

const ACTIVITY_LIMIT: usize = 100;
const ACTIVITY_PAGES: usize = 10;

/// Models whose `/v1/models` status is `loaded` (llama-swap's own status value).
pub fn loaded_models(models: &Value) -> Vec<String> {
    models["data"]
        .as_array()
        .map(|a| a.as_slice())
        .unwrap_or_default()
        .iter()
        .filter(|m| m["status"]["value"].as_str() == Some("loaded"))
        .filter_map(|m| m["id"].as_str().map(String::from))
        .collect()
}

/// `(requests, input tokens, output tokens, last request ms, tokens/s)` of today.
type Activity = (i64, i64, i64, Option<i64>, Option<f64>);

struct LlamaSwap;

impl LlamaSwap {
    /// Today's request count, tokens and the newest generation speed from `/api/metrics/activity`.
    fn activity(&self, ctx: &ProviderCtx, base: &str, start: &str) -> Option<Activity> {
        let (mut requests, mut input, mut output) = (0i64, 0i64, 0i64);
        let mut last: Option<i64> = None;
        let mut tps: Option<f64> = None;
        let mut total_seen: Option<i64> = None;
        for page in 1..=ACTIVITY_PAGES {
            let url = format!("{base}/api/metrics/activity?start={start}&limit={ACTIVITY_LIMIT}&page={page}");
            let v = ctx.http.get_json(&url, &[]).ok()?;
            let data = v["data"].as_array()?;
            if page == 1 {
                total_seen = v["total"].as_i64();
            }
            for e in data {
                requests += 1;
                input += e["tokens"]["input_tokens"].as_i64().unwrap_or(0);
                output += e["tokens"]["output_tokens"].as_i64().unwrap_or(0);
                if last.is_none() {
                    last = e["timestamp"].as_str().and_then(super::util::iso_ms);
                    tps = num(&e["tokens"]["tokens_per_second"]).filter(|t| *t > 0.0);
                }
            }
            if data.len() < ACTIVITY_LIMIT {
                break;
            }
        }
        // the log's own total is exact even when more than ACTIVITY_PAGES pages exist
        Some((total_seen.unwrap_or(requests), input, output, last, tps))
    }
}

impl Provider for LlamaSwap {
    fn name(&self) -> &'static str {
        "llama-swap"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(5)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let Some(base) = param.and_then(|p| clean_base(p, false)) else {
            bail!("Set the llama-swap address (http://host:port)");
        };
        let models = match ctx.http.get_json(&format!("{base}/v1/models"), &[]) {
            Ok(m) => m,
            // an unreachable router is a normal state, not a failure: show it as offline
            Err(_) => {
                return Ok(json!({ "connected": false, "error": "llama-swap is not reachable",
                                  "version": null, "loaded": [], "gen_tps": null, "today_requests": null,
                                  "today_input": null, "today_output": null, "last_request": null }))
            }
        };
        let version = ctx
            .http
            .get_json(&format!("{base}/api/version"), &[])
            .ok()
            .and_then(|v| v["version"].as_str().map(String::from));
        let midnight = {
            use chrono::TimeZone;
            chrono::Local
                .timestamp_millis_opt(ctx.clock.now_ms() as i64)
                .single()
                .and_then(|n| n.date_naive().and_hms_opt(0, 0, 0))
                .and_then(|d| chrono::Local.from_local_datetime(&d).earliest())
                .map(|d| d.to_rfc3339())
        };
        let act = midnight.and_then(|m| self.activity(ctx, &base, &url_encode(&m)));
        Ok(json!({
            "connected": true, "error": null, "version": version, "loaded": loaded_models(&models),
            "gen_tps": act.and_then(|a| a.4),
            "today_requests": act.map(|a| a.0), "today_input": act.map(|a| a.1),
            "today_output": act.map(|a| a.2), "last_request": act.and_then(|a| a.3),
        }))
    }
}

// ---------------------------------------------------------------- Hermes office

fn pid_alive(pid: u32) -> bool {
    let Ok(mut sys) = sysinfo::System::new() else { return true };
    let p = sysinfo::Pid::from_u32(pid);
    sys.refresh_processes_specifics(
        sysinfo::ProcessesToUpdate::Some(&[p]),
        true,
        sysinfo::ProcessRefreshKind::nothing(),
    );
    sys.process(p).is_some()
}

fn gateway_online(home: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(home.join("gateway_state.json")) else { return false };
    let Ok(v) = serde_json::from_str::<Value>(&text) else { return false };
    if v["gateway_state"].as_str() != Some("running") {
        return false;
    }
    match v["pid"].as_u64().filter(|p| *p > 0 && *p < u64::from(u32::MAX)) {
        // a state file left behind by a crash names a dead process
        Some(pid) => pid_alive(pid as u32),
        None => true,
    }
}

fn agent_row(name: &str, db: &Path, online: bool, now: i64) -> Value {
    // the SQLite file (or its write-ahead log) changes while the agent works
    let last = [db.to_path_buf(), db.with_extension("db-wal")]
        .iter()
        .filter_map(|p| mtime_ms(p))
        .max();
    let status = if !online {
        "offline"
    } else if last.is_some_and(|t| now - t < 30_000) {
        "busy"
    } else {
        "idle"
    };
    json!({ "name": name, "status": status, "last_active": last })
}

pub fn read_hermes(home: &Path, now: i64) -> Value {
    let online = gateway_online(home);
    let mut agents = Vec::new();
    if let Ok(rd) = std::fs::read_dir(home.join("profiles")) {
        let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for d in dirs {
            let db = d.join("state.db");
            if db.is_file() {
                let name = d.file_name().and_then(|n| n.to_str()).unwrap_or("?").to_string();
                agents.push(agent_row(&name, &db, online, now));
            }
        }
    }
    let main = home.join("state.db");
    if main.is_file() {
        agents.push(agent_row("default", &main, online, now));
    }
    agents.sort_by_key(|a| match a["status"].as_str() {
        Some("busy") => 0,
        Some("idle") => 1,
        _ => 2,
    });
    let mut boards = Vec::new();
    if let Ok(rd) = std::fs::read_dir(home.join("kanban").join("boards")) {
        let mut dirs: Vec<PathBuf> = rd.flatten().map(|e| e.path()).filter(|p| p.is_dir()).collect();
        dirs.sort();
        for d in dirs {
            let slug = d.file_name().and_then(|n| n.to_str()).unwrap_or("?").to_string();
            let meta: Value = std::fs::read_to_string(d.join("board.json"))
                .ok()
                .and_then(|t| serde_json::from_str(&t).ok())
                .unwrap_or(Value::Null);
            boards.push(json!({ "slug": slug, "name": meta["name"].as_str().unwrap_or(&slug),
                                "icon": meta["icon"].as_str().unwrap_or("") }));
        }
    }
    json!({ "online": online, "agents": agents, "boards": boards })
}

struct Hermes(Paths);

impl Provider for Hermes {
    fn name(&self) -> &'static str {
        "hermes-office"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(5)
    }
    fn sample(&self, ctx: &ProviderCtx, _param: Option<&str>) -> Result<Value> {
        let home = self.0.hermes_dir();
        if !home.is_dir() {
            bail!("Hermes is not installed on this PC (no Hermes home folder)");
        }
        Ok(read_hermes(&home, ctx.clock.now_ms() as i64))
    }
}

// ---------------------------------------------------------------- AI sessions

const MAX_SESSIONS: usize = 12;
const RECENT_MS: i64 = 6 * 3600 * 1000;

fn folder_name(cwd: &str) -> Option<String> {
    cwd.rsplit(['/', '\\']).find(|p| !p.is_empty()).map(String::from)
}

/// State of a Claude Code transcript from its tail: `working`, `waiting` (a tool call without a
/// result for a while: normally a permission prompt) or `idle`.
pub fn claude_state(tail: &str, age_ms: i64) -> (&'static str, Option<String>, Option<String>) {
    let mut state = None;
    let (mut cwd, mut branch) = (None, None);
    for line in tail.lines().rev() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        let kind = v["type"].as_str().unwrap_or("");
        if kind != "user" && kind != "assistant" {
            continue;
        }
        cwd = v["cwd"].as_str().map(String::from);
        branch = v["gitBranch"].as_str().filter(|b| !b.is_empty()).map(String::from);
        state = Some(if kind == "assistant" {
            let content = v["message"]["content"].as_array();
            let tool = content.is_some_and(|c| c.iter().any(|b| b["type"] == "tool_use"));
            match v["message"]["stop_reason"].as_str() {
                Some("tool_use") if age_ms > 8_000 => "waiting",
                Some("tool_use") => "working",
                None if tool && age_ms > 8_000 => "waiting",
                None => "working",
                Some(_) => "idle",
            }
        } else if age_ms < 5 * 60_000 && !line.contains("Request interrupted by user") {
            "working"
        } else {
            "idle"
        });
        break;
    }
    let mut s = state.unwrap_or("idle");
    if age_ms < 4_000 && s == "idle" && tail.lines().last().is_some() {
        s = "working";
    }
    (s, cwd, branch)
}

/// State of a Codex rollout from its tail.
pub fn codex_state(tail: &str, age_ms: i64) -> &'static str {
    for line in tail.lines().rev() {
        let Ok(v) = serde_json::from_str::<Value>(line) else { continue };
        if v["type"].as_str() != Some("event_msg") && v["type"].as_str() != Some("response_item") {
            continue;
        }
        return match v["payload"]["type"].as_str().unwrap_or("") {
            "task_complete" | "turn_aborted" => "idle",
            "exec_approval_request" | "apply_patch_approval_request" => "waiting",
            _ if age_ms < 5 * 60_000 => "working",
            _ => "idle",
        };
    }
    "idle"
}

fn jsonl_files(dir: &Path, depth: usize, prefix: &str, out: &mut Vec<(i64, PathBuf)>, now: i64) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_dir() {
            if depth > 0 {
                jsonl_files(&p, depth - 1, prefix, out, now);
            }
        } else if p.extension().is_some_and(|x| x == "jsonl")
            && p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(prefix))
        {
            if let Some(t) = mtime_ms(&p).filter(|t| now - t < RECENT_MS) {
                out.push((t, p));
            }
        }
    }
}

pub fn read_sessions(paths: &Paths, now: i64) -> Value {
    let mut rows: Vec<Value> = Vec::new();

    let mut files = Vec::new();
    jsonl_files(&paths.claude_dir().join("projects"), 1, "", &mut files, now);
    // only the transcripts directly inside a project folder (sub-agent logs live deeper)
    files.retain(|(_, p)| p.parent().and_then(Path::parent).is_some_and(|g| g.ends_with("projects")));
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (t, p) in files.into_iter().take(MAX_SESSIONS) {
        let Some(tail) = tail_text(&p, 128 * 1024) else { continue };
        let (state, cwd, branch) = claude_state(&tail, now - t);
        let id = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
        let title = cwd
            .as_deref()
            .and_then(folder_name)
            .or_else(|| p.parent().and_then(|d| d.file_name()).and_then(|n| n.to_str()).map(String::from))
            .unwrap_or_else(|| "Claude Code".into());
        rows.push(json!({ "agent": "claude", "id": id, "title": title, "branch": branch, "state": state, "updated": t }));
    }

    let mut files = Vec::new();
    jsonl_files(&paths.codex_dir().join("sessions"), 5, "rollout-", &mut files, now);
    files.sort_by_key(|f| std::cmp::Reverse(f.0));
    for (t, p) in files.into_iter().take(MAX_SESSIONS) {
        let Some(tail) = tail_text(&p, 128 * 1024) else { continue };
        let cwd = head_line(&p, 64 * 1024)
            .and_then(|l| serde_json::from_str::<Value>(&l).ok())
            .and_then(|v| v["payload"]["cwd"].as_str().map(String::from));
        let id = p.file_stem().and_then(|s| s.to_str()).unwrap_or("").to_string();
        let title = cwd.as_deref().and_then(folder_name).unwrap_or_else(|| "Codex".into());
        let branch = head_line(&p, 64 * 1024)
            .and_then(|l| serde_json::from_str::<Value>(&l).ok())
            .and_then(|v| v["payload"]["git"]["branch"].as_str().map(String::from));
        rows.push(json!({ "agent": "codex", "id": id, "title": title, "branch": branch,
                          "state": codex_state(&tail, now - t), "updated": t }));
    }

    let rank = |s: &Value| match s["state"].as_str() {
        Some("working") => 0,
        Some("waiting") => 1,
        _ => 2,
    };
    rows.sort_by(|a, b| rank(a).cmp(&rank(b)).then(b["updated"].as_i64().cmp(&a["updated"].as_i64())));
    rows.truncate(MAX_SESSIONS);
    json!({ "sessions": rows })
}

struct Sessions(Paths);

impl Provider for Sessions {
    fn name(&self) -> &'static str {
        "ai-sessions"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(3)
    }
    fn sample(&self, ctx: &ProviderCtx, _param: Option<&str>) -> Result<Value> {
        let now = ctx.clock.now_ms() as i64;
        let mut v = read_sessions(&self.0, now);
        // sessions reported by hooks (exact state, pending permission prompts) win over guesses
        super::super::hooks::merge_sessions(&super::super::hooks::attention_for(&ctx.data_dir), &mut v, now);
        Ok(v)
    }
}

pub fn register(reg: &mut Registry, paths: Paths) {
    reg.register_provider(Box::new(LlamaSwap));
    reg.register_provider(Box::new(Hermes(paths.clone())));
    reg.register_provider(Box::new(Sessions(paths)));
}

#[cfg(test)]
mod tests {
    use super::super::quotas::tests::{ctx, serve, write};
    use super::*;
    use crate::platform::MemSecretStore;
    use std::sync::Arc;

    #[test]
    fn llama_swap_reads_models_version_and_todays_activity() {
        let dir = tempfile::tempdir().unwrap();
        let url = serve(|path, _| {
            let body = if path.starts_with("/v1/models") {
                json!({"data": [{"id": "qwen", "status": {"value": "loaded"}}, {"id": "llama", "status": {"value": "unloaded"}}]})
            } else if path.starts_with("/api/version") {
                json!({"version": "v170"})
            } else if path.starts_with("/api/metrics/activity") {
                json!({"total": 2, "data": [
                    {"id": 2, "timestamp": "2026-05-01T10:00:00Z", "tokens": {"input_tokens": 100, "output_tokens": 50, "tokens_per_second": 42.5}},
                    {"id": 1, "timestamp": "2026-05-01T09:00:00Z", "tokens": {"input_tokens": 10, "output_tokens": 5, "tokens_per_second": 30.0}}]})
            } else {
                return (404, "{}".into());
            };
            (200, body.to_string())
        });
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()), 1_777_000_000_000);
        let d = LlamaSwap.sample(&c, Some(&url)).unwrap();
        assert_eq!(d["connected"], true);
        assert_eq!(d["loaded"], json!(["qwen"]));
        assert_eq!(d["version"], "v170");
        assert_eq!(d["today_requests"], 2);
        assert_eq!(d["today_input"], 110);
        assert_eq!(d["today_output"], 55);
        assert_eq!(d["gen_tps"], 42.5);
    }

    #[test]
    fn llama_swap_offline_is_a_state_not_an_error() {
        let dir = tempfile::tempdir().unwrap();
        // a port nothing listens on
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = l.local_addr().unwrap();
        drop(l);
        let c = ctx(dir.path(), Arc::new(MemSecretStore::new()), 1);
        let d = LlamaSwap.sample(&c, Some(&format!("http://{addr}"))).unwrap();
        assert_eq!(d["connected"], false);
        assert!(LlamaSwap.sample(&c, Some("")).is_err());
        assert!(LlamaSwap.sample(&c, Some("file:///etc")).is_err());
    }

    #[test]
    fn hermes_profiles_boards_and_gateway() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("hermes");
        write(&home.join("profiles/coder/state.db"), "x");
        write(&home.join("profiles/writer/state.db"), "x");
        write(&home.join("kanban/boards/main/board.json"), r#"{"name":"Main board","icon":"K"}"#);
        write(&home.join("gateway_state.json"), r#"{"gateway_state":"running"}"#);
        let now = mtime_ms(&home.join("profiles/coder/state.db")).unwrap() + 1_000;
        let v = read_hermes(&home, now);
        assert_eq!(v["online"], true);
        assert_eq!(v["agents"].as_array().unwrap().len(), 2);
        assert_eq!(v["agents"][0]["status"], "busy");
        assert_eq!(v["boards"][0]["name"], "Main board");
        // stale state file: process 1 is not our gateway but a dead pid is not running
        write(&home.join("gateway_state.json"), r#"{"gateway_state":"running","pid":4294960000}"#);
        let v = read_hermes(&home, now + 600_000);
        assert_eq!(v["online"], false);
        assert_eq!(v["agents"][0]["status"], "offline");
    }

    #[test]
    fn claude_transcript_states() {
        let asst = |stop: &str| {
            format!(r#"{{"type":"assistant","cwd":"C:\\dev\\app","gitBranch":"main","message":{{"stop_reason":{stop},"content":[{{"type":"tool_use"}}]}}}}"#)
        };
        let (s, cwd, br) = claude_state(&asst("\"tool_use\""), 60_000);
        assert_eq!((s, cwd.as_deref(), br.as_deref()), ("waiting", Some("C:\\dev\\app"), Some("main")));
        assert_eq!(claude_state(&asst("\"tool_use\""), 2_000).0, "working");
        assert_eq!(claude_state(&asst("\"end_turn\""), 60_000).0, "idle");
        assert_eq!(claude_state(&asst("null"), 60_000).0, "waiting");
        let user = r#"{"type":"user","message":{"content":"hi"}}"#;
        assert_eq!(claude_state(user, 30_000).0, "working");
        assert_eq!(claude_state(user, 600_000).0, "idle");
        let tail = format!("{}\n{{\"type\":\"summary\"}}\n", asst("\"end_turn\""));
        assert_eq!(claude_state(&tail, 100_000).0, "idle");
    }

    #[test]
    fn codex_rollout_states() {
        let l = |t: &str| format!(r#"{{"type":"event_msg","payload":{{"type":"{t}"}}}}"#);
        assert_eq!(codex_state(&l("task_complete"), 10), "idle");
        assert_eq!(codex_state(&l("exec_approval_request"), 10), "waiting");
        assert_eq!(codex_state(&l("agent_message"), 10_000), "working");
        assert_eq!(codex_state(&l("agent_message"), 3_600_000), "idle");
    }

    #[test]
    fn sessions_lists_recent_claude_and_codex_work_with_folder_names_only() {
        let dir = tempfile::tempdir().unwrap();
        let home = dir.path().join("h");
        let line = r#"{"type":"assistant","cwd":"/home/me/secret-path/webapp","gitBranch":"dev","message":{"stop_reason":"end_turn","content":[]}}"#;
        write(&home.join(".claude/projects/-home-me-webapp/abc.jsonl"), line);
        write(&home.join(".claude/projects/-home-me-webapp/sub/agent.jsonl"), line);
        write(
            &home.join(".codex/sessions/2026/05/01/rollout-1.jsonl"),
            &format!("{}\n{}\n", r#"{"type":"session_meta","payload":{"cwd":"D:\\code\\tool","git":{"branch":"x"}}}"#, r#"{"type":"event_msg","payload":{"type":"agent_message"}}"#),
        );
        let now = mtime_ms(&home.join(".claude/projects/-home-me-webapp/abc.jsonl")).unwrap() + 60_000;
        let v = read_sessions(&Paths { home }, now);
        let list = v["sessions"].as_array().unwrap();
        assert_eq!(list.len(), 2, "{v}");
        let claude = list.iter().find(|s| s["agent"] == "claude").unwrap();
        assert_eq!(claude["title"], "webapp");
        assert_eq!(claude["branch"], "dev");
        assert_eq!(claude["state"], "idle");
        let codex = list.iter().find(|s| s["agent"] == "codex").unwrap();
        assert_eq!(codex["title"], "tool");
        assert_eq!(codex["state"], "working");
        assert!(!v.to_string().contains("secret-path"));
    }
}
