//! Plugin system (declarative, no code loading). See `docs/PLUGINS.md`.
//!
//! A plugin is a folder `<data dir>/plugins/<id>/` with a `plugin.json` manifest that declares
//! widgets, feeds and actions. A feed either runs a command (an interpreter from a short list, or a
//! file inside the plugin folder) or reads an HTTP(S) JSON endpoint; an action runs a command with
//! the widget's arguments as JSON on stdin. Plugins start **disabled**: the editor shows what the
//! plugin would run and the user approves the SHA-256 of the whole folder (manifest and every file
//! next to it); any change makes it "changed" and it stops until approved again.
//!
//! The one catalogue widget `plugin` (options `plugin`, `widget`) draws whatever JSON a feed
//! returns; feed id `plugin:<plugin>|<widget>`, action `plugin.run`.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Context, Result};
use rustbox_protocol::Widget;
use serde::Deserialize;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};

/// Interpreters a plugin command may start (besides files inside its own folder).
pub const INTERPRETERS: &[&str] = &[
    "python", "python3", "py", "node", "bash", "sh", "pwsh", "powershell", "deno", "ruby", "perl",
];
const MAX_MANIFEST: u64 = 64 * 1024;
const MAX_OUTPUT: usize = 256 * 1024;
const MAX_FILES: usize = 200;
const MAX_FILE: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct Manifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
    pub widgets: Vec<WidgetSpec>,
    pub feeds: Vec<FeedSpec>,
    pub actions: Vec<ActionSpec>,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct WidgetSpec {
    pub id: String,
    pub name: String,
    /// Feed id of this plugin the widget shows.
    pub feed: String,
    /// Action id run when the widget is tapped.
    pub tap: String,
    pub w: u32,
    pub h: u32,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct FeedSpec {
    pub id: String,
    pub command: Vec<String>,
    /// `http://` or `https://` endpoint answering JSON (private LAN allowed, link-local not).
    pub http: String,
    pub interval_s: u64,
    pub timeout_s: u64,
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(default)]
pub struct ActionSpec {
    pub id: String,
    pub command: Vec<String>,
    pub timeout_s: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// Never approved.
    Disabled,
    /// Approved and unchanged.
    Approved,
    /// Approved before, but the folder changed since.
    Changed,
    Invalid(String),
}

impl State {
    pub fn name(&self) -> &'static str {
        match self {
            State::Disabled => "disabled",
            State::Approved => "approved",
            State::Changed => "changed",
            State::Invalid(_) => "invalid",
        }
    }
}

pub struct Plugin {
    pub dir: PathBuf,
    pub manifest: Manifest,
    pub hash: String,
    pub state: State,
}

pub fn plugins_dir(data: &Path) -> PathBuf {
    data.join("plugins")
}

fn approvals_file(data: &Path) -> PathBuf {
    data.join("plugins-approved.json")
}

fn approvals(data: &Path) -> BTreeMap<String, String> {
    std::fs::read(approvals_file(data))
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default()
}

fn save_approvals(data: &Path, m: &BTreeMap<String, String>) -> Result<()> {
    let tmp = approvals_file(data).with_extension("tmp");
    std::fs::write(&tmp, serde_json::to_vec_pretty(m)?)?;
    std::fs::rename(&tmp, approvals_file(data))?;
    Ok(())
}

pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
}

/// SHA-256 over the relative path and bytes of every file in the folder (sorted).
pub fn folder_hash(dir: &Path) -> Result<String> {
    fn walk(base: &Path, dir: &Path, depth: usize, out: &mut Vec<PathBuf>) -> Result<()> {
        for e in std::fs::read_dir(dir)? {
            let p = e?.path();
            let md = std::fs::symlink_metadata(&p)?;
            if md.file_type().is_symlink() {
                bail!("symbolic links are not allowed in a plugin folder");
            }
            if md.is_dir() {
                if depth >= 3 {
                    bail!("plugin folders are at most 3 levels deep");
                }
                walk(base, &p, depth + 1, out)?;
            } else {
                if md.len() > MAX_FILE {
                    bail!("{} is larger than 2 MiB", p.display());
                }
                out.push(p.strip_prefix(base)?.to_path_buf());
            }
            if out.len() > MAX_FILES {
                bail!("more than {MAX_FILES} files");
            }
        }
        Ok(())
    }
    let mut files = Vec::new();
    walk(dir, dir, 0, &mut files)?;
    files.sort();
    let mut h = Sha256::new();
    for f in &files {
        h.update(f.to_string_lossy().replace('\\', "/").as_bytes());
        h.update([0]);
        h.update(std::fs::read(dir.join(f))?);
        h.update([0]);
    }
    Ok(hex::encode(h.finalize()))
}

