//! `rustbox-agent mcp`: an MCP server on stdin/stdout, so an AI agent can manage the task list
//! and the note shown on the phone. It only forwards to the running agent over loopback.

use std::io::{BufRead, Write};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

const PROTOCOL: &str = "2025-06-18";

fn tools() -> Value {
    let id = json!({ "type": "integer", "description": "Task id from list_tasks" });
    let sub = json!({ "type": "integer", "description": "Subtask id; leave out to mean the task itself" });
    let subs = json!({ "type": "array", "items": { "type": "string" } });
    let tool = |name: &str, description: &str, props: Value, required: &[&str]| {
        json!({ "name": name, "description": description,
                "inputSchema": { "type": "object", "properties": props, "required": required } })
    };
    json!([
        tool(
            "list_tasks",
            "Today's tasks with subtasks and the note, as shown on the user's phone.",
            json!({}),
            &[]
        ),
        tool(
            "add_task",
            "Add a task to today's list, optionally with subtasks.",
            json!({ "title": { "type": "string" }, "subtasks": subs,
                    "daily": { "type": "boolean", "description": "Comes back unticked every day" } }),
            &["title"]
        ),
        tool(
            "complete_task",
            "Tick (or with done=false untick) a task or one subtask.",
            json!({ "id": id, "sub": sub, "done": { "type": "boolean" } }),
            &["id"]
        ),
        tool(
            "update_task",
            "Rename a task or subtask, change daily, or append subtasks.",
            json!({ "id": id, "sub": sub, "title": { "type": "string" }, "daily": { "type": "boolean" },
                    "subtasks": subs }),
            &["id"]
        ),
        tool(
            "delete_task",
            "Delete a task or one subtask.",
            json!({ "id": id, "sub": sub }),
            &["id"]
        ),
        tool(
            "set_note",
            "Write the note shown on the phone (replaces it unless append is true).",
            json!({ "text": { "type": "string" }, "append": { "type": "boolean" } }),
            &["text"]
        ),
    ])
}

/// The `/api/tasks` request for a tool call.
fn request(name: &str, args: &Value) -> Result<Value> {
    let op = match name {
        "list_tasks" => "list",
        "add_task" => "add",
        "complete_task" => "toggle",
        "update_task" => "edit",
        "delete_task" => "delete",
        "set_note" => "note",
        other => bail!("unknown tool '{other}'"),
    };
    let mut body = if args.is_object() {
        args.clone()
    } else {
        json!({})
    };
    if op == "toggle" && body["done"].is_null() {
        body["done"] = json!(true);
    }
    body["op"] = json!(op);
    body["by"] = json!("agent");
    Ok(body)
}

fn send(port: u16, body: &Value) -> Result<String> {
    let http: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(8)))
        .http_status_as_error(false)
        .proxy(None)
        .build()
        .into();
    let mut res = http
        .post(format!("http://127.0.0.1:{port}/api/tasks"))
        .header("Content-Type", "application/json")
        .send(body.to_string())
        .map_err(|_| anyhow!("the RustBox agent is not running on this computer"))?;
    let status = res.status();
    let text = res.body_mut().read_to_string()?;
    if !status.is_success() {
        bail!("RustBox refused: {text}");
    }
    Ok(text)
}

/// The answer to one message (`None` for notifications).
pub fn answer(msg: &Value, call: &dyn Fn(&Value) -> Result<String>) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg["method"].as_str()?;
    let result = match method {
        "initialize" => json!({
            "protocolVersion": msg["params"]["protocolVersion"].as_str().unwrap_or(PROTOCOL),
            "capabilities": { "tools": {} },
            "serverInfo": { "name": "rustbox", "version": env!("CARGO_PKG_VERSION") },
        }),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": tools() }),
        "tools/call" => {
            let p = &msg["params"];
            let out =
                request(p["name"].as_str().unwrap_or(""), &p["arguments"]).and_then(|b| call(&b));
            let (text, failed) = match out {
                Ok(t) => (t, false),
                Err(e) => (format!("{e:#}"), true),
            };
            json!({ "content": [{ "type": "text", "text": text }], "isError": failed })
        }
        _ => {
            return Some(json!({ "jsonrpc": "2.0", "id": id,
                "error": { "code": -32601, "message": "method not found" } }))
        }
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

/// Serve until stdin closes. Nothing but protocol messages goes to stdout.
pub fn serve(port: u16) -> Result<()> {
    let mut out = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let reply = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => answer(&msg, &|b| send(port, b)),
            Err(_) => Some(json!({ "jsonrpc": "2.0", "id": null,
                "error": { "code": -32700, "message": "parse error" } })),
        };
        if let Some(r) = reply {
            writeln!(out, "{r}")?;
            out.flush()?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_tools_and_calls() {
        let echo = |b: &Value| Ok(b.to_string());
        let init = answer(
            &json!({"id": 1, "method": "initialize", "params": {"protocolVersion": "x"}}),
            &echo,
        )
        .unwrap();
        assert_eq!(init["result"]["protocolVersion"], "x");
        assert!(answer(&json!({"method": "notifications/initialized"}), &echo).is_none());
        let list = answer(&json!({"id": 2, "method": "tools/list"}), &echo).unwrap();
        for t in list["result"]["tools"].as_array().unwrap() {
            assert!(request(t["name"].as_str().unwrap(), &json!({})).is_ok());
        }
        let done = answer(
            &json!({"id": 3, "method": "tools/call",
            "params": {"name": "complete_task", "arguments": {"id": 4}}}),
            &echo,
        )
        .unwrap();
        let sent: Value =
            serde_json::from_str(done["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert_eq!(
            sent,
            json!({"id": 4, "done": true, "op": "toggle", "by": "agent"})
        );
        let bad = answer(
            &json!({"id": 4, "method": "tools/call", "params": {"name": "nope"}}),
            &echo,
        )
        .unwrap();
        assert_eq!(bad["result"]["isError"], true);
        assert_eq!(
            answer(&json!({"id": 5, "method": "x"}), &echo).unwrap()["error"]["code"],
            -32601
        );
    }
}
