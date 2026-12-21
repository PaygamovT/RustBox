//! Turns the JSON that a coding-agent tool sends to its hook command into a neutral [`Event`],
//! and a phone decision back into the stdout/exit code that tool expects.
//!
//! Claude Code's formats are the documented ones. The others are *best effort* (field names are
//! guessed from each tool's docs and read tolerantly); see `docs/HOOKS.md` for what is verified.

use serde_json::Value;

/// Tools that may talk to the hook receiver.
pub const TOOLS: &[&str] = &[
    "claude", "codex", "opencode", "cursor", "copilot", "pi", "vibe", "workbuddy", "hermes",
];

/// Human name of a tool.
pub fn display_name(tool: &str) -> &str {
    match tool {
        "claude" => "Claude Code",
        "codex" => "Codex",
        "opencode" => "OpenCode",
        "cursor" => "Cursor",
        "copilot" => "Copilot CLI",
        "pi" => "Pi",
        "vibe" => "Vibe",
        "workbuddy" => "WorkBuddy",
        "hermes" => "Hermes",
        o => o,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Start,
    Working,
    /// The tool says it needs the user (a notification, not a decision).
    Waiting,
    Idle,
    End,
    /// A permission request: the hook waits for Allow/Deny.
    Permission,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub kind: Kind,
    pub session: String,
    /// Last folder of the working directory (never the full path).
    pub title: String,
    pub tool_name: String,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow,
    Deny,
    /// Allow, and allow this tool in this session from now on.
    Always,
}

fn text<'a>(v: &'a Value, keys: &[&str]) -> Option<&'a str> {
    keys.iter()
        .find_map(|k| v.get(k).and_then(Value::as_str))
        .filter(|s| !s.is_empty())
}

pub fn clean(s: &str, max: usize) -> String {
    s.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max)
        .collect::<String>()
        .trim()
        .to_string()
}

fn folder(cwd: &str) -> String {
    cwd.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .to_string()
}

/// A short description of what a tool call wants to do.
fn detail_of(v: &Value) -> String {
    let input = v
        .get("tool_input")
        .or_else(|| v.get("toolInput"))
        .or_else(|| v.get("input"))
        .or_else(|| v.get("arguments"))
        .or_else(|| v.get("args"));
    let Some(i) = input else {
        return clean(text(v, &["message", "command", "prompt"]).unwrap_or(""), 300);
    };
    if let Some(s) = i.as_str() {
        return clean(s, 300);
    }
    for k in ["command", "file_path", "path", "url", "pattern", "description", "query"] {
        if let Some(s) = i.get(k).and_then(Value::as_str) {
            return clean(s, 300);
        }
    }
    clean(&i.to_string(), 300)
}

fn kind_of(name: &str) -> Kind {
    let n = name.to_ascii_lowercase().replace(['_', '-', ' '], "");
    let has = |p: &[&str]| p.iter().any(|x| n.contains(x));
    if has(&["permission", "approval", "approve", "beforeshell", "askuser"]) {
        Kind::Permission
    } else if has(&["sessionend", "exit", "shutdown", "sessionstop"]) {
        Kind::End
    } else if has(&["sessionstart", "start"]) && !has(&["prompt", "tool"]) {
        Kind::Start
    } else if has(&["notification", "waiting", "needsinput", "elicitation"]) {
        Kind::Waiting
    } else if has(&["stop", "complete", "finish", "idle", "endturn", "done", "agentturn"]) {
        Kind::Idle
    } else {
        Kind::Working
    }
}

/// Parse a hook payload. `event` (the `?event=` query) wins over the payload's own event name.
pub fn parse(tool: &str, event: Option<&str>, v: &Value) -> Event {
    let name = event
        .filter(|e| !e.is_empty())
        .or_else(|| text(v, &["hook_event_name", "hookEventName", "event", "type", "event_name"]))
        .unwrap_or("");
    let cwd = text(v, &["cwd", "workspace", "workdir", "project_dir", "projectDir"]).unwrap_or("");
    let session = text(
        v,
        &["session_id", "sessionId", "conversation_id", "conversationId", "thread_id", "thread-id", "id"],
    )
    .unwrap_or("default");
    let mut title = folder(cwd);
    if title.is_empty() {
        title = display_name(tool).to_string();
    }
    Event {
        kind: kind_of(name),
        session: clean(session, 80),
        title: clean(&title, 60),
        tool_name: clean(text(v, &["tool_name", "toolName", "tool", "command_name"]).unwrap_or("tool"), 60),
        detail: detail_of(v),
    }
}

/// What the helper prints/exits with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    pub stdout: String,
    pub stderr: String,
    pub exit: i32,
}

impl Reply {
    pub fn none() -> Reply {
        Reply { stdout: String::new(), stderr: String::new(), exit: 0 }
    }
}

/// Output dialect of a tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    /// Claude Code (and Codex, which copies it): `hookSpecificOutput`.
    Claude,
    /// Cursor: `{"permission": ...}`.
    Cursor,
    /// Copilot CLI: `{"permissionDecision": ...}`.
    Copilot,
    /// Everything else: `{"decision": ..., "reason": ...}`, exit 2 on deny.
    Generic,
}

pub fn style_of(tool: &str) -> Style {
    match tool {
        "claude" | "codex" => Style::Claude,
        "cursor" => Style::Cursor,
        "copilot" => Style::Copilot,
        _ => Style::Generic,
    }
}