fn validate(m: &Manifest, folder: &str) -> Result<()> {
    if m.id != folder || !valid_id(&m.id) {
        bail!("`id` must equal the folder name and use a-z 0-9 - _ (max 40)");
    }
    let feeds: Vec<&str> = m.feeds.iter().map(|f| f.id.as_str()).collect();
    let acts: Vec<&str> = m.actions.iter().map(|f| f.id.as_str()).collect();
    for (what, ids) in [("feed", &feeds), ("action", &acts)] {
        for (i, id) in ids.iter().enumerate() {
            if !valid_id(id) || ids[..i].contains(id) {
                bail!("{what} id '{id}' is empty, invalid or duplicated");
            }
        }
    }
    if m.feeds.len() > 20 || m.actions.len() > 20 || m.widgets.len() > 20 {
        bail!("at most 20 widgets, feeds and actions");
    }
    for f in &m.feeds {
        if f.command.is_empty() == f.http.is_empty() {
            bail!("feed '{}' needs exactly one of `command` and `http`", f.id);
        }
        if !(f.http.is_empty() || f.http.starts_with("http://") || f.http.starts_with("https://")) {
            bail!("feed '{}': `http` must be an http(s) address", f.id);
        }
    }
    for w in &m.widgets {
        if !valid_id(&w.id) {
            bail!("widget id '{}' is invalid", w.id);
        }
        if !feeds.contains(&w.feed.as_str()) {
            bail!("widget '{}' uses the unknown feed '{}'", w.id, w.feed);
        }
        if !w.tap.is_empty() && !acts.contains(&w.tap.as_str()) {
            bail!("widget '{}' taps the unknown action '{}'", w.id, w.tap);
        }
    }
    for c in m.feeds.iter().map(|f| &f.command).chain(m.actions.iter().map(|a| &a.command)) {
        if !c.is_empty() {
            check_command(c)?;
        }
    }
    Ok(())
}

/// The program must be a listed interpreter or a relative file inside the plugin folder.
pub fn check_command(c: &[String]) -> Result<()> {
    if c.len() > 12 || c.iter().any(|a| a.len() > 300 || a.contains('\0')) {
        bail!("a command has at most 12 words of 300 characters");
    }
    let prog = &c[0];
    // Windows separators count everywhere: a plugin must mean the same on every system
    let unified = prog.replace('\\', "/");
    let p = Path::new(&unified);
    let plain = !prog.contains(['/', '\\']);
    if plain && INTERPRETERS.contains(&prog.to_ascii_lowercase().trim_end_matches(".exe")) {
        return Ok(());
    }
    if p.is_absolute() || p.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir)) {
        bail!("`{prog}`: use one of {} or a file inside the plugin folder", INTERPRETERS.join(", "));
    }
    Ok(())
}

pub fn load(data: &Path, id: &str) -> Result<Plugin> {
    if !valid_id(id) {
        bail!("invalid plugin id");
    }
    let dir = plugins_dir(data).join(id);
    let mf = dir.join("plugin.json");
    let md = std::fs::metadata(&mf).with_context(|| format!("no plugin.json in plugins/{id}"))?;
    if md.len() > MAX_MANIFEST {
        bail!("plugin.json is larger than 64 KiB");
    }
    let parsed: Result<Manifest> = serde_json::from_slice(&std::fs::read(&mf)?).map_err(|e| anyhow!("plugin.json: {e}"));
    let hash = folder_hash(&dir).unwrap_or_default();
    let (manifest, state) = match parsed {
        Ok(m) => match validate(&m, id) {
            Ok(()) if hash.is_empty() => (m, State::Invalid("the folder cannot be hashed (symlink, too large or too deep)".into())),
            Ok(()) => {
                let st = match approvals(data).get(id) {
                    None => State::Disabled,
                    Some(h) if *h == hash => State::Approved,
                    Some(_) => State::Changed,
                };
                (m, st)
            }
            Err(e) => (m, State::Invalid(e.to_string())),
        },
        Err(e) => (Manifest { id: id.into(), ..Manifest::default() }, State::Invalid(e.to_string())),
    };
    Ok(Plugin { dir, manifest, hash, state })
}

