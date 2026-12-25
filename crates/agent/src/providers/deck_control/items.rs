//! Pure parsing of the widget option lines (no I/O): items, commands, macro steps, OSC and MIDI
//! messages, window rules. Anything that does not parse is refused, never guessed.

use anyhow::{anyhow, bail, Result};

use crate::providers::media_input::exec::{parse_spec, split_args, Spec};
use crate::providers::media_input::keys::Combo;

pub const MAX_ITEMS: usize = 24;
pub const MAX_STEPS: usize = 16;
pub const MAX_WAIT_MS: u64 = 5000;
pub const MAX_TOTAL_WAIT_MS: u64 = 15_000;
pub const MAX_SNIPPET: usize = 500;

/// One configured line, split at `|` into at most `n` trimmed fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    pub parts: Vec<String>,
}

impl Item {
    pub fn part(&self, i: usize) -> &str {
        self.parts.get(i).map(String::as_str).unwrap_or("")
    }
}

/// Fields per line and the field that must not be empty, by widget type.
fn shape(kind: &str) -> (usize, usize) {
    match kind {
        "snippets" => (3, 2),
        "workflow-runner" => (4, 1),
        _ => (3, 1),
    }
}

/// The valid items of a `items` option. The index into this list is what the phone sends. The
/// phone's `deck_control::model::parse_items` follows the same rule.
pub fn parse_items(kind: &str, lines: &[String]) -> Vec<Item> {
    let (n, need) = shape(kind);
    lines
        .iter()
        .filter_map(|l| {
            let parts: Vec<String> = l.splitn(n, '|').map(|p| p.trim().to_string()).collect();
            if parts.get(need).is_none_or(|p| p.is_empty()) {
                return None;
            }
            Some(Item { label: parts[0].clone(), parts: parts[1..].to_vec() })
        })
        .take(MAX_ITEMS)
        .collect()
}

/// A program to start without waiting.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Launch {
    pub program: String,
    pub args: Vec<String>,
}