/// The reply for a finished permission request. `None` = no answer in time and the user chose
/// `on_timeout=ask`: print nothing so the tool shows its own prompt.
pub fn reply(tool: &str, event_name: &str, d: Option<Decision>, reason: &str) -> Reply {
    let Some(d) = d else { return Reply::none() };
    let allow = d != Decision::Deny;
    let word = if allow { "allow" } else { "deny" };
    let (out, deny_exit) = match style_of(tool) {
        Style::Claude => {
            let en = if event_name.is_empty() { "PermissionRequest" } else { event_name };
            let body = if en == "PreToolUse" {
                serde_json::json!({"hookSpecificOutput": {"hookEventName": "PreToolUse",
                    "permissionDecision": word, "permissionDecisionReason": reason}})
            } else {
                let mut dec = serde_json::json!({ "behavior": word });
                if !allow {
                    dec["message"] = reason.into();
                }
                serde_json::json!({"hookSpecificOutput": {"hookEventName": en, "decision": dec}})
            };
            (body, 0)
        }
        Style::Cursor => (
            serde_json::json!({"permission": word, "userMessage": reason, "agentMessage": reason}),
            0,
        ),
        Style::Copilot => (
            serde_json::json!({"permissionDecision": word, "permissionDecisionReason": reason}),
            0,
        ),
        Style::Generic => (serde_json::json!({"decision": word, "reason": reason}), 2),
    };
    Reply {
        stdout: out.to_string(),
        stderr: if allow { String::new() } else { reason.to_string() },
        exit: if allow { 0 } else { deny_exit },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn every_tool_has_a_snippet_and_a_name() {
        for t in TOOLS {
            assert!(!crate::hook_snippets::snippet(t, "/x/rustbox-hook").contains("unknown tool"), "{t}");
            assert_ne!(display_name(t), *t, "{t}");
        }
    }

    #[test]
    fn claude_events() {
        let v = json!({"hook_event_name": "PermissionRequest", "session_id": "s1",
            "cwd": "C:\\dev\\my-app", "tool_name": "Bash", "tool_input": {"command": "rm -rf build"}});
        let e = parse("claude", None, &v);
        assert_eq!(
            (e.kind, e.session.as_str(), e.title.as_str(), e.tool_name.as_str(), e.detail.as_str()),
            (Kind::Permission, "s1", "my-app", "Bash", "rm -rf build")
        );
        for (n, k) in [
            ("SessionStart", Kind::Start),
            ("UserPromptSubmit", Kind::Working),
            ("PreToolUse", Kind::Working),
            ("PostToolUse", Kind::Working),
            ("Notification", Kind::Waiting),
            ("Stop", Kind::Idle),
            ("SubagentStop", Kind::Idle),
            ("SessionEnd", Kind::End),
        ] {
            assert_eq!(parse("claude", Some(n), &json!({})).kind, k, "{n}");
        }
    }

    #[test]
    fn tolerant_for_other_tools() {
        let v = json!({"event": "agent-turn-complete", "thread-id": "t9", "cwd": "/home/me/proj/"});
        let e = parse("codex", None, &v);
        assert_eq!((e.kind, e.session.as_str(), e.title.as_str()), (Kind::Idle, "t9", "proj"));
        let e = parse("cursor", Some("beforeShellExecution"), &json!({"command": "ls"}));
        assert_eq!((e.kind, e.detail.as_str(), e.session.as_str()), (Kind::Permission, "ls", "default"));
        assert_eq!(parse("pi", None, &json!("junk")).kind, Kind::Working);
    }

    #[test]
    fn replies_per_dialect() {
        let r = reply("claude", "PermissionRequest", Some(Decision::Allow), "");
        let v: Value = serde_json::from_str(&r.stdout).unwrap();
        assert_eq!(v["hookSpecificOutput"]["decision"]["behavior"], "allow");
        let r = reply("claude", "PermissionRequest", Some(Decision::Deny), "no");
        let v: Value = serde_json::from_str(&r.stdout).unwrap();
        assert_eq!((v["hookSpecificOutput"]["decision"]["behavior"].as_str(), v["hookSpecificOutput"]["decision"]["message"].as_str()), (Some("deny"), Some("no")));
        let r = reply("claude", "PreToolUse", Some(Decision::Always), "");
        assert!(r.stdout.contains("\"permissionDecision\":\"allow\""));
        assert!(reply("cursor", "", Some(Decision::Deny), "x").stdout.contains("\"permission\":\"deny\""));
        assert!(reply("copilot", "", Some(Decision::Allow), "").stdout.contains("permissionDecision"));
        let g = reply("hermes", "", Some(Decision::Deny), "timeout");
        assert_eq!((g.exit, g.stderr.as_str()), (2, "timeout"));
        assert_eq!(reply("claude", "PermissionRequest", None, ""), Reply::none());
    }

    #[test]
    fn details_are_short_and_clean() {
        let long = "a\u{7}".repeat(500);
        let e = parse("claude", Some("PermissionRequest"), &json!({"tool_input": {"command": long}}));
        assert!(e.detail.chars().count() <= 300 && e.detail.len() > 250);
        assert!(!e.detail.contains('\u{7}'));
    }
}
