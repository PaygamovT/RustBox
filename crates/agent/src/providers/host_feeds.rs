//! Host feeds and the Wake-on-LAN action (wave 5, platform).
//!
//! | feed | interval | data |
//! |---|---|---|
//! | `ports` | 5 s | `{supported, ports: [{port, addr, public, pid, process}]}` TCP ports this computer listens on |
//! | `wsl-homes` | 10 s | `{supported, distros: [{name, state, default, homes: [{user, path}]}]}` (Windows only) |
//! | `session-state` | 2 s | `{supported, locked, mic, camera}` workstation lock and the microphone/camera privacy signals |
//!
//! Action `deck.wol` (widget `power-controls`, option `wol` = `label | MAC | broadcast`): sends one
//! magic packet to the broadcast address of the chosen line. The phone sends only the line's index;
//! the MAC and the address always come from the widget's own saved options, the address must be
//! IPv4 and local (private, link-local, loopback or the limited broadcast), and sends are 2 s apart.
//!
//! Everything read here is read-only; the parsers are pure functions with fixture tests.

use std::net::{Ipv4Addr, SocketAddr, SocketAddrV4, UdpSocket};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use super::computer_apps::onair;
use crate::hostos::{run, Cmd, Os};
use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};

// ---------------------------------------------------------------- listening ports

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Port {
    pub port: u16,
    pub addr: String,
    pub pid: Option<u32>,
    pub process: String,
}

fn split_addr(s: &str) -> Option<(String, u16)> {
    let (a, p) = s.rsplit_once(':')?;
    let port = p.parse().ok()?;
    Some((a.trim_matches(['[', ']']).to_string(), port))
}

/// `netstat -ano -p tcp` (Windows) lines in the LISTENING state.
pub fn parse_netstat(out: &str) -> Vec<Port> {
    out.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 5 || !f[0].eq_ignore_ascii_case("TCP") || !f[3].eq_ignore_ascii_case("LISTENING") {
                return None;
            }
            let (addr, port) = split_addr(f[1])?;
            Some(Port { port, addr, pid: f[4].parse().ok(), process: String::new() })
        })
        .collect()
}

/// `ss -H -tlnp` (Linux): `LISTEN 0 4096 0.0.0.0:22 0.0.0.0:* users:(("sshd",pid=800,fd=3))`.
pub fn parse_ss(out: &str) -> Vec<Port> {
    out.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 5 || f[0] != "LISTEN" {
                return None;
            }
            let (addr, port) = split_addr(f[3])?;
            let tail = f.get(5..).map(|r| r.join(" ")).unwrap_or_default();
            let process = tail.split_once("((\"").and_then(|(_, r)| r.split_once('"')).map(|(n, _)| n.to_string()).unwrap_or_default();
            let pid = tail.split_once("pid=").and_then(|(_, r)| r.split(|c: char| !c.is_ascii_digit()).next()).and_then(|p| p.parse().ok());
            Some(Port { port, addr, pid, process })
        })
        .collect()
}

/// `lsof -nP -iTCP -sTCP:LISTEN` (macOS).
pub fn parse_lsof(out: &str) -> Vec<Port> {
    out.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            if f.len() < 9 || !l.contains("(LISTEN)") {
                return None;
            }
            let name = f.iter().rev().find(|p| p.contains(':'))?;
            let (addr, port) = split_addr(name)?;
            Some(Port { port, addr: if addr == "*" { "0.0.0.0".into() } else { addr }, pid: f[1].parse().ok(), process: f[0].to_string() })
        })
        .collect()
}

pub fn is_public(addr: &str) -> bool {
    !(addr.starts_with("127.") || addr == "::1" || addr == "localhost")
}

/// One row per port (a port listening on IPv4 and IPv6 shows once; a public listener wins).
pub fn tidy(mut v: Vec<Port>) -> Vec<Port> {
    v.sort_by(|a, b| a.port.cmp(&b.port).then(is_public(&b.addr).cmp(&is_public(&a.addr))));
    v.dedup_by_key(|p| p.port);
    v.truncate(200);
    v
}