pub fn open_launch(target: &str) -> Launch {
    let program = if cfg!(windows) {
        "explorer.exe"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    Launch { program: program.into(), args: vec![target.into()] }
}

/// `run:prog args`, `open:target` or a bare `prog args`.
pub fn parse_launch(s: &str) -> Result<Launch> {
    let s = s.trim();
    let is_prefixed = |p: &str| s.get(..p.len()).is_some_and(|h| h.eq_ignore_ascii_case(p));
    let s = if is_prefixed("run:") || is_prefixed("open:") { s.to_string() } else { format!("run:{s}") };
    match parse_spec(&s)? {
        Spec::Run { program, args } => Ok(Launch { program, args }),
        Spec::Open(t) => Ok(open_launch(&t)),
        _ => bail!("only programs and links can be launched here"),
    }
}

/// A command that is waited for (script-pad, task-runner, dev-servers).
pub fn parse_command(s: &str) -> Result<Launch> {
    let s = s.trim();
    let (kind, rest) = match s.split_once(':') {
        Some((k, r)) if matches!(k.trim().to_ascii_lowercase().as_str(), "ps" | "run") => (k.trim().to_ascii_lowercase(), r.trim()),
        _ => ("ps".to_string(), s),
    };
    if rest.is_empty() {
        bail!("empty command");
    }
    if kind == "run" {
        let mut parts = split_args(rest)?;
        if parts.is_empty() {
            bail!("empty program");
        }
        let program = parts.remove(0);
        return Ok(Launch { program, args: parts });
    }
    Ok(shell(rest))
}

pub fn shell(script: &str) -> Launch {
    if cfg!(windows) {
        Launch {
            program: "powershell.exe".into(),
            args: ["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &crate::providers::media_input::exec::utf8_script(script)].map(String::from).to_vec(),
        }
    } else {
        Launch { program: "sh".into(), args: vec!["-c".into(), script.into()] }
    }
}

// ---------------------------------------------------------------- macros

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    Keys(String),
    Wait(u64),
    Type(String),
    Launch(Launch),
}

pub fn parse_macro(s: &str) -> Result<Vec<Step>> {
    let mut steps = Vec::new();
    let mut wait = 0;
    for raw in s.split(";;").map(str::trim).filter(|p| !p.is_empty()) {
        let (kind, rest) = raw.split_once(':').ok_or_else(|| anyhow!("step '{raw}' needs keys:, type:, wait:, run: or open:"))?;
        let rest = rest.trim_start();
        let step = match kind.trim().to_ascii_lowercase().as_str() {
            "keys" => {
                Combo::parse(rest)?;
                Step::Keys(rest.trim().to_string())
            }
            "wait" => {
                let ms: u64 = rest.trim().parse().map_err(|_| anyhow!("wait needs milliseconds"))?;
                if ms > MAX_WAIT_MS {
                    bail!("one wait is at most {MAX_WAIT_MS} ms");
                }
                wait += ms;
                Step::Wait(ms)
            }
            "type" => {
                if rest.is_empty() || rest.chars().count() > MAX_SNIPPET {
                    bail!("type: needs 1 to {MAX_SNIPPET} characters");
                }
                Step::Type(unescape(rest))
            }
            "run" | "open" => Step::Launch(parse_launch(&format!("{}:{rest}", kind.trim()))?),
            other => bail!("unknown step '{other}'"),
        };
        steps.push(step);
    }
    if steps.is_empty() {
        bail!("the macro has no steps");
    }
    if steps.len() > MAX_STEPS {
        bail!("a macro has at most {MAX_STEPS} steps");
    }
    if wait > MAX_TOTAL_WAIT_MS {
        bail!("a macro waits at most {} s in total", MAX_TOTAL_WAIT_MS / 1000);
    }
    Ok(steps)
}

/// `\n` becomes a line break, `\\` a backslash; text is capped by the caller.
pub fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match it.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some('\\') => out.push('\\'),
            Some(o) => {
                out.push('\\');
                out.push(o);
            }
            None => out.push('\\'),
        }
    }
    out
}

pub fn parse_snippet(text: &str) -> Result<String> {
    let t = unescape(text);
    if t.is_empty() || t.chars().count() > MAX_SNIPPET {
        bail!("a snippet has 1 to {MAX_SNIPPET} characters");
    }
    Ok(t)
}

// ---------------------------------------------------------------- display profiles

pub fn parse_display(s: &str) -> Result<Launch> {
    let s = s.trim();
    if let Some(mode) = s.strip_prefix("display:") {
        let flag = match mode.trim().to_ascii_lowercase().as_str() {
            "extend" => "/extend",
            "clone" | "duplicate" => "/clone",
            "internal" | "pc" => "/internal",
            "external" | "second" => "/external",
            other => bail!("unknown display mode '{other}'"),
        };
        return Ok(Launch { program: "DisplaySwitch.exe".into(), args: vec![flag.into()] });
    }
    parse_launch(s)
}

// ---------------------------------------------------------------- window layouts

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Place {
    Rect(i32, i32, i32, i32),
    Max,
    Min,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    /// Process name without `.exe`.
    pub process: String,
    pub place: Place,
}

pub fn parse_rules(s: &str) -> Result<Vec<Rule>> {
    let mut out = Vec::new();
    for raw in s.split(";;").map(str::trim).filter(|p| !p.is_empty()) {
        let (exe, rest) = raw.rsplit_once(':').ok_or_else(|| anyhow!("rule '{raw}' needs program.exe:x,y,w,h"))?;
        let process = exe.trim().trim_end_matches(".exe").trim_end_matches(".EXE").to_string();
        if process.is_empty() || process.len() > 64 || !process.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')) {
            bail!("'{exe}' is not a plain program name");
        }
        let rest = rest.trim().to_ascii_lowercase();
        let place = match rest.as_str() {
            "max" => Place::Max,
            "min" => Place::Min,
            r => {
                let n: Vec<i32> = r.split(',').map(|v| v.trim().parse::<i32>()).collect::<Result<_, _>>().map_err(|_| anyhow!("numbers expected in '{r}'"))?;
                let [x, y, w, h] = n[..] else { bail!("a rectangle is x,y,width,height") };
                if !(-20000..=20000).contains(&x) || !(-20000..=20000).contains(&y) || !(50..=20000).contains(&w) || !(50..=20000).contains(&h) {
                    bail!("rectangle out of range");
                }
                Place::Rect(x, y, w, h)
            }
        };
        out.push(Rule { process, place });
    }
    if out.is_empty() || out.len() > 12 {
        bail!("a layout has 1 to 12 rules");
    }
    Ok(out)
}

