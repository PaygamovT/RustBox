//! Hook receiver, permission prompts, notices and plugin routes against an in-process agent,
//! plus the `rustbox-hook` helper binary against the same agent.

mod common;

use std::process::Stdio;
use std::time::Duration;

use common::*;
use reqwest::StatusCode;
use rustbox_agent::providers::hooks::attention_for;
use rustbox_protocol::KEY_HEADER;
use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;

fn token(h: &Harness) -> String {
    rustbox_agent::providers::hooks::read_hook_info(h.dir.path())
        .expect("hook.json")
        .1
}

async fn hook(h: &Harness, tool: &str, query: &str, body: Value, tok: &str) -> reqwest::Response {
    h.http
        .post(h.local(&format!("/api/hook/{tool}?{query}")))
        .header("X-RustBox-Hook-Token", tok)
        .body(body.to_string())
        .send()
        .await
        .unwrap()
}

/// Wait until a prompt is pending and return its id.
async fn pending_id(h: &Harness) -> u64 {
    let att = attention_for(h.dir.path());
    for _ in 0..100 {
        if let Some(id) = att.feed(1_700_000_000_000)["prompts"][0]["id"].as_u64() {
            return id;
        }
        sleep_ms(20).await;
    }
    panic!("no prompt appeared");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tokens_listeners_and_state_events() {
    let h = Harness::new(false).await;
    let tok = token(&h);
    let ev =
        json!({"hook_event_name": "UserPromptSubmit", "session_id": "s1", "cwd": "C:\\dev\\app"});
    assert_eq!(
        hook(&h, "claude", "", ev.clone(), "wrong").await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        hook(&h, "claude", "", ev.clone(), "").await.status(),
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        hook(&h, "nosuchtool", "", ev.clone(), &tok).await.status(),
        StatusCode::NOT_FOUND
    );
    let big = json!({"x": "a".repeat(70_000)});
    assert_eq!(
        hook(&h, "claude", "", big, &tok).await.status(),
        StatusCode::PAYLOAD_TOO_LARGE
    );
    let r: Value = hook(&h, "claude", "", ev, &tok).await.json().await.unwrap();
    assert_eq!(
        (r["decision"].as_str(), r["exit"].as_i64()),
        (Some("none"), Some(0))
    );
    let rows = attention_for(h.dir.path()).session_rows(1_700_000_000_000);
    assert_eq!(
        (rows[0]["state"].as_str(), rows[0]["title"].as_str()),
        (Some("working"), Some("app"))
    );
    // the hook route is not reachable on the phone listeners, even with the right token
    let r = h
        .http
        .post(h.usb("/api/hook/claude"))
        .header("X-RustBox-Hook-Token", &tok)
        .body("{}")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::FORBIDDEN);
    // plugin and mute routes are local only too
    let key = h.usb_key().await;
    for p in ["/api/plugins", "/api/notify/sources"] {
        let r = h
            .http
            .get(h.usb(p))
            .header(KEY_HEADER, &key)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), StatusCode::FORBIDDEN, "{p}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_prompt_is_answered_from_the_phone_and_defaults_to_deny() {
    let h = Harness::new(false).await;
    let tok = token(&h);
    let perm = json!({"hook_event_name": "PermissionRequest", "session_id": "s1", "cwd": "/home/me/app",
        "tool_name": "Bash", "tool_input": {"command": "rm -rf build"}});
    let (url, t2, p2) = (
        h.local("/api/hook/claude?timeout=30"),
        tok.clone(),
        perm.clone(),
    );
    let waiting = tokio::spawn(async move {
        reqwest::Client::new()
            .post(url)
            .header("X-RustBox-Hook-Token", t2)
            .body(p2.to_string())
            .send()
            .await
            .unwrap()
            .json::<Value>()
            .await
            .unwrap()
    });
    let id = pending_id(&h).await;
    // the phone needs its key; a bad decision is refused
    assert_eq!(
        h.http
            .post(h.usb(&format!("/api/prompt/{id}")))
            .body("{}")
            .send()
            .await
            .unwrap()
            .status(),
        StatusCode::UNAUTHORIZED
    );
    let key = h.usb_key().await;
    let answer = |d: &str| {
        h.http
            .post(h.usb(&format!("/api/prompt/{id}")))
            .header(KEY_HEADER, key.clone())
            .body(json!({"decision": d}).to_string())
    };
    assert_eq!(
        answer("maybe").send().await.unwrap().status(),
        StatusCode::BAD_REQUEST
    );
    assert!(answer("always").send().await.unwrap().status().is_success());
    let r = waiting.await.unwrap();
    assert_eq!(r["decision"], "allow");
    let out: Value = serde_json::from_str(r["stdout"].as_str().unwrap()).unwrap();
    assert_eq!(out["hookSpecificOutput"]["decision"]["behavior"], "allow");
    assert_eq!(
        answer("deny").send().await.unwrap().status(),
        StatusCode::GONE,
        "answered once"
    );
    // "always" made the same tool in the same session pass at once
    let r: Value = hook(&h, "claude", "timeout=30", perm.clone(), &tok)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(r["decision"], "allow");
    // another tool: nobody answers -> deny after the timeout (minimum 5 s)
    let other = json!({"hook_event_name": "PermissionRequest", "session_id": "s1", "tool_name": "Write", "tool_input": {"file_path": "x"}});
    let t = std::time::Instant::now();
    let r: Value = hook(&h, "claude", "timeout=5", other.clone(), &tok)
        .await
        .json()
        .await
        .unwrap();
    assert!(t.elapsed() >= Duration::from_secs(4));
    assert_eq!(r["decision"], "deny");
    assert!(r["stdout"]
        .as_str()
        .unwrap()
        .contains("\"behavior\":\"deny\""));
    // ... or nothing at all when the helper asked for `on_timeout=ask`
    let r: Value = hook(&h, "claude", "timeout=5&on_timeout=ask", other, &tok)
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(
        (r["decision"].as_str(), r["stdout"].as_str()),
        (Some("ask"), Some(""))
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn notify_adds_toasts_with_per_source_mute() {
    let h = Harness::new(false).await;
    let post = |b: Value| {
        h.http
            .post(h.local("/api/notify"))
            .body(b.to_string())
            .send()
    };
    assert!(
        post(json!({"title": "Build", "text": "ok", "source": "ci"}))
            .await
            .unwrap()
            .status()
            .is_success()
    );
    assert!(post(json!({"title": "Hi"}))
        .await
        .unwrap()
        .status()
        .is_success());
    let att = attention_for(h.dir.path());
    assert_eq!(
        att.feed(1_700_000_000_000)["notices"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let r = h
        .http
        .put(h.local("/api/notify/mute"))
        .body(json!({"sources": ["ci"]}).to_string())
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    post(json!({"title": "Build 2", "source": "ci"}))
        .await
        .unwrap();
    assert_eq!(
        att.feed(1_700_000_000_000)["notices"]
            .as_array()
            .unwrap()
            .len(),
        2,
        "muted source adds no toast"
    );
    // ... but the message still reaches the inbox widget's list
    assert_eq!(
        rustbox_agent::providers::web_accounts::inbox::load(h.dir.path()).len(),
        3
    );
    let s: Value = h
        .http
        .get(h.local("/api/notify/sources"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(s["sources"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["name"] == "ci" && x["muted"] == true));
    // the mute list survives in the data dir
    assert!(rustbox_agent::providers::hooks::load_muted(h.dir.path()).contains("ci"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_attention_feed_is_always_active_and_plugins_need_approval() {
    let h = Harness::new(false).await;
    let feeds: Value = h
        .http
        .get(h.local("/api/feeds"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let _ = feeds; // listing is demand driven; the contract is the always-on set:
    assert!(
        rustbox_protocol::active_feed_ids(&rustbox_protocol::Config::default())
            .contains("attention")
    );
    // plugin routes
    let pdir = h.dir.path().join("plugins/demo");
    std::fs::create_dir_all(&pdir).unwrap();
    std::fs::write(
        pdir.join("plugin.json"),
        json!({"id": "demo", "name": "Demo",
        "feeds": [{"id": "f", "command": ["python", "x.py"]}]})
        .to_string(),
    )
    .unwrap();
    let l: Value = h
        .http
        .get(h.local("/api/plugins"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(l["plugins"][0]["state"], "disabled");
    let hash = l["plugins"][0]["hash"].as_str().unwrap().to_string();
    let r = h
        .http
        .post(h.local("/api/plugins/demo/approve"))
        .body(json!({"hash": "0000"}).to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), StatusCode::CONFLICT);
    let r = h
        .http
        .post(h.local("/api/plugins/demo/approve"))
        .body(json!({"hash": hash}).to_string())
        .send()
        .await
        .unwrap();
    assert!(r.status().is_success());
    let l: Value = h
        .http
        .get(h.local("/api/plugins"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(l["plugins"][0]["state"], "approved");
    std::fs::write(pdir.join("x.py"), "print(1)").unwrap();
    let l: Value = h
        .http
        .get(h.local("/api/plugins"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(l["plugins"][0]["state"], "changed");
}

async fn run_helper(h: &Harness, args: &[&str], stdin: &str) -> (String, String, i32) {
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_rustbox-hook"))
        .arg("--data-dir")
        .arg(h.dir.path())
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut si = child.stdin.take().unwrap();
    si.write_all(stdin.as_bytes()).await.unwrap();
    drop(si);
    let o = child.wait_with_output().await.unwrap();
    (
        String::from_utf8_lossy(&o.stdout).trim().to_string(),
        String::from_utf8_lossy(&o.stderr).trim().to_string(),
        o.status.code().unwrap_or(-1),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_helper_binary_talks_to_the_agent() {
    let h = Harness::new(false).await;
    // state event: silent success
    let (o, _, c) = run_helper(
        &h,
        &["claude"],
        r#"{"hook_event_name":"SessionStart","session_id":"z","cwd":"/a/b/proj"}"#,
    )
    .await;
    assert_eq!((o.as_str(), c), ("", 0));
    assert_eq!(
        attention_for(h.dir.path()).session_rows(1_700_000_000_000)[0]["title"],
        "proj"
    );
    // generic tool, denied from the "phone": exit 2 and a reason
    let perm = r#"{"session_id":"z","tool_name":"Shell","tool_input":{"command":"ls"}}"#;
    let hd = tokio::spawn({
        let att = attention_for(h.dir.path());
        async move {
            for _ in 0..200 {
                if let Some(id) = att.feed(1_700_000_000_000)["prompts"][0]["id"].as_u64() {
                    att.decide(id, rustbox_agent::providers::hooks::Decision::Deny);
                    return;
                }
                sleep_ms(20).await;
            }
        }
    });
    let (o, e, c) = run_helper(
        &h,
        &["hermes", "--event", "PermissionRequest", "--timeout", "20"],
        perm,
    )
    .await;
    hd.await.unwrap();
    assert_eq!(c, 2, "{o} {e}");
    assert!(o.contains("\"decision\":\"deny\""), "{o}");
    assert!(e.contains("Denied from the phone"), "{e}");
    // Codex style: the JSON arrives as the last argument
    let (_, _, c) = run_helper(
        &h,
        &[
            "codex",
            "--event",
            "agent-turn-complete",
            r#"{"thread-id":"t1","cwd":"/x/y"}"#,
        ],
        "",
    )
    .await;
    assert_eq!(c, 0);
    let rows = attention_for(h.dir.path()).session_rows(1_700_000_000_000);
    assert!(
        rows.iter().any(|r| r["id"] == "t1" && r["state"] == "idle"),
        "{rows:?}"
    );
    // no agent (no hook.json): quiet exit 0
    let empty = tempfile::tempdir().unwrap();
    let o = tokio::process::Command::new(env!("CARGO_BIN_EXE_rustbox-hook"))
        .arg("--data-dir")
        .arg(empty.path())
        .arg("claude")
        .stdin(Stdio::null())
        .output()
        .await
        .unwrap();
    assert!(o.status.success() && o.stdout.is_empty());
}
