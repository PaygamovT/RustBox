//! Daily tasks with subtasks, and one note. They live in `tasks.json` in the data directory; the
//! phone (actions `tasks.*`), the PC page `/tasks` and the agent's MCP tools all go through
//! [`apply`]. Feed `tasks`.
//!
//! On a new day finished tasks leave the list, `daily` ones come back unticked and unfinished
//! ones stay.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};
use crate::store::write_atomic;

const FILE: &str = "tasks.json";
const MAX_TASKS: usize = 100;
const MAX_SUBS: usize = 30;
const MAX_TITLE: usize = 160;
const MAX_NOTE: usize = 2000;
pub const ACTIONS: &[&str] = &["tasks.add", "tasks.toggle", "tasks.edit", "tasks.delete", "tasks.note"];

static LOCK: Mutex<()> = Mutex::new(());

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Doc {
    day: String,
    next: u64,
    tasks: Vec<Task>,
    note: Note,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Task {
    id: u64,
    title: String,
    done: bool,
    daily: bool,
    /// "agent" or "me".
    by: String,
    subs: Vec<Sub>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Sub {
    id: u64,
    title: String,
    done: bool,
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(default)]
struct Note {
    text: String,
    by: String,
    at_ms: u64,
}

pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

fn roll_over(doc: &mut Doc, day: &str) {
    if doc.day == day {
        return;
    }
    doc.tasks.retain(|t| t.daily || !t.done);
    for t in doc.tasks.iter_mut().filter(|t| t.daily) {
        t.done = false;
        t.subs.iter_mut().for_each(|s| s.done = false);
    }
    doc.day = day.to_string();
}

/// A broken file is an error, never silently replaced by an empty list.
fn load(dir: &Path) -> Result<Doc> {
    match std::fs::read(dir.join(FILE)) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| anyhow!("{FILE} is damaged: {e}")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Doc::default()),
        Err(e) => bail!("cannot read {FILE}: {}", e.kind()),
    }
}

fn title(v: &Value) -> Result<String> {
    let t: String = v.as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
    if t.is_empty() {
        bail!("a title is needed");
    }
    Ok(t.chars().take(MAX_TITLE).collect())
}

fn titles(v: &Value) -> Vec<String> {
    v.as_array().map(|a| a.iter().filter_map(|s| title(s).ok()).collect()).unwrap_or_default()
}

fn add_subs(doc: &mut Doc, at: usize, subs: Vec<String>) -> Result<()> {
    if doc.tasks[at].subs.len() + subs.len() > MAX_SUBS {
        bail!("a task holds at most {MAX_SUBS} subtasks");
    }
    for s in subs {
        doc.next += 1;
        let t = &mut doc.tasks[at];
        t.subs.push(Sub { id: doc.next, title: s, done: false });
        t.done = false;
    }
    Ok(())
}

/// One change (or `list`). Returns the document after it.
///
/// `add {title, subtasks?, daily?}`, `toggle {id, sub?, done?}`,
/// `edit {id, sub?, title?, daily?, subtasks?}` (subtasks are appended), `delete {id, sub?}`,
/// `note {text, append?}`; `by` says who did it.
pub fn apply(dir: &Path, day: &str, now_ms: u64, op: &str, args: &Value) -> Result<Value> {
    let _guard = LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut doc = load(dir)?;
    let old_day = doc.day.clone();
    roll_over(&mut doc, day);
    let by = if args["by"] == "agent" { "agent" } else { "me" };
    let at = |doc: &Doc| {
        let id = args["id"].as_u64().ok_or_else(|| anyhow!("id is needed"))?;
        doc.tasks.iter().position(|t| t.id == id).ok_or_else(|| anyhow!("no task {id}"))
    };
    let sub_at = |t: &Task| -> Result<Option<usize>> {
        let Some(id) = args["sub"].as_u64() else { return Ok(None) };
        t.subs.iter().position(|s| s.id == id).map(Some).ok_or_else(|| anyhow!("no subtask {id}"))
    };
    match op {
        "list" => {}
        "add" => {
            if doc.tasks.len() >= MAX_TASKS {
                bail!("the list is full ({MAX_TASKS} tasks)");
            }
            let name = title(&args["title"])?;
            doc.next += 1;
            doc.tasks.push(Task {
                id: doc.next,
                title: name,
                daily: args["daily"].as_bool().unwrap_or(false),
                by: by.into(),
                ..Task::default()
            });
            let last = doc.tasks.len() - 1;
            add_subs(&mut doc, last, titles(&args["subtasks"]))?;
        }
        "toggle" => {
            let i = at(&doc)?;
            let t = &mut doc.tasks[i];
            match sub_at(t)? {
                Some(s) => {
                    t.subs[s].done = args["done"].as_bool().unwrap_or(!t.subs[s].done);
                    t.done = t.subs.iter().all(|s| s.done);
                }
                None => {
                    let done = args["done"].as_bool().unwrap_or(!t.done);
                    t.done = done;
                    t.subs.iter_mut().for_each(|s| s.done = done);
                }
            }
        }
        "edit" => {
            let i = at(&doc)?;
            let sub = sub_at(&doc.tasks[i])?;
            if !args["title"].is_null() {
                let name = title(&args["title"])?;
                match sub {
                    Some(s) => doc.tasks[i].subs[s].title = name,
                    None => doc.tasks[i].title = name,
                }
            }
            if let Some(d) = args["daily"].as_bool() {
                doc.tasks[i].daily = d;
            }
            add_subs(&mut doc, i, titles(&args["subtasks"]))?;
        }
        "delete" => {
            let i = at(&doc)?;
            match sub_at(&doc.tasks[i])? {
                Some(s) => {
                    let t = &mut doc.tasks[i];
                    t.subs.remove(s);
                    t.done = if t.subs.is_empty() { t.done } else { t.subs.iter().all(|s| s.done) };
                }
                None => {
                    doc.tasks.remove(i);
                }
            }
        }
        "note" => {
            let text = args["text"].as_str().ok_or_else(|| anyhow!("text is needed"))?.trim();
            let text = match args["append"].as_bool() {
                Some(true) if !doc.note.text.is_empty() => format!("{}\n{text}", doc.note.text),
                _ => text.to_string(),
            };
            doc.note = Note { text: text.chars().take(MAX_NOTE).collect(), by: by.into(), at_ms: now_ms };
        }
        other => bail!("unknown operation '{other}'"),
    }
    let out = serde_json::to_value(&doc)?;
    if op != "list" || old_day != doc.day {
        std::fs::create_dir_all(dir)?;
        write_atomic(&dir.join(FILE), serde_json::to_string_pretty(&doc)?.as_bytes())?;
    }
    Ok(out)
}