/// Every folder under `plugins/` that has a `plugin.json`.
pub fn list(data: &Path) -> Vec<Plugin> {
    let mut ids: Vec<String> = std::fs::read_dir(plugins_dir(data))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.path().join("plugin.json").is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| valid_id(n))
        .collect();
    ids.sort();
    ids.truncate(50);
    ids.iter().filter_map(|i| load(data, i).ok()).collect()
}

/// What the editor shows before the user approves.
pub fn describe(p: &Plugin) -> Value {
    let mut runs: Vec<String> = Vec::new();
    for f in &p.manifest.feeds {
        runs.push(if f.http.is_empty() {
            format!("feed {}: run {}", f.id, f.command.join(" "))
        } else {
            format!("feed {}: GET {}", f.id, f.http)
        });
    }
    for a in &p.manifest.actions {
        runs.push(format!("action {}: run {}", a.id, a.command.join(" ")));
    }
    let widgets: Vec<Value> = p
        .manifest
        .widgets
        .iter()
        .map(|w| json!({ "id": w.id, "name": w.name, "options": { "plugin": p.manifest.id, "widget": w.id }, "w": w.w, "h": w.h }))
        .collect();
    json!({ "id": p.manifest.id, "name": p.manifest.name, "version": p.manifest.version,
            "description": p.manifest.description, "state": p.state.name(),
            "error": if let State::Invalid(e) = &p.state { Value::from(e.as_str()) } else { Value::Null },
            "hash": p.hash, "runs": runs, "widgets": widgets })
}

/// Approve exactly the folder the user saw (`hash` must still match).
pub fn approve(data: &Path, id: &str, hash: &str) -> Result<()> {
    let p = load(data, id)?;
    if let State::Invalid(e) = &p.state {
        bail!("the plugin is invalid: {e}");
    }
    if p.hash != hash {
        bail!("the plugin changed since it was shown; reload and review it again");
    }
    let mut m = approvals(data);
    m.insert(id.to_string(), p.hash);
    save_approvals(data, &m)
}

pub fn revoke(data: &Path, id: &str) -> Result<()> {
    let mut m = approvals(data);
    m.remove(id);
    save_approvals(data, &m)
}

fn approved(data: &Path, id: &str) -> Result<Plugin> {
    let p = load(data, id)?;
    match &p.state {
        State::Approved => Ok(p),
        State::Disabled => bail!("plugin '{id}' is disabled: approve it in the editor (Plugins)"),
        State::Changed => bail!("plugin '{id}' changed: approve it again in the editor (Plugins)"),
        State::Invalid(e) => bail!("plugin '{id}' is invalid: {e}"),
    }
}

// ---- running ------------------------------------------------------------------------------------