/// A PowerShell script that places the windows; only validated names and numbers are inserted.
pub fn layout_script(rules: &[Rule]) -> String {
    let mut s = String::from(
        "Add-Type -Namespace RB -Name W -MemberDefinition '[DllImport(\"user32.dll\")] public static extern bool MoveWindow(IntPtr h,int x,int y,int w,int ht,bool r); [DllImport(\"user32.dll\")] public static extern bool ShowWindow(IntPtr h,int c);'\n",
    );
    for r in rules {
        let act = match &r.place {
            Place::Max => "[RB.W]::ShowWindow($p.MainWindowHandle,3)|Out-Null".to_string(),
            Place::Min => "[RB.W]::ShowWindow($p.MainWindowHandle,6)|Out-Null".to_string(),
            Place::Rect(x, y, w, h) => format!("[RB.W]::ShowWindow($p.MainWindowHandle,9)|Out-Null; [RB.W]::MoveWindow($p.MainWindowHandle,{x},{y},{w},{h},$true)|Out-Null"),
        };
        s.push_str(&format!(
            "foreach($p in Get-Process -Name '{}' -ErrorAction SilentlyContinue){{ if($p.MainWindowHandle -ne 0){{ {act} }} }}\n",
            r.process
        ));
    }
    s
}

// ---------------------------------------------------------------- MIDI

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Midi {
    pub on: Vec<u8>,
    /// Sent after the hold time (notes only).
    pub off: Option<Vec<u8>>,
}

pub fn parse_midi(spec: &str, channel: u8) -> Result<Midi> {
    let ch = channel.clamp(1, 16) - 1;
    let n: Vec<&str> = spec.trim().split(':').map(str::trim).collect();
    let num = |i: usize, max: u8, default: Option<u8>| -> Result<u8> {
        match n.get(i) {
            Some(v) => {
                let v: u8 = v.parse().map_err(|_| anyhow!("'{v}' is not a number"))?;
                if v > max {
                    bail!("{v} is above {max}");
                }
                Ok(v)
            }
            None => default.ok_or_else(|| anyhow!("'{spec}' is incomplete")),
        }
    };
    let kind = n[0].to_ascii_lowercase();
    match kind.as_str() {
        "note" => {
            let note = num(1, 127, None)?;
            let vel = num(2, 127, Some(100))?;
            Ok(Midi { on: vec![0x90 | ch, note, vel], off: Some(vec![0x80 | ch, note, 0]) })
        }
        "cc" => Ok(Midi { on: vec![0xB0 | ch, num(1, 127, None)?, num(2, 127, None)?], off: None }),
        "pc" => Ok(Midi { on: vec![0xC0 | ch, num(1, 127, None)?], off: None }),
        other => bail!("unknown MIDI message '{other}'"),
    }
}

// ---------------------------------------------------------------- OSC

#[derive(Debug, Clone, PartialEq)]
pub enum OscArg {
    Int(i32),
    Float(f32),
    Str(String),
    Bool(bool),
}

fn pad4(buf: &mut Vec<u8>) {
    buf.push(0);
    while !buf.len().is_multiple_of(4) {
        buf.push(0);
    }
}