struct Tasks;

impl Provider for Tasks {
    fn name(&self) -> &'static str {
        "tasks"
    }
    fn interval(&self, _param: Option<&str>) -> Duration {
        Duration::from_secs(5)
    }
    fn sample(&self, ctx: &ProviderCtx, _param: Option<&str>) -> Result<Value> {
        apply(&ctx.data_dir, &today(), ctx.clock.now_ms(), "list", &json!({}))
    }
}

impl ActionHandler for Tasks {
    fn actions(&self) -> &'static [&'static str] {
        ACTIONS
    }
    fn handle(&self, ctx: &ProviderCtx, _w: &Widget, action: &str, args: &Value) -> Result<Value> {
        let op = action.strip_prefix("tasks.").unwrap_or(action);
        let mut args = if args.is_object() { args.clone() } else { json!({}) };
        args["by"] = json!("me");
        apply(&ctx.data_dir, &today(), ctx.clock.now_ms(), op, &args)?;
        Ok(Value::Null)
    }
}

pub fn register(reg: &mut Registry) {
    reg.register_provider(Box::new(Tasks));
    reg.register_action_handler(Box::new(Tasks));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(d: &Path, day: &str, op: &str, args: Value) -> Value {
        apply(d, day, 1, op, &args).unwrap()
    }

    #[test]
    fn subtasks_drive_the_parent() {
        let d = tempfile::tempdir().unwrap();
        let v = run(d.path(), "d1", "add", json!({"title": " Ship  it ", "subtasks": ["a", "", "b"]}));
        assert_eq!(v["tasks"][0]["title"], "Ship it");
        assert_eq!(v["tasks"][0]["subs"].as_array().unwrap().len(), 2);
        let (id, a, b) = (1, 2, 3);
        assert_eq!(run(d.path(), "d1", "toggle", json!({"id": id, "sub": a}))["tasks"][0]["done"], false);
        assert_eq!(run(d.path(), "d1", "toggle", json!({"id": id, "sub": b}))["tasks"][0]["done"], true);
        assert_eq!(run(d.path(), "d1", "toggle", json!({"id": id}))["tasks"][0]["subs"][0]["done"], false);
        assert_eq!(run(d.path(), "d1", "edit", json!({"id": id, "sub": a, "title": "A"}))["tasks"][0]["subs"][0]["title"], "A");
        assert_eq!(run(d.path(), "d1", "delete", json!({"id": id, "sub": a}))["tasks"][0]["subs"].as_array().unwrap().len(), 1);
        assert_eq!(run(d.path(), "d1", "delete", json!({"id": id}))["tasks"], json!([]));
        assert!(apply(d.path(), "d1", 1, "toggle", &json!({"id": 9})).is_err());
        assert!(apply(d.path(), "d1", 1, "add", &json!({"title": "  "})).is_err());
    }

    #[test]
    fn a_new_day_keeps_unfinished_and_resets_daily() {
        let d = tempfile::tempdir().unwrap();
        run(d.path(), "d1", "add", json!({"title": "done"}));
        run(d.path(), "d1", "add", json!({"title": "open"}));
        run(d.path(), "d1", "add", json!({"title": "daily", "daily": true}));
        run(d.path(), "d1", "toggle", json!({"id": 1}));
        run(d.path(), "d1", "toggle", json!({"id": 3}));
        let v = run(d.path(), "d2", "list", json!({}));
        let t: Vec<_> = v["tasks"].as_array().unwrap().iter().map(|t| (t["title"].clone(), t["done"].clone())).collect();
        assert_eq!(t, [(json!("open"), json!(false)), (json!("daily"), json!(false))]);
    }

    #[test]
    fn notes_and_damaged_files() {
        let d = tempfile::tempdir().unwrap();
        run(d.path(), "d", "note", json!({"text": "one", "by": "agent"}));
        let v = run(d.path(), "d", "note", json!({"text": "two", "append": true}));
        assert_eq!((v["note"]["text"].as_str(), v["note"]["by"].as_str()), (Some("one\ntwo"), Some("me")));
        std::fs::write(d.path().join(FILE), "{oops").unwrap();
        assert!(apply(d.path(), "d", 1, "add", &json!({"title": "x"})).is_err());
        assert_eq!(std::fs::read_to_string(d.path().join(FILE)).unwrap(), "{oops");
    }
}