fn process_names(ports: &mut [Port]) {
    use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
    if ports.iter().all(|p| !p.process.is_empty() || p.pid.is_none()) {
        return;
    }
    let Ok(mut sys) = System::new() else { return };
    sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
    for p in ports.iter_mut().filter(|p| p.process.is_empty()) {
        if let Some(pid) = p.pid {
            if let Some(proc_) = sys.process(sysinfo::Pid::from_u32(pid)) {
                p.process = proc_.name().to_string_lossy().into_owned();
            }
        }
    }
}

pub fn listening(os: Os) -> Result<Vec<Port>> {
    let t = Duration::from_secs(6);
    let mut v = match os {
        Os::Windows => parse_netstat(&run(&Cmd::new("netstat.exe", &["-ano", "-p", "tcp"]), t)?),
        Os::Linux => parse_ss(&run(&Cmd::new("ss", &["-H", "-tlnp"]), t).map_err(|_| anyhow!("install the `ss` tool (iproute2) to list ports"))?),
        Os::Mac => parse_lsof(&run(&Cmd::new("lsof", &["-nP", "-iTCP", "-sTCP:LISTEN"]), t)?),
        Os::Other => bail!("not supported on this system"),
    };
    // IPv6 wildcard and IPv4 wildcard are the same listener to a person
    v = tidy(v);
    process_names(&mut v);
    Ok(v)
}

struct PortsFeed;
impl Provider for PortsFeed {
    fn name(&self) -> &'static str {
        "ports"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(5)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        let os = Os::current();
        if os == Os::Other {
            return Ok(json!({ "supported": false }));
        }
        let ports: Vec<Value> = listening(os)?
            .iter()
            .map(|p| json!({ "port": p.port, "addr": p.addr, "public": is_public(&p.addr), "pid": p.pid, "process": p.process }))
            .collect();
        Ok(json!({ "supported": true, "ports": ports }))
    }
}

// ---------------------------------------------------------------- WSL homes

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Distro {
    pub name: String,
    pub running: bool,
    pub default: bool,
}

/// `wsl.exe -l -v` output (UTF-16 read as lossy bytes: NULs and BOM are stripped first).
pub fn parse_wsl_list(raw: &str) -> Vec<Distro> {
    let clean: String = raw.chars().filter(|c| *c != '\0' && *c != '\u{feff}' && *c != '\u{fffd}').collect();
    clean
        .lines()
        .filter_map(|l| {
            let t = l.trim_end();
            let default = t.trim_start().starts_with('*');
            let f: Vec<&str> = t.trim_start().trim_start_matches('*').split_whitespace().collect();
            if f.len() < 3 || f[0].eq_ignore_ascii_case("NAME") {
                return None;
            }
            // NAME STATE VERSION: the name has no spaces in WSL
            let valid = f[0].chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'));
            valid.then(|| Distro { name: f[0].to_string(), running: f[1].eq_ignore_ascii_case("Running"), default })
        })
        .collect()
}

#[cfg(windows)]
fn wsl_homes(name: &str) -> Vec<Value> {
    // only for a distro that already runs: opening the share of a stopped one would start it
    let root = std::path::PathBuf::from(format!(r"\\wsl.localhost\{name}\home"));
    let Ok(rd) = std::fs::read_dir(&root) else { return Vec::new() };
    let mut v: Vec<String> = rd.flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
    v.sort();
    v.into_iter().take(20).map(|u| json!({ "user": u, "path": root.join(&u).to_string_lossy() })).collect()
}
#[cfg(not(windows))]
fn wsl_homes(_: &str) -> Vec<Value> {
    Vec::new()
}

struct WslFeed;
impl Provider for WslFeed {
    fn name(&self) -> &'static str {
        "wsl-homes"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(10)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        if !cfg!(windows) || !crate::hostos::has("wsl") {
            return Ok(json!({ "supported": false }));
        }
        let out = run(&Cmd::new("wsl.exe", &["-l", "-v"]), Duration::from_secs(6))?;
        let distros: Vec<Value> = parse_wsl_list(&out)
            .into_iter()
            .take(30)
            .map(|d| {
                let homes = if d.running { wsl_homes(&d.name) } else { Vec::new() };
                json!({ "name": d.name, "state": if d.running { "running" } else { "stopped" }, "default": d.default, "homes": homes })
            })
            .collect();
        Ok(json!({ "supported": true, "distros": distros }))
    }
}