/// OSC 1.0 message bytes for `/address` and its arguments.
pub fn osc_encode(address: &str, args: &[OscArg]) -> Vec<u8> {
    let mut b = address.as_bytes().to_vec();
    pad4(&mut b);
    let mut tags = String::from(",");
    for a in args {
        tags.push(match a {
            OscArg::Int(_) => 'i',
            OscArg::Float(_) => 'f',
            OscArg::Str(_) => 's',
            OscArg::Bool(true) => 'T',
            OscArg::Bool(false) => 'F',
        });
    }
    b.extend_from_slice(tags.as_bytes());
    pad4(&mut b);
    for a in args {
        match a {
            OscArg::Int(i) => b.extend_from_slice(&i.to_be_bytes()),
            OscArg::Float(f) => b.extend_from_slice(&f.to_be_bytes()),
            OscArg::Str(s) => {
                b.extend_from_slice(s.as_bytes());
                pad4(&mut b);
            }
            OscArg::Bool(_) => {}
        }
    }
    b
}

pub fn parse_osc(s: &str) -> Result<(String, Vec<OscArg>)> {
    let parts = split_args(s.trim())?;
    let address = parts.first().ok_or_else(|| anyhow!("empty OSC message"))?.clone();
    if !address.starts_with('/') || address.len() > 200 || address.chars().any(|c| c.is_control() || c == '\0') {
        bail!("an OSC address starts with / ");
    }
    if parts.len() > 17 {
        bail!("at most 16 OSC arguments");
    }
    let args = parts[1..]
        .iter()
        .map(|a| {
            Ok(match a.as_str() {
                "true" => OscArg::Bool(true),
                "false" => OscArg::Bool(false),
                v if v.starts_with("s:") => OscArg::Str(v[2..].to_string()),
                v => match v.parse::<i32>() {
                    Ok(i) => OscArg::Int(i),
                    Err(_) => OscArg::Float(v.parse::<f32>().map_err(|_| anyhow!("'{v}' is not a number (use s:text for text)"))?),
                },
            })
        })
        .collect::<Result<Vec<_>>>()?;
    Ok((address, args))
}

// ---------------------------------------------------------------- services, plans, desktops

pub fn valid_service_name(n: &str) -> bool {
    let mut c = n.chars();
    c.next().is_some_and(|f| f.is_ascii_alphanumeric() || f == '_')
        && n.len() <= 80
        && n.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '$' | '-' | ' '))
}

/// `STATE : 4  RUNNING` out of `sc query`.
pub fn parse_sc_state(out: &str) -> &'static str {
    for l in out.lines() {
        let l = l.trim();
        if l.starts_with("STATE") {
            for (k, v) in [
                ("START_PENDING", "starting"),
                ("STOP_PENDING", "stopping"),
                ("RUNNING", "running"),
                ("STOPPED", "stopped"),
                ("PAUSED", "paused"),
                ("PAUSE_PENDING", "paused"),
                ("CONTINUE_PENDING", "starting"),
            ] {
                if l.contains(k) {
                    return v;
                }
            }
        }
    }
    if out.contains("1060") {
        return "missing";
    }
    "unknown"
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Plan {
    pub guid: String,
    pub name: String,
    pub active: bool,
}

/// `Power Scheme GUID: 381b4222-...  (Balanced) *`
pub fn parse_plans(out: &str) -> Vec<Plan> {
    out.lines()
        .filter_map(|l| {
            let rest = l.trim().split_once("GUID:")?.1.trim();
            let (guid, tail) = rest.split_once(char::is_whitespace)?;
            if guid.len() != 36 || !guid.chars().all(|c| c.is_ascii_hexdigit() || c == '-') {
                return None;
            }
            let name = tail.split_once('(')?.1.rsplit_once(')')?.0.trim().to_string();
            Some(Plan { guid: guid.to_lowercase(), name, active: tail.trim_end().ends_with('*') })
        })
        .collect()
}

