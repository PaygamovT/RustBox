//! Tests with a fake system: every operation is recorded, nothing touches the real PC.

use std::net::UdpSocket;

use super::*;
use crate::platform::{HttpClient, MemSecretStore, WidgetDataStore};
use crate::server::{Clock, ManualClock};

#[derive(Default)]
struct Fake {
    log: Mutex<Vec<String>>,
    /// output for `run` by program + first arg prefix
    outputs: Mutex<Vec<(String, String, i32)>>,
}

impl Fake {
    fn said(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
    fn push(&self, s: String) {
        self.log.lock().unwrap().push(s);
    }
    fn reply(&self, key: &str, out: &str, code: i32) {
        self.outputs.lock().unwrap().push((key.into(), out.into(), code));
    }
}

struct FakeServer(bool, Arc<Fake>);
impl Server for FakeServer {
    fn running(&mut self) -> bool {
        self.0
    }
    fn stop(&mut self) {
        self.0 = false;
        self.1.push("server-stop".into());
    }
    fn tail(&self) -> String {
        "listening on 3000".into()
    }
}

struct FakeSys(Arc<Fake>);

impl Sys for FakeSys {
    fn supported(&self) -> bool {
        true
    }
    fn run(&self, program: &str, args: &[String], cwd: Option<&str>, _t: Duration, _m: usize) -> Result<(String, Option<i32>)> {
        let line = format!("run {program} {}", args.join(" "));
        self.0.push(format!("{line}{}", cwd.map(|c| format!(" @{c}")).unwrap_or_default()));
        for (k, out, code) in self.0.outputs.lock().unwrap().iter() {
            if line.starts_with(k.as_str()) {
                return Ok((out.clone(), Some(*code)));
            }
        }
        Ok((String::new(), Some(0)))
    }
    fn spawn(&self, program: &str, args: &[String]) -> Result<()> {
        self.0.push(format!("spawn {program} {}", args.join(" ")));
        Ok(())
    }
    fn start_server(&self, program: &str, args: &[String], cwd: Option<&str>) -> Result<Box<dyn Server>> {
        self.0.push(format!("server {program} {} @{}", args.join(" "), cwd.unwrap_or("")));
        Ok(Box::new(FakeServer(true, self.0.clone())))
    }
    fn keys(&self, combo: &str) -> Result<()> {
        self.0.push(format!("keys {combo}"));
        Ok(())
    }
    fn type_text(&self, text: &str) -> Result<()> {
        self.0.push(format!("type {text}"));
        Ok(())
    }
    fn udp(&self, host: &str, port: u16, data: &[u8]) -> Result<()> {
        self.0.push(format!("udp {host}:{port} {}", data.len()));
        Ok(())
    }
    fn midi(&self, device: &str, bytes: &[u8]) -> Result<()> {
        self.0.push(format!("midi {device} {bytes:?}"));
        Ok(())
    }
    fn lock(&self) -> Result<()> {
        self.0.push("lock".into());
        Ok(())
    }
    fn display_off(&self) -> Result<()> {
        self.0.push("display-off".into());
        Ok(())
    }
}

struct Rig {
    fake: Arc<Fake>,
    deck: Arc<Deck>,
    clock: Arc<ManualClock>,
    ctx: ProviderCtx,
    _dir: tempfile::TempDir,
}

fn rig() -> Rig {
    let fake = Arc::new(Fake::default());
    let deck = Deck::new(Arc::new(FakeSys(fake.clone())), true);
    let clock = Arc::new(ManualClock::new(1_000_000));
    let dir = tempfile::tempdir().unwrap();
    let secrets = Arc::new(MemSecretStore::new());
    let ctx = ProviderCtx {
        secrets,
        data_dir: dir.path().into(),
        widget_data: Arc::new(WidgetDataStore::open(dir.path()).unwrap()),
        http: HttpClient::default(),
        clock: clock.clone(),
    };
    Rig { fake, deck, clock, ctx, _dir: dir }
}

fn widget(kind: &str, opts: Value) -> Widget {
    Widget { id: "w1".into(), kind: kind.into(), options: opts.as_object().cloned().unwrap_or_default(), ..Widget::default() }
}

impl Rig {
    fn act(&self, w: &Widget, action: &str, args: Value) -> Result<Value> {
        self.deck.handle(&self.ctx, w, action, &args)
    }
    fn tick(&self, ms: u64) {
        self.clock.advance_ms(ms);
    }
}

#[test]
fn only_configured_entries_run() {
    let r = rig();
    let w = widget("app-dock", json!({ "items": ["Calc | calc.exe | 🧮", "Site | open:https://example.com"] }));
    r.act(&w, "deck.run", json!({ "index": 0 })).unwrap();
    r.act(&w, "deck.run", json!({ "index": 1 })).unwrap();
    assert!(r.act(&w, "deck.run", json!({ "index": 2 })).is_err());
    assert!(r.act(&w, "deck.run", json!({})).is_err());
    // command text in the arguments is ignored; there is no way to pass it
    r.act(&w, "deck.run", json!({ "index": 0, "command": "format c:", "program": "evil.exe" })).unwrap();
    let said = r.fake.said();
    assert_eq!(said[0], "spawn calc.exe ");
    assert!(said[1].starts_with("spawn ") && said[1].ends_with("https://example.com"));
    assert!(said.iter().all(|s| !s.contains("evil") && !s.contains("format")));
}

#[test]
fn actions_must_match_the_widget_kind() {
    let r = rig();
    let w = widget("hotkeys", json!({ "items": ["Copy | ctrl+c"] }));
    assert!(r.act(&w, "deck.power", json!({ "op": "shutdown", "confirm": true })).is_err());
    assert!(r.act(&w, "deck.service", json!({ "index": 0, "op": "stop" })).is_err());
    r.act(&w, "deck.run", json!({ "index": 0 })).unwrap();
    assert_eq!(r.fake.said(), ["keys ctrl+c"]);
}

#[test]
fn rate_limit_applies_to_runs() {
    let r = rig();
    let w = widget("hotkeys", json!({ "items": ["A | ctrl+a"] }));
    for _ in 0..10 {
        r.act(&w, "deck.run", json!({ "index": 0 })).unwrap();
    }
    assert!(r.act(&w, "deck.run", json!({ "index": 0 })).is_err());
    r.tick(5100);
    assert!(r.act(&w, "deck.run", json!({ "index": 0 })).is_ok());
}

#[test]
fn power_needs_enable_flag_two_taps_and_a_gap() {
    let r = rig();
    let off = widget("power-controls", json!({}));
    assert!(r.act(&off, "deck.power", json!({ "op": "shutdown", "confirm": true })).is_err());
    let w = widget("power-controls", json!({ "enabled": true, "showShutdown": true, "showRestart": false }));
    // a lone confirm without the arming tap is refused
    assert!(r.act(&w, "deck.power", json!({ "op": "shutdown", "confirm": true })).is_err());
    // first tap only arms
    let v = r.act(&w, "deck.power", json!({ "op": "shutdown" })).unwrap();
    assert_eq!(v["armed"], true);
    assert!(r.fake.said().is_empty());
    // a hidden button cannot be used even when armed
    assert!(r.act(&w, "deck.power", json!({ "op": "restart" })).is_err());
    // confirm for another op does not carry over
    assert!(r.act(&w, "deck.power", json!({ "op": "sleep", "confirm": true })).is_err());
    r.act(&w, "deck.power", json!({ "op": "shutdown", "confirm": true })).unwrap();
    let expected = if cfg!(windows) {
        "run shutdown.exe /s /t 10"
    } else if cfg!(target_os = "macos") {
        "run osascript"
    } else {
        "run systemctl poweroff"
    };
    assert_eq!(r.fake.said().len(), 1);
    assert!(r.fake.said()[0].starts_with(expected), "{:?}", r.fake.said());
    // arming expires and a second power action is spaced out
    r.act(&w, "deck.power", json!({ "op": "shutdown" })).unwrap();
    r.tick(9000);
    assert!(r.act(&w, "deck.power", json!({ "op": "shutdown", "confirm": true })).is_err());
    r.act(&w, "deck.power", json!({ "op": "shutdown" })).unwrap();
    assert!(r.act(&w, "deck.power", json!({ "op": "shutdown", "confirm": true })).is_err());
    assert_eq!(r.fake.said().len(), 1);
    // unknown operations never reach the system
    assert!(r.act(&w, "deck.power", json!({ "op": "format" })).is_err());
    // aborting needs no confirmation
    if !cfg!(windows) {
        return; // only Windows can take a shutdown back
    }
    r.act(&w, "deck.power", json!({ "op": "abort" })).unwrap();
    assert_eq!(r.fake.said().last().unwrap(), "run shutdown.exe /a");
}

#[test]
fn services_start_stop_restart() {
    let r = rig();
    let w = widget("services", json!({ "items": ["Spool | Spooler", "Bad | -x"], "allowStop": true }));
    r.act(&w, "deck.service", json!({ "index": 0, "op": "start" })).unwrap();
    assert_eq!(r.fake.said(), ["run sc.exe start Spooler"]);
    assert!(r.act(&w, "deck.service", json!({ "index": 1, "op": "start" })).is_err());
    // stop: two taps
    assert_eq!(r.act(&w, "deck.service", json!({ "index": 0, "op": "stop" })).unwrap()["armed"], true);
    assert_eq!(r.fake.said().len(), 1);
    r.act(&w, "deck.service", json!({ "index": 0, "op": "stop", "confirm": true })).unwrap();
    assert_eq!(r.fake.said().last().unwrap(), "run sc.exe stop Spooler");
    // restart: stop, poll, start
    r.fake.reply("run sc.exe query", "STATE : 1  STOPPED", 0);
    r.act(&w, "deck.service", json!({ "index": 0, "op": "restart" })).unwrap();
    r.act(&w, "deck.service", json!({ "index": 0, "op": "restart", "confirm": true })).unwrap();
    let said = r.fake.said();
    assert_eq!(&said[said.len() - 3..], ["run sc.exe stop Spooler", "run sc.exe query Spooler", "run sc.exe start Spooler"]);
    // stopping is off by default
    let ro = widget("services", json!({ "items": ["Spool | Spooler"] }));
    assert!(r.act(&ro, "deck.service", json!({ "index": 0, "op": "stop", "confirm": true })).is_err());
    // access denied becomes a helpful error
    r.fake.reply("run sc.exe start", "[SC] StartService FAILED 5:\nAccess is denied.", 5);
    r.tick(6000);
    let e = r.act(&w, "deck.service", json!({ "index": 0, "op": "start" })).unwrap_err().to_string();
    assert!(e.contains("administrator"), "{e}");
}

#[test]
fn services_feed_reads_states() {
    let r = rig();
    r.fake.reply("run sc.exe query Spooler", "        STATE              : 4  RUNNING", 0);
    let v = r.deck.services_feed("Print | Spooler,Bad | /x,Other | Nope").unwrap();
    let s = v["services"].as_array().unwrap();
    assert_eq!(s.len(), 2);
    assert_eq!(s[0]["state"], "running");
}

#[test]
fn jobs_report_ok_fail_and_overlap() {
    let r = rig();
    let w = widget("script-pad", json!({ "items": ["Date | ps:Get-Date", "Boom | run:boom.exe"] }));
    r.fake.reply(if cfg!(windows) { "run powershell.exe" } else { "run sh" }, "2030-01-01", 0);
    r.fake.reply("run boom.exe", "it broke", 3);
    r.act(&w, "deck.run", json!({ "index": 0 })).unwrap();
    r.act(&w, "deck.run", json!({ "index": 1 })).unwrap();
    r.tick(2500);
    let v = r.deck.jobs_feed(r.clock.now_ms());
    assert_eq!(v["jobs"]["w1:0"]["state"], "ok");
    assert_eq!(v["jobs"]["w1:0"]["tail"], "2030-01-01");
    assert_eq!(v["jobs"]["w1:1"]["state"], "fail");
    assert_eq!(v["jobs"]["w1:1"]["code"], 3);
    assert_eq!(v["jobs"]["w1:1"]["since_ms"], 2500);
    // a running job cannot be started twice
    r.deck.set_job("w1:0", "running", None, "", 1);
    assert!(r.act(&w, "deck.run", json!({ "index": 0 })).is_err());
}

#[test]
fn task_runner_uses_its_folder() {
    let r = rig();
    let dir = r._dir.path().to_str().unwrap().to_string();
    let w = widget("task-runner", json!({ "items": [format!("Test | run:cargo test | {dir}")] }));
    r.act(&w, "deck.run", json!({ "index": 0 })).unwrap();
    assert_eq!(r.fake.said(), [format!("run cargo test @{dir}")]);
}

#[test]
fn dev_servers_start_stop_with_confirmation() {
    let r = rig();
    let w = widget("dev-servers", json!({ "items": ["Web | run:npm run dev | C:/proj"] }));
    r.act(&w, "deck.run", json!({ "index": 0 })).unwrap();
    assert!(r.act(&w, "deck.run", json!({ "index": 0 })).is_err(), "already running");
    assert_eq!(r.deck.jobs_feed(1)["jobs"]["w1:0"]["state"], "running");
    assert_eq!(r.act(&w, "deck.stop", json!({ "index": 0 })).unwrap()["armed"], true);
    assert!(!r.fake.said().contains(&"server-stop".to_string()));
    r.act(&w, "deck.stop", json!({ "index": 0, "confirm": true })).unwrap();
    assert!(r.fake.said().contains(&"server-stop".to_string()));
    let v = r.deck.jobs_feed(2);
    assert_eq!(v["jobs"]["w1:0"]["state"], "stopped");
    assert_eq!(v["jobs"]["w1:0"]["tail"], "listening on 3000");
}

#[test]
fn macro_chain_and_snippets() {
    let r = rig();
    let w = widget("macro-pad", json!({ "items": ["Go | keys:ctrl+s ;; wait:100 ;; type:hi ;; run:calc.exe", "Bad | keys:ctrl+nope"] }));
    r.act(&w, "deck.run", json!({ "index": 0 })).unwrap();
    assert_eq!(r.fake.said(), ["keys ctrl+s", "type hi", "spawn calc.exe "]);
    assert_eq!(r.deck.jobs_feed(0)["jobs"]["w1:0"]["state"], "ok");
    assert!(r.act(&w, "deck.run", json!({ "index": 1 })).is_err());
    let s = widget("snippets", json!({ "items": ["Mail | ✉ | me@x.org\\nthanks", "Long |  | ".to_string() + &"a".repeat(600)] }));
    r.act(&s, "deck.run", json!({ "index": 0 })).unwrap();
    assert_eq!(r.fake.said().last().unwrap(), "type me@x.org\nthanks");
    assert!(r.act(&s, "deck.run", json!({ "index": 1 })).is_err());
}

#[test]
fn osc_goes_only_to_the_configured_target() {
    let r = rig();
    let w = widget("osc-pad", json!({ "host": "10.0.0.5", "port": 8000, "items": ["Go | /cue/1/go 1"] }));
    r.act(&w, "deck.run", json!({ "index": 0, "host": "8.8.8.8", "port": 1 })).unwrap();
    assert_eq!(r.fake.said(), ["udp 10.0.0.5:8000 20"]);
    let none = widget("osc-pad", json!({ "items": ["Go | /x"] }));
    let empty = widget("osc-pad", json!({ "host": "", "items": ["Go | /x"] }));
    assert!(r.act(&empty, "deck.run", json!({ "index": 0 })).is_err());
    let _ = none;
}

#[test]
fn osc_really_arrives_over_loopback() {
    let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
    rx.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
    let port = rx.local_addr().unwrap().port();
    let data = osc_encode("/ping", &[OscArg::Int(7)]);
    sys::RealSys.udp("127.0.0.1", port, &data).unwrap();
    let mut buf = [0u8; 64];
    let n = rx.recv(&mut buf).unwrap();
    assert_eq!(&buf[..n], &data[..]);
}

#[test]
fn midi_needs_a_device_and_sends_note_off() {
    let r = rig();
    let w = widget("midi-pad", json!({ "device": "loopMIDI", "channel": 2, "items": ["C | note:60 | 🎹", "Vol | cc:7:90"] }));
    r.act(&w, "deck.run", json!({ "index": 0 })).unwrap();
    r.act(&w, "deck.run", json!({ "index": 1 })).unwrap();
    assert_eq!(r.fake.said(), ["midi loopMIDI [145, 60, 100]", "midi loopMIDI [129, 60, 0]", "midi loopMIDI [177, 7, 90]"]);
    let none = widget("midi-pad", json!({ "items": ["C | note:60"] }));
    assert!(r.act(&none, "deck.run", json!({ "index": 0 })).is_err());
}

#[test]
fn plans_are_checked_against_the_system_list() {
    let r = rig();
    let list = "Power Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced) *\nPower Scheme GUID: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (High performance)\n";
    r.fake.reply("run powercfg.exe /list", list, 0);
    let w = widget("power-plans", json!({}));
    r.act(&w, "deck.plan", json!({ "guid": "8C5E7FDA-E8BF-4A96-9A85-A6E23A8C635C" })).unwrap();
    assert_eq!(r.fake.said().last().unwrap(), "run powercfg.exe /setactive 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c");
    assert!(r.act(&w, "deck.plan", json!({ "guid": "00000000-0000-0000-0000-000000000000" })).is_err());
    assert!(r.act(&w, "deck.plan", json!({ "guid": "x; calc" })).is_err());
    let only = widget("power-plans", json!({ "plans": ["Balanced"] }));
    assert!(r.act(&only, "deck.plan", json!({ "guid": "8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c" })).is_err());
}

#[test]
fn desktops_goto_presses_the_difference() {
    let r = rig();
    let ids = "aa".repeat(16) + &"bb".repeat(16) + &"cc".repeat(16);
    r.fake.reply("run reg.exe query HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\VirtualDesktops", &format!("    VirtualDesktopIDs    REG_BINARY    {ids}"), 0);
    r.fake.reply("run reg.exe query HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\SessionInfo", &format!("    CurrentVirtualDesktop    REG_BINARY    {}", "bb".repeat(16)), 0);
    let w = widget("desktops", json!({ "count": 3 }));
    r.act(&w, "deck.desktop", json!({ "op": "goto", "index": 2 })).unwrap();
    assert_eq!(r.fake.said().last().unwrap(), "keys ctrl+win+right");
    r.act(&w, "deck.desktop", json!({ "op": "prev" })).unwrap();
    assert_eq!(r.fake.said().last().unwrap(), "keys ctrl+win+left");
    assert!(r.act(&w, "deck.desktop", json!({ "op": "goto", "index": 7 })).is_err());
    let f = DeckFeed { deck: r.deck.clone(), name: "deck-desktops", secs: 2 };
    let v = f.sample(&r.ctx, None).unwrap();
    assert_eq!((v["current"].as_u64(), v["total"].as_u64()), (Some(1), Some(3)));
}

#[test]
fn system_keys_and_displays_and_layouts() {
    let r = rig();
    let w = widget("system-keys", json!({ "showDisplayOff": false }));
    r.act(&w, "deck.system", json!({ "op": "lock" })).unwrap();
    assert!(r.act(&w, "deck.system", json!({ "op": "display-off" })).is_err());
    assert_eq!(r.fake.said(), ["lock"]);
    let d = widget("display-profiles", json!({ "items": ["Ext | display:extend", "Bad | display:evil"] }));
    r.act(&d, "deck.run", json!({ "index": 0 })).unwrap();
    assert_eq!(r.fake.said().last().unwrap(), "spawn DisplaySwitch.exe /extend");
    assert!(r.act(&d, "deck.run", json!({ "index": 1 })).is_err());
    let l = widget("window-layouts", json!({ "items": ["L | Code.exe:0,0,800,600"] }));
    r.act(&l, "deck.run", json!({ "index": 0 })).unwrap();
    assert!(r.fake.said().last().unwrap().contains("MoveWindow($p.MainWindowHandle,0,0,800,600"));
}

#[test]
fn project_launcher_checks_the_path() {
    let r = rig();
    let dir = r._dir.path().to_str().unwrap().to_string();
    let w = widget("project-launcher", json!({ "opener": "code", "items": [format!("P | {dir}"), "Gone | C:/definitely/not/here/zz"] }));
    r.act(&w, "deck.run", json!({ "index": 0 })).unwrap();
    assert_eq!(r.fake.said(), [format!("spawn code {dir}")]);
    assert!(r.act(&w, "deck.run", json!({ "index": 1 })).is_err());
}

#[test]
fn workflow_needs_valid_lines_secret_and_confirmation() {
    let r = rig();
    let w = widget("workflow-runner", json!({ "items": ["CI | o/r | ci.yml | main", "Bad | ../x | ci.yml"] }));
    assert!(r.act(&w, "deck.run", json!({ "index": 1 })).is_err());
    let e = r.act(&w, "deck.run", json!({ "index": 0 })).unwrap_err().to_string();
    assert!(e.contains("github_token"), "no token yet: {e}");
}

#[test]
fn registration_and_catalogue_agree() {
    let mut reg = Registry::new();
    register(&mut reg);
    // `deck.wol` (the power-controls Wake-on-LAN lines) lives with the host feeds
    crate::providers::host_feeds::register(&mut reg);
    for kind in [
        "app-dock", "hotkeys", "macro-pad", "snippets", "script-pad", "task-runner", "dev-servers", "project-launcher", "display-profiles", "window-layouts", "midi-pad", "osc-pad", "workflow-runner", "services", "desktops",
        "power-plans", "system-keys", "power-controls",
    ] {
        let def = rustbox_protocol::widget_def(kind).unwrap_or_else(|| panic!("{kind}"));
        assert_eq!(def.category, "Control Deck");
        for a in &def.actions {
            assert!(reg.action_handler(a).is_some(), "{kind}: {a}");
        }
        for f in &def.feeds {
            assert!(reg.provider(f.split(':').next().unwrap()).is_some(), "{kind}: {f}");
        }
    }
}

#[test]
fn unsupported_systems_answer_unsupported() {
    struct No;
    impl Sys for No {
        fn supported(&self) -> bool {
            false
        }
        fn run(&self, _: &str, _: &[String], _: Option<&str>, _: Duration, _: usize) -> Result<(String, Option<i32>)> {
            unreachable!()
        }
        fn spawn(&self, _: &str, _: &[String]) -> Result<()> {
            unreachable!()
        }
        fn start_server(&self, _: &str, _: &[String], _: Option<&str>) -> Result<Box<dyn Server>> {
            unreachable!()
        }
        fn keys(&self, _: &str) -> Result<()> {
            unreachable!()
        }
        fn type_text(&self, _: &str) -> Result<()> {
            unreachable!()
        }
        fn udp(&self, _: &str, _: u16, _: &[u8]) -> Result<()> {
            unreachable!()
        }
        fn midi(&self, _: &str, _: &[u8]) -> Result<()> {
            unreachable!()
        }
        fn lock(&self) -> Result<()> {
            unreachable!()
        }
        fn display_off(&self) -> Result<()> {
            unreachable!()
        }
    }
    let mut r = rig();
    r.deck = Deck::new(Arc::new(No), true);
    let w = widget("power-controls", json!({ "enabled": true }));
    assert!(r.act(&w, "deck.power", json!({ "op": "shutdown", "confirm": true })).is_err());
    let f = DeckFeed { deck: r.deck.clone(), name: "deck-jobs", secs: 1 };
    assert_eq!(f.sample(&r.ctx, None).unwrap()["supported"], false);
}