// ---------------------------------------------------------------- session lock + privacy

/// `LockedHint=yes` of `loginctl show-session -p LockedHint`.
pub fn parse_locked_hint(out: &str) -> Option<bool> {
    let v = out.trim().strip_prefix("LockedHint=").unwrap_or(out.trim());
    match v {
        "yes" | "true" => Some(true),
        "no" | "false" => Some(false),
        _ => None,
    }
}

fn locked() -> Option<bool> {
    match Os::current() {
        Os::Windows => {
            // the lock screen is drawn by LogonUI.exe, which only runs while the workstation is locked
            use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System};
            let mut sys = System::new().ok()?;
            sys.refresh_processes_specifics(ProcessesToUpdate::All, true, ProcessRefreshKind::nothing());
            let has = sys.processes().values().any(|p| p.name().to_string_lossy().eq_ignore_ascii_case("LogonUI.exe"));
            Some(has)
        }
        Os::Linux => {
            let id = std::env::var("XDG_SESSION_ID").unwrap_or_else(|_| "auto".into());
            let out = run(&Cmd::new("loginctl", &["show-session", &id, "-p", "LockedHint"]), Duration::from_secs(3)).ok()?;
            parse_locked_hint(&out)
        }
        _ => None,
    }
}

struct SessionFeed;
impl Provider for SessionFeed {
    fn name(&self) -> &'static str {
        "session-state"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(2)
    }
    fn sample(&self, _: &ProviderCtx, _: Option<&str>) -> Result<Value> {
        let (mic, cam) = (onair::mic(), onair::camera());
        let lock = locked();
        Ok(json!({
            "supported": lock.is_some() || mic.supported || cam.supported,
            "locked": lock,
            "mic": { "supported": mic.supported, "active": mic.active, "apps": mic.apps },
            "camera": { "supported": cam.supported, "active": cam.active, "apps": cam.apps },
        }))
    }
}

// ---------------------------------------------------------------- Wake-on-LAN

/// `AA:BB:CC:DD:EE:FF`, `AA-BB-...` or `AABBCCDDEEFF`.
pub fn parse_mac(s: &str) -> Result<[u8; 6]> {
    let hex: String = s.trim().chars().filter(|c| !matches!(c, ':' | '-' | '.')).collect();
    if hex.len() != 12 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        bail!("'{s}' is not a MAC address (like AA:BB:CC:DD:EE:FF)");
    }
    let mut m = [0u8; 6];
    for (i, b) in m.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16)?;
    }
    if m == [0; 6] || m == [0xff; 6] {
        bail!("that MAC address cannot be woken");
    }
    Ok(m)
}

/// 6 x 0xFF, then the MAC 16 times.
pub fn magic_packet(mac: [u8; 6]) -> Vec<u8> {
    let mut p = vec![0xff; 6];
    for _ in 0..16 {
        p.extend_from_slice(&mac);
    }
    p
}

/// Broadcast target: local networks only, so a typo can never make the agent send to the internet.
pub fn parse_broadcast(s: &str) -> Result<Ipv4Addr> {
    let s = s.trim();
    if s.is_empty() {
        return Ok(Ipv4Addr::BROADCAST);
    }
    let ip: Ipv4Addr = s.parse().map_err(|_| anyhow!("'{s}' is not an IPv4 address"))?;
    if ip.is_private() || ip.is_loopback() || ip.is_link_local() || ip == Ipv4Addr::BROADCAST {
        Ok(ip)
    } else {
        bail!("the broadcast address must be on your local network")
    }
}

/// `label | MAC | broadcast` lines that have a MAC part, in the order the phone numbers them.
pub fn wol_lines(w: &Widget) -> Vec<(String, String, String)> {
    w.options
        .get("wol")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_str)
                .filter_map(|l| {
                    let p: Vec<&str> = l.split('|').map(str::trim).collect();
                    (p.len() >= 2 && !p[1].is_empty()).then(|| (p[0].to_string(), p[1].to_string(), p.get(2).unwrap_or(&"").to_string()))
                })
                .take(20)
                .collect()
        })
        .unwrap_or_default()
}