/// Hex of a `REG_BINARY` value out of `reg query` output.
pub fn reg_binary(out: &str, value: &str) -> Option<String> {
    out.lines().find_map(|l| {
        let l = l.trim();
        let rest = l.strip_prefix(value)?;
        let hex = rest.split_whitespace().nth(1)?;
        hex.chars().all(|c| c.is_ascii_hexdigit()).then(|| hex.to_lowercase())
    })
}

/// (index of the current desktop, number of desktops) from the two registry values.
pub fn desktop_position(ids_hex: &str, current_hex: &str) -> Option<(usize, usize)> {
    if !ids_hex.len().is_multiple_of(32) || current_hex.len() != 32 || ids_hex.is_empty() {
        return None;
    }
    let ids: Vec<&str> = (0..ids_hex.len()).step_by(32).map(|i| &ids_hex[i..i + 32]).collect();
    let cur = ids.iter().position(|i| *i == current_hex)?;
    Some((cur, ids.len()))
}

pub fn valid_repo(s: &str) -> bool {
    let ok = |p: &str| !p.is_empty() && p.len() <= 100 && !p.chars().all(|c| c == '.') && p.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'));
    s.split_once('/').is_some_and(|(o, r)| ok(o) && ok(r) && !r.contains('/'))
}

pub fn valid_workflow(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 100
        && (s.chars().all(|c| c.is_ascii_digit()) || ((s.ends_with(".yml") || s.ends_with(".yaml")) && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-'))))
}

pub fn valid_ref(s: &str) -> bool {
    !s.is_empty() && s.len() <= 100 && !s.contains("..") && s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-' | '/'))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn items_follow_the_per_widget_shape() {
        let it = parse_items("app-dock", &l(&["A | calc.exe | 🧮", "", "bad", "B |", "C | x"]));
        assert_eq!(it.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(), ["A", "C"]);
        // snippet text keeps its pipes and may follow an empty icon
        let s = parse_items("snippets", &l(&["Mail | ✉ | a|b", "Plain |  | hi", "NoText | x"]));
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].part(1), "a|b");
        let w = parse_items("workflow-runner", &l(&["CI | o/r | ci.yml | main"]));
        assert_eq!(w[0].part(1), "ci.yml");
        assert_eq!(parse_items("app-dock", &vec!["a | b".to_string(); 40]).len(), MAX_ITEMS);
    }

    #[test]
    fn launch_and_command_specs() {
        assert_eq!(parse_launch("calc.exe").unwrap(), Launch { program: "calc.exe".into(), args: vec![] });
        assert_eq!(parse_launch("run:code \"a b\" -n").unwrap().args, ["a b", "-n"]);
        assert!(parse_launch("open:C:/not/here/zzz").is_err());
        assert!(parse_launch("open:https://example.com").is_ok());
        // on Windows the script starts with a switch to UTF-8 output
        assert!(parse_command("ps:Get-Date").unwrap().args.iter().any(|a| a.ends_with("Get-Date")));
        assert_eq!(parse_command("run:cargo test").unwrap().program, "cargo");
        assert!(parse_command("ps: ").is_err());
    }

    #[test]
    fn macros() {
        let m = parse_macro("keys:ctrl+c ;; wait:200 ;; type:hi\\nthere ;; run:calc.exe").unwrap();
        assert_eq!(m.len(), 4);
        assert_eq!(m[2], Step::Type("hi\nthere".into()));
        for bad in ["", "wait:6000", "keys:", "nope:1", "keys:ctrl+nope", "wait:5000 ;; wait:5000 ;; wait:5000 ;; wait:1"] {
            assert!(parse_macro(bad).is_err(), "{bad}");
        }
        assert!(parse_macro(&vec!["wait:1"; 17].join(";;")).is_err());
    }

    #[test]
    fn rules_and_script() {
        let r = parse_rules("Code.exe:0,0,960,1040 ;; chrome:max").unwrap();
        assert_eq!(r[0], Rule { process: "Code".into(), place: Place::Rect(0, 0, 960, 1040) });
        assert_eq!(r[1].place, Place::Max);
        for bad in ["", "a b:max", "x';calc;':max", "x.exe:1,2,3", "x.exe:0,0,5,5", "x.exe:a,b,c,d"] {
            assert!(parse_rules(bad).is_err(), "{bad}");
        }
        let s = layout_script(&r);
        assert!(s.contains("Get-Process -Name 'Code'") && s.contains("MoveWindow($p.MainWindowHandle,0,0,960,1040"));
    }

    #[test]
    fn midi_messages() {
        let m = parse_midi("note:60", 1).unwrap();
        assert_eq!(m.on, [0x90, 60, 100]);
        assert_eq!(m.off.unwrap(), [0x80, 60, 0]);
        assert_eq!(parse_midi("cc:7:127", 3).unwrap().on, [0xB2, 7, 127]);
        assert_eq!(parse_midi("pc:5", 16).unwrap().on, [0xCF, 5]);
        for bad in ["note:128", "cc:7", "pc:", "x:1", "note:a"] {
            assert!(parse_midi(bad, 1).is_err(), "{bad}");
        }
    }

    #[test]
    fn osc_bytes_match_the_spec() {
        // the example of the OSC 1.0 spec: "/oscillator/4/frequency" ,f 440.0
        let b = osc_encode("/a", &[OscArg::Int(1), OscArg::Float(0.5), OscArg::Str("hi".into()), OscArg::Bool(true)]);
        assert_eq!(&b[..4], b"/a\0\0");
        assert_eq!(&b[4..12], b",ifsT\0\0\0");
        assert_eq!(&b[12..16], &1i32.to_be_bytes());
        assert_eq!(&b[16..20], &0.5f32.to_be_bytes());
        assert_eq!(&b[20..24], b"hi\0\0");
        assert_eq!(b.len(), 24);
        let (a, args) = parse_osc("/cue/1 3 0.5 true s:\"hi there\"").unwrap();
        assert_eq!(a, "/cue/1");
        assert_eq!(args[0], OscArg::Int(3));
        assert_eq!(args[1], OscArg::Float(0.5));
        assert_eq!(args[3], OscArg::Str("hi there".into()));
        assert!(parse_osc("cue").is_err() && parse_osc("/x nope").is_err());
    }

    #[test]
    fn system_outputs() {
        assert_eq!(parse_sc_state("SERVICE_NAME: x\n        STATE              : 4  RUNNING \n"), "running");
        assert_eq!(parse_sc_state("        STATE              : 1  STOPPED"), "stopped");
        assert_eq!(parse_sc_state("[SC] EnumQueryServicesStatus:OpenService FAILED 1060:"), "missing");
        let p = parse_plans("Existing Power Schemes (* Active)\n-----\nPower Scheme GUID: 381b4222-f694-41f0-9685-ff5bb260df2e  (Balanced) *\nPower Scheme GUID: 8c5e7fda-e8bf-4a96-9a85-a6e23a8c635c  (High performance)\n");
        assert_eq!(p.len(), 2);
        assert!(p[0].active && !p[1].active && p[1].name == "High performance");
        let ids = "aa".repeat(16) + &"bb".repeat(16);
        assert_eq!(desktop_position(&ids, &"bb".repeat(16)), Some((1, 2)));
        assert_eq!(desktop_position(&ids, &"cc".repeat(16)), None);
        let out = "\nHKEY_X\n    VirtualDesktopIDs    REG_BINARY    AABB\n";
        assert_eq!(reg_binary(out, "VirtualDesktopIDs").as_deref(), Some("aabb"));
        assert!(valid_service_name("Spooler") && !valid_service_name("/x") && !valid_service_name(""));
        assert!(valid_repo("o/r") && !valid_repo("o/r/x") && !valid_repo("../x"));
        assert!(valid_workflow("ci.yml") && valid_workflow("123") && !valid_workflow("a/b.yml"));
        assert!(valid_ref("feature/x") && !valid_ref("a..b"));
    }
}