/// Run `command` in the plugin folder with a clean environment. Output is capped, the run has a
/// deadline, and the child is killed on both.
pub fn run_command(p: &Plugin, command: &[String], stdin: Option<&str>, timeout: Duration) -> Result<Vec<u8>> {
    check_command(command)?;
    let mut prog = command[0].clone();
    let plain = !prog.contains(['/', '\\']);
    let interpreter = plain && INTERPRETERS.contains(&prog.to_ascii_lowercase().trim_end_matches(".exe"));
    if !interpreter {
        // anything else must be a file of the plugin folder: never a lookup on PATH
        let full = p.dir.join(&prog);
        if !full.is_file() {
            bail!("`{prog}` is not an interpreter ({}) or a file of the plugin", INTERPRETERS.join(", "));
        }
        prog = full.to_string_lossy().into_owned();
    }
    let mut cmd = Command::new(&prog);
    cmd.args(&command[1..])
        .current_dir(&p.dir)
        .env_clear()
        .env("RUSTBOX_PLUGIN_ID", &p.manifest.id)
        .stdin(if stdin.is_some() { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    for k in ["PATH", "SystemRoot", "SYSTEMROOT", "TEMP", "TMP", "HOME", "USERPROFILE", "LANG"] {
        if let Some(v) = std::env::var_os(k) {
            cmd.env(k, v);
        }
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let mut child = cmd.spawn().with_context(|| format!("cannot start `{}`", command[0]))?;
    if let (Some(text), Some(mut si)) = (stdin, child.stdin.take()) {
        let text = text.to_string();
        std::thread::spawn(move || {
            use std::io::Write;
            let _ = si.write_all(text.as_bytes());
        });
    }
    let mut out = child.stdout.take().ok_or_else(|| anyhow!("no output pipe"))?;
    let mut reader = Some(std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut out).take(MAX_OUTPUT as u64 + 1).read_to_end(&mut buf);
        buf
    }));
    let end = Instant::now() + timeout;
    let mut buf: Option<Vec<u8>> = None;
    let status = loop {
        // the reader ends at EOF or when the cap is exceeded (then the child is killed below)
        if buf.is_none() && reader.as_ref().is_some_and(|r| r.is_finished()) {
            buf = reader.take().map(|r| r.join().unwrap_or_default());
        }
        if buf.as_ref().is_some_and(|b| b.len() > MAX_OUTPUT) {
            let _ = child.kill();
            let _ = child.wait();
            bail!("the command printed more than 256 KiB");
        }
        if let Some(s) = child.try_wait()? {
            break s;
        }
        if Instant::now() >= end {
            let _ = child.kill();
            let _ = child.wait();
            bail!("the command did not finish within {} s", timeout.as_secs());
        }
        std::thread::sleep(Duration::from_millis(15));
    };
    let buf = match buf {
        Some(b) => b,
        None => reader.take().map(|r| r.join().unwrap_or_default()).unwrap_or_default(),
    };
    if buf.len() > MAX_OUTPUT {
        bail!("the command printed more than 256 KiB");
    }
    if !status.success() {
        bail!("the command exited with {status}");
    }
    Ok(buf)
}

fn parse_output(bytes: &[u8]) -> Value {
    match serde_json::from_slice::<Value>(bytes) {
        Ok(v) => v,
        Err(_) => json!({ "text": String::from_utf8_lossy(bytes).trim() }),
    }
}

fn secs(v: u64, default: u64) -> Duration {
    Duration::from_secs(if v == 0 { default } else { v.min(30) })
}

/// Fetch a feed of an approved plugin.
pub fn sample_feed(data: &Path, plugin: &str, widget: &str) -> Result<Value> {
    let p = approved(data, plugin)?;
    let w = p.manifest.widgets.iter().find(|w| w.id == widget).ok_or_else(|| anyhow!("plugin '{plugin}' has no widget '{widget}'"))?;
    let f = p.manifest.feeds.iter().find(|f| f.id == w.feed).ok_or_else(|| anyhow!("unknown feed"))?;
    let t = secs(f.timeout_s, 8);
    let data_v = if f.http.is_empty() {
        parse_output(&run_command(&p, &f.command, None, t)?)
    } else {
        let net = super::web_accounts::net::Net::new(t);
        parse_output(&net.get(&f.http, &[("Accept", "application/json, text/plain")], MAX_OUTPUT as u64)?)
    };
    let data_v = with_snapshot(data_v);
    Ok(json!({ "plugin": plugin, "widget": widget, "name": w.name, "tap": w.tap, "data": data_v }))
}

/// `{"url": "..."}` answers become `{"html": <page>, ...}` (a snapshot taken by the agent).
fn with_snapshot(mut v: Value) -> Value {
    let Some(url) = v["url"].as_str().filter(|_| v.get("html").is_none()).map(String::from) else { return v };
    let net = super::web_accounts::net::Net::new(Duration::from_secs(8));
    match net.get(&url, &[("Accept", "text/html, */*")], 1024 * 1024) {
        Ok(b) => v["html"] = String::from_utf8_lossy(&b).into_owned().into(),
        Err(e) => v["error"] = format!("{e:#}").into(),
    }
    v
}

struct Feed;

impl Provider for Feed {
    fn name(&self) -> &'static str {
        "plugin"
    }
    fn interval(&self, param: Option<&str>) -> Duration {
        // the manifest is read at sample time; a fixed, polite default keeps this cheap
        let _ = param;
        Duration::from_secs(15)
    }
    fn sample(&self, ctx: &ProviderCtx, param: Option<&str>) -> Result<Value> {
        let (pl, wd) = param.and_then(|p| p.split_once('|')).ok_or_else(|| anyhow!("set the plugin and widget ids in the widget options"))?;
        sample_feed(&ctx.data_dir, pl.trim(), wd.trim())
    }
}