/// Sends the packet to `dest` port 9 (ports other than 9 are not offered).
pub fn send_magic(mac: [u8; 6], dest: Ipv4Addr, port: u16) -> Result<()> {
    let sock = UdpSocket::bind(("0.0.0.0", 0))?;
    sock.set_broadcast(true)?;
    sock.send_to(&magic_packet(mac), SocketAddr::V4(SocketAddrV4::new(dest, port)))?;
    Ok(())
}

static LAST_WOL: Mutex<Option<Instant>> = Mutex::new(None);

struct WolActions;
impl ActionHandler for WolActions {
    fn actions(&self) -> &'static [&'static str] {
        &["deck.wol"]
    }
    fn handle(&self, _: &ProviderCtx, w: &Widget, _: &str, args: &Value) -> Result<Value> {
        if w.kind != "power-controls" {
            bail!("Wake-on-LAN belongs to the power controls widget");
        }
        let i = args.get("index").and_then(Value::as_u64).ok_or_else(|| anyhow!("index missing"))? as usize;
        let lines = wol_lines(w);
        let (_, mac, bc) = lines.get(i).ok_or_else(|| anyhow!("no such Wake-on-LAN line"))?;
        let (mac, dest) = (parse_mac(mac)?, parse_broadcast(bc)?);
        {
            let mut last = LAST_WOL.lock().unwrap_or_else(|e| e.into_inner());
            if last.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
                bail!("a wake-up was just sent, wait a moment");
            }
            *last = Some(Instant::now());
        }
        send_magic(mac, dest, 9)?;
        Ok(Value::Null)
    }
}

