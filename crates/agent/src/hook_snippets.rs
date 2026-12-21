//! Ready-made configuration snippets for `rustbox-hook` (printed, never written to a tool's
//! configuration by RustBox). `exe` is the full path of the helper. See `docs/HOOKS.md`.

fn q(exe: &str) -> String {
    if exe.contains(' ') {
        format!("\\\"{exe}\\\"")
    } else {
        exe.to_string()
    }
}

/// The snippet for `tool` (one of `providers::hooks::adapt::TOOLS`).
pub fn snippet(tool: &str, exe: &str) -> String {
    let e = q(exe);
    let jexe = exe.replace('\\', "\\\\");
    let ej = if exe.contains(' ') {
        format!("\\\"{jexe}\\\"")
    } else {
        jexe.clone()
    };
    match tool {
        "claude" => {
            let one = |ev: &str, extra: &str, t: u32| {
                format!(
                    "    \"{ev}\": [{{ \"hooks\": [{{ \"type\": \"command\", \"command\": \"{ej} claude{extra}\", \"timeout\": {t} }}] }}]"
                )
            };
            let rows = [
                one("SessionStart", "", 10),
                one("UserPromptSubmit", "", 10),
                one("Notification", "", 10),
                one("Stop", "", 10),
                one("SessionEnd", "", 10),
                one("PermissionRequest", " --timeout 110", 120),
            ];
            format!(
                "// merge into ~/.claude/settings.json (or a project's .claude/settings.json)\n{{\n  \"hooks\": {{\n{}\n  }}\n}}",
                rows.join(",\n")
            )
        }
        "codex" => format!(
            "# ~/.codex/config.toml  (state and \"finished\" notices only; Codex's `notify` cannot answer a permission prompt)\nnotify = [\"{jexe}\", \"codex\", \"--event\", \"agent-turn-complete\"]\n# UNVERIFIED: newer Codex builds may offer approval hooks; point them at\n#   {e} codex --event PermissionRequest"
        ),
        "cursor" => format!(
            "// ~/.cursor/hooks.json  (UNVERIFIED against a real Cursor)\n{{\n  \"version\": 1,\n  \"hooks\": {{\n    \"beforeShellExecution\": [{{ \"command\": \"{ej} cursor --event beforeShellExecution --timeout 110\" }}],\n    \"stop\": [{{ \"command\": \"{ej} cursor --event stop\" }}]\n  }}\n}}"
        ),
        "copilot" => format!(
            "// .github/hooks/rustbox.json in the repository  (UNVERIFIED against a real Copilot CLI)\n{{\n  \"version\": 1,\n  \"hooks\": {{\n    \"preToolUse\": [{{ \"type\": \"command\", \"bash\": \"{ej} copilot --event PermissionRequest --timeout 110\", \"powershell\": \"{ej} copilot --event PermissionRequest --timeout 110\", \"timeoutSec\": 120 }}],\n    \"sessionEnd\": [{{ \"type\": \"command\", \"bash\": \"{ej} copilot --event SessionEnd\", \"powershell\": \"{ej} copilot --event SessionEnd\" }}]\n  }}\n}}"
        ),
        "opencode" | "pi" | "vibe" | "workbuddy" | "hermes" => format!(
            "# {tool}: UNVERIFIED, no ready-made file. Point the tool's hook / plugin command at\n#   state events:       {e} {tool} --event Stop            (also SessionStart, UserPromptSubmit, SessionEnd)\n#   permission prompt:  {e} {tool} --event PermissionRequest --timeout 110\n# Send the event's JSON on stdin (fields: session_id, cwd, tool_name, tool_input). The command prints\n#   {{\"decision\":\"allow\"|\"deny\",\"reason\":...}} and exits 2 on deny."
        ),
        _ => format!("unknown tool '{tool}'"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claude_snippet_is_valid_json_after_the_comment() {
        for exe in [
            "C:\\Tools\\rustbox-hook.exe",
            "C:\\Program Files\\RustBox\\rustbox-hook.exe",
            "/usr/bin/rustbox-hook",
        ] {
            let s = snippet("claude", exe);
            let json: String = s.lines().skip(1).collect::<Vec<_>>().join("\n");
            let v: serde_json::Value =
                serde_json::from_str(&json).unwrap_or_else(|e| panic!("{e}: {json}"));
            let cmd = v["hooks"]["PermissionRequest"][0]["hooks"][0]["command"]
                .as_str()
                .unwrap();
            assert!(
                cmd.ends_with("claude --timeout 110") && cmd.contains("rustbox-hook"),
                "{cmd}"
            );
        }
    }

    #[test]
    fn every_tool_has_a_snippet() {
        for t in [
            "claude",
            "codex",
            "opencode",
            "cursor",
            "copilot",
            "pi",
            "vibe",
            "workbuddy",
            "hermes",
        ] {
            assert!(
                !snippet(t, "/x/rustbox-hook").contains("unknown tool"),
                "{t}"
            );
        }
    }
}