struct Run;

impl ActionHandler for Run {
    fn actions(&self) -> &'static [&'static str] {
        &["plugin.run"]
    }
    fn handle(&self, ctx: &ProviderCtx, widget: &Widget, _: &str, args: &Value) -> Result<Value> {
        let id = widget.options.get("plugin").and_then(Value::as_str).unwrap_or("");
        let p = approved(&ctx.data_dir, id)?;
        let aid = args["id"].as_str().or_else(|| {
            let wid = widget.options.get("widget").and_then(Value::as_str)?;
            p.manifest.widgets.iter().find(|w| w.id == wid).map(|w| w.tap.as_str()).filter(|t| !t.is_empty())
        });
        let aid = aid.ok_or_else(|| anyhow!("no action to run"))?;
        let a = p.manifest.actions.iter().find(|a| a.id == aid).ok_or_else(|| anyhow!("the plugin has no action '{aid}'"))?;
        let stdin = serde_json::to_string(&args["args"])?;
        let out = run_command(&p, &a.command, Some(&stdin), secs(a.timeout_s, 8))?;
        Ok(parse_output(&out))
    }
}

pub fn register(reg: &mut Registry) {
    reg.register_provider(Box::new(Feed));
    reg.register_action_handler(Box::new(Run));
}

/// Shared by the routes: build the list answer.
pub fn list_json(data: &Arc<PathBuf>) -> Value {
    json!({ "plugins": list(data).iter().map(describe).collect::<Vec<_>>(), "interpreters": INTERPRETERS })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make(data: &Path, id: &str, manifest: &Value, files: &[(&str, &str)]) {
        let d = plugins_dir(data).join(id);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("plugin.json"), manifest.to_string()).unwrap();
        for (n, c) in files {
            std::fs::write(d.join(n), c).unwrap();
        }
    }

    fn manifest(cmd: Value) -> Value {
        json!({ "id": "demo", "name": "Demo", "version": "1",
            "widgets": [{"id": "main", "name": "Main", "feed": "f", "tap": "go", "w": 3, "h": 2}],
            "feeds": [{"id": "f", "command": cmd, "timeout_s": 25}],
            "actions": [{"id": "go", "command": cmd}] })
    }

    #[test]
    fn disabled_until_approved_and_changes_require_approval_again() {
        let d = tempfile::tempdir().unwrap();
        make(d.path(), "demo", &manifest(json!(["python", "x.py"])), &[("x.py", "print(1)")]);
        let p = load(d.path(), "demo").unwrap();
        assert_eq!(p.state, State::Disabled);
        assert!(sample_feed(d.path(), "demo", "main").unwrap_err().to_string().contains("disabled"));
        assert!(approve(d.path(), "demo", "deadbeef").is_err(), "must approve the hash that was shown");
        approve(d.path(), "demo", &p.hash).unwrap();
        assert_eq!(load(d.path(), "demo").unwrap().state, State::Approved);
        // a script edit (not only the manifest) revokes the approval
        std::fs::write(plugins_dir(d.path()).join("demo/x.py"), "print(2)").unwrap();
        assert_eq!(load(d.path(), "demo").unwrap().state, State::Changed);
        assert!(sample_feed(d.path(), "demo", "main").unwrap_err().to_string().contains("changed"));
        revoke(d.path(), "demo").unwrap();
        assert_eq!(load(d.path(), "demo").unwrap().state, State::Disabled);
    }

    #[test]
    fn manifest_validation() {
        let d = tempfile::tempdir().unwrap();
        let cases = [
            ("a1", json!({"id": "other"})),
            ("a2", json!({"id": "a2", "feeds": [{"id": "f", "command": ["/bin/rm", "-rf"]}]})),
            ("a3", json!({"id": "a3", "feeds": [{"id": "f", "command": ["..\\evil.exe"]}]})),
            ("a4", json!({"id": "a4", "feeds": [{"id": "f", "command": ["python"], "http": "http://x"}]})),
            ("a5", json!({"id": "a5", "feeds": [{"id": "f", "http": "ftp://x"}]})),
            ("a6", json!({"id": "a6", "widgets": [{"id": "w", "feed": "none"}]})),
            ("a7", json!({"id": "a7", "feeds": [{"id": "f", "command": ["/usr/bin/curl", "x"]}]})),
        ];
        for (id, m) in &cases {
            make(d.path(), id, m, &[]);
            assert!(matches!(load(d.path(), id).unwrap().state, State::Invalid(_)), "{id} should be invalid");
        }
        make(d.path(), "ok", &json!({"id": "ok", "feeds": [{"id": "f", "command": ["tool.cmd", "a"]}]}), &[]);
        assert_eq!(load(d.path(), "ok").unwrap().state, State::Disabled);
        assert!(load(d.path(), "../x").is_err());
        assert!(list(d.path()).len() >= 8);
    }

    #[test]
    fn symlink_free_hash_covers_names_and_content() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a"), "1").unwrap();
        let h1 = folder_hash(d.path()).unwrap();
        std::fs::write(d.path().join("a"), "2").unwrap();
        assert_ne!(h1, folder_hash(d.path()).unwrap());
    }

    #[cfg(windows)]
    const ECHO: &str = "powershell";
    #[cfg(not(windows))]
    const ECHO: &str = "sh";

    /// A command that prints `json`, and the plugin files it needs. On Windows a `.cmd` file:
    /// PowerShell's first `Write-Output` takes up to half a minute on a fresh machine (CI).
    fn script(json: &str) -> (Vec<String>, Vec<(&'static str, String)>) {
        #[cfg(windows)]
        return (vec!["say.cmd".into()], vec![("say.cmd", format!("@echo {json}\r\n"))]);
        #[cfg(not(windows))]
        return (vec![ECHO.into(), "-c".into(), format!("echo '{json}'")], vec![]);
    }

    #[test]
    fn feed_runs_an_approved_command_and_reads_json() {
        let d = tempfile::tempdir().unwrap();
        let (cmd, files) = script(r#"{"value":"42","label":"Answer"}"#);
        let files: Vec<_> = files.iter().map(|(n, c)| (*n, c.as_str())).collect();
        make(d.path(), "demo", &manifest(json!(cmd)), &files);
        let p = load(d.path(), "demo").unwrap();
        approve(d.path(), "demo", &p.hash).unwrap();
        let v = sample_feed(d.path(), "demo", "main").unwrap();
        assert_eq!((v["data"]["value"].as_str(), v["name"].as_str(), v["tap"].as_str()), (Some("42"), Some("Main"), Some("go")));
        // plain text output becomes {"text": ...}
        assert_eq!(parse_output(b"hello\n")["text"], "hello");
    }

    #[test]
    fn timeouts_and_output_caps_kill_the_command() {
        let d = tempfile::tempdir().unwrap();
        make(d.path(), "demo", &manifest(json!(["python", "x"])), &[]);
        let p = load(d.path(), "demo").unwrap();
        #[cfg(windows)]
        let (sleep, flood) = (
            vec![ECHO.to_string(), "-NoProfile".into(), "-Command".into(), "Start-Sleep -Seconds 20".into()],
            vec![ECHO.to_string(), "-NoProfile".into(), "-Command".into(), "while($true){'x'*1000}".into()],
        );
        #[cfg(not(windows))]
        let (sleep, flood) = (
            vec![ECHO.to_string(), "-c".into(), "sleep 20".into()],
            vec![ECHO.to_string(), "-c".into(), "yes".into()],
        );
        let t = Instant::now();
        let e = run_command(&p, &sleep, None, Duration::from_millis(300)).unwrap_err();
        assert!(e.to_string().contains("did not finish"), "{e}");
        assert!(t.elapsed() < Duration::from_secs(10));
        let e = run_command(&p, &flood, None, Duration::from_secs(10)).unwrap_err();
        assert!(e.to_string().contains("256 KiB"), "{e}");
        assert!(run_command(&p, &["curl".into()], None, Duration::from_secs(1)).is_err());
    }

    #[test]
    fn describe_lists_what_would_run() {
        let d = tempfile::tempdir().unwrap();
        make(d.path(), "demo", &manifest(json!(["python", "x.py"])), &[]);
        let v = describe(&load(d.path(), "demo").unwrap());
        assert!(v["runs"][0].as_str().unwrap().contains("run python x.py"));
        assert_eq!(v["widgets"][0]["options"]["plugin"], "demo");
    }
}