pub fn register(reg: &mut Registry) {
    reg.register_provider(Box::new(PortsFeed));
    reg.register_provider(Box::new(WslFeed));
    reg.register_provider(Box::new(SessionFeed));
    reg.register_action_handler(Box::new(WolActions));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn netstat_fixture() {
        let out = "Active Connections\r\n\r\n  Proto  Local Address          Foreign Address        State           PID\r\n  TCP    0.0.0.0:135            0.0.0.0:0              LISTENING       1180\r\n  TCP    127.0.0.1:5432         0.0.0.0:0              LISTENING       4410\r\n  TCP    [::]:135               [::]:0                 LISTENING       1180\r\n  TCP    192.168.1.5:50123      52.1.1.1:443           ESTABLISHED     900\r\n";
        let v = tidy(parse_netstat(out));
        assert_eq!(v.iter().map(|p| p.port).collect::<Vec<_>>(), [135, 5432]);
        assert!(is_public(&v[0].addr) && !is_public(&v[1].addr));
        assert_eq!(v[1].pid, Some(4410));
    }

    #[test]
    fn ss_fixture() {
        let out = "LISTEN 0      4096         0.0.0.0:22        0.0.0.0:*    users:((\"sshd\",pid=800,fd=3))\nLISTEN 0      128        127.0.0.1:631       0.0.0.0:*\nLISTEN 0      511             [::]:80           [::]:*    users:((\"nginx\",pid=1200,fd=6),(\"nginx\",pid=1201,fd=6))\n";
        let v = parse_ss(out);
        assert_eq!(v.len(), 3);
        assert_eq!((v[0].port, v[0].process.as_str(), v[0].pid), (22, "sshd", Some(800)));
        assert_eq!(v[1].process, "");
        assert_eq!((v[2].port, v[2].addr.as_str()), (80, "::"));
    }

    #[test]
    fn lsof_fixture() {
        let out = "COMMAND   PID USER   FD   TYPE DEVICE SIZE/OFF NODE NAME\nnode    4242 me   23u  IPv4 0x1      0t0  TCP *:3000 (LISTEN)\nControlCe 600 me    8u  IPv6 0x2      0t0  TCP [::1]:7000 (LISTEN)\n";
        let v = parse_lsof(out);
        assert_eq!((v[0].port, v[0].addr.as_str(), v[0].process.as_str()), (3000, "0.0.0.0", "node"));
        assert_eq!((v[1].port, v[1].addr.as_str()), (7000, "::1"));
    }

    #[test]
    fn wsl_list_utf16_noise() {
        // UTF-16LE text read as bytes: a NUL after every character, a BOM in front
        let text = "  NAME   STATE   VERSION\r\n* Ubuntu  Running  2\r\n  Debian   Stopped  2\r\n";
        let raw: String = format!("\u{fffd}\u{fffd}{}", text.chars().flat_map(|c| [c, '\0']).collect::<String>());
        let v = parse_wsl_list(&raw);
        assert_eq!(v, [Distro { name: "Ubuntu".into(), running: true, default: true }, Distro { name: "Debian".into(), running: false, default: false }]);
        assert!(parse_wsl_list("").is_empty());
    }

    /// Runs the real system tools of the machine the tests run on (read-only).
    #[test]
    fn live_host_smoke() {
        let os = Os::current();
        match listening(os) {
            Ok(v) => {
                println!("listening ports here: {}", v.len());
                if os == Os::Windows {
                    assert!(!v.is_empty(), "a Windows PC always listens somewhere");
                }
            }
            Err(e) => println!("ports unavailable: {e}"),
        }
        println!("locked: {:?}", locked());
    }

    #[test]
    fn lock_hint() {
        assert_eq!(parse_locked_hint("LockedHint=yes\n"), Some(true));
        assert_eq!(parse_locked_hint("LockedHint=no"), Some(false));
        assert_eq!(parse_locked_hint("???"), None);
    }

    #[test]
    fn mac_and_packet() {
        assert_eq!(parse_mac("aa:bb:cc:00:11:22").unwrap(), [0xaa, 0xbb, 0xcc, 0, 0x11, 0x22]);
        assert_eq!(parse_mac("AA-BB-CC-00-11-22").unwrap(), parse_mac("aabbcc001122").unwrap());
        assert!(parse_mac("aa:bb").is_err() && parse_mac("zz:bb:cc:00:11:22").is_err());
        assert!(parse_mac("00:00:00:00:00:00").is_err() && parse_mac("ff:ff:ff:ff:ff:ff").is_err());
        let p = magic_packet([1, 2, 3, 4, 5, 6]);
        assert_eq!(p.len(), 102);
        assert!(p[..6].iter().all(|b| *b == 0xff));
        assert_eq!(&p[96..], [1, 2, 3, 4, 5, 6]);
    }

    #[test]
    fn broadcast_must_be_local() {
        assert_eq!(parse_broadcast("").unwrap(), Ipv4Addr::BROADCAST);
        assert!(parse_broadcast("192.168.1.255").is_ok());
        assert!(parse_broadcast("10.0.0.255").is_ok());
        assert!(parse_broadcast("8.8.8.8").is_err());
        assert!(parse_broadcast("example.com").is_err());
    }

    fn power_widget(lines: &[&str]) -> Widget {
        let mut w = Widget { id: "p".into(), kind: "power-controls".into(), ..Widget::default() };
        w.options.insert("wol".into(), json!(lines));
        w
    }

    #[test]
    fn wol_lines_skip_incomplete() {
        let w = power_widget(&["NAS | aa:bb:cc:00:11:22 | 192.168.1.255", "broken", "Empty | ", "PC|001122334455"]);
        let l = wol_lines(&w);
        assert_eq!(l.len(), 2);
        assert_eq!(l[1].0, "PC");
    }

    #[test]
    fn wol_sends_the_packet_over_loopback() {
        let rx = UdpSocket::bind("127.0.0.1:0").unwrap();
        rx.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        let port = rx.local_addr().unwrap().port();
        send_magic([9, 8, 7, 6, 5, 4], Ipv4Addr::LOCALHOST, port).unwrap();
        let mut buf = [0u8; 200];
        let n = rx.recv(&mut buf).unwrap();
        assert_eq!(&buf[..n], magic_packet([9, 8, 7, 6, 5, 4]).as_slice());
    }
}
