//! Process list (feed `sys-procs`) and the guarded kill action (`sys.kill`).
//!
//! Processes are grouped by executable name like a task manager's "Apps" view. Sampling happens only
//! while a widget needs the feed (the feed hub is demand driven); the `sysinfo` state is kept between
//! samples because CPU load is a delta.
//!
//! Kill rules: only processes that were listed to the widget in the **latest feed snapshot** can be
//! ended, identified by `(pid, start time)`, re-checked against the live process right before the
//! kill. The agent's own process, its name group and a list of critical system processes are refused.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};
use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System};

/// Names (lower case, no `.exe`) that are never offered for ending.
const LOCKED: &[&str] = &[
    "system", "system idle process", "registry", "memory compression", "secure system", "smss",
    "csrss", "wininit", "services", "lsass", "winlogon", "dwm", "fontdrvhost", "svchost",
    "lsaiso", "sihost", "init", "systemd", "launchd", "kernel_task", "kthreadd", "rustbox-agent",
];

/// One process as listed to the widget.
#[derive(Debug, Clone, PartialEq)]
pub struct Inst {
    pub pid: u32,
    pub start: u64,
    pub cpu: f64,
    pub mem: u64,
}

/// A group of processes with the same executable name.
#[derive(Debug, Clone, PartialEq)]
pub struct Group {
    pub name: String,
    pub title: String,
    pub cpu: f64,
    pub mem: u64,
    pub count: usize,
    pub locked: bool,
    pub inst: Vec<Inst>,
}

/// What the last sample showed: `pid -> (start time, group key)`.
#[derive(Default)]
pub struct Listed {
    pub map: HashMap<u32, (u64, String)>,
}

pub type SharedListed = Arc<Mutex<Listed>>;

/// `chrome.exe` -> `chrome`, lower-cased key used for grouping and the lock list.
pub fn group_key(exe: &str) -> String {
    let l = exe.to_lowercase();
    l.strip_suffix(".exe").unwrap_or(&l).to_string()
}

/// A readable title: the executable name without `.exe`, first letter upper-case when it was all lower.
pub fn title_of(exe: &str) -> String {
    let t = exe.strip_suffix(".exe").or_else(|| exe.strip_suffix(".EXE")).unwrap_or(exe);
    if t.chars().all(|c| !c.is_uppercase()) {
        let mut c = t.chars();
        match c.next() {
            Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
            None => String::new(),
        }
    } else {
        t.to_string()
    }
}

pub fn is_locked(key: &str) -> bool {
    LOCKED.contains(&key)
}

/// Groups raw `(pid, exe name, start, cpu %, memory bytes)` rows. `cores` normalises CPU to 0..100 of
/// the whole machine.
pub fn group_rows(rows: &[(u32, String, u64, f64, u64)], cores: f64) -> Vec<Group> {
    let mut map: HashMap<String, Group> = HashMap::new();
    for (pid, exe, start, cpu, mem) in rows {
        let key = group_key(exe);
        let g = map.entry(key.clone()).or_insert_with(|| Group {
            title: title_of(exe),
            locked: is_locked(&key),
            name: key,
            cpu: 0.0,
            mem: 0,
            count: 0,
            inst: Vec::new(),
        });
        let cpu = cpu / cores.max(1.0);
        g.cpu += cpu;
        g.mem += mem;
        g.count += 1;
        g.inst.push(Inst {
            pid: *pid,
            start: *start,
            cpu,
            mem: *mem,
        });
    }
    let mut v: Vec<Group> = map.into_values().collect();
    for g in &mut v {
        g.inst.sort_by_key(|i| std::cmp::Reverse(i.mem));
    }
    v
}

/// Feed JSON: the top groups by CPU united with the top by memory (`per_sort` each).
pub fn feed_json(groups: &[Group], total: usize, per_sort: usize, per_group: usize) -> (Value, Vec<u32>) {
    let mut by_cpu: Vec<&Group> = groups.iter().collect();
    by_cpu.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.mem.cmp(&a.mem)));
    let mut by_mem: Vec<&Group> = groups.iter().collect();
    by_mem.sort_by_key(|g| std::cmp::Reverse(g.mem));
    let mut shown: Vec<&Group> = Vec::new();
    for g in by_cpu.iter().take(per_sort).chain(by_mem.iter().take(per_sort)) {
        if !shown.iter().any(|s| s.name == g.name) {
            shown.push(g);
        }
    }
    shown.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.mem.cmp(&a.mem)));
    let mut pids = Vec::new();
    let list: Vec<Value> = shown
        .iter()
        .map(|g| {
            let inst: Vec<Value> = g
                .inst
                .iter()
                .take(per_group)
                .map(|i| {
                    pids.push(i.pid);
                    json!({"pid": i.pid, "start": i.start, "cpu": round1(i.cpu), "mem_mb": mb(i.mem)})
                })
                .collect();
            json!({"name": g.name, "title": g.title, "cpu": round1(g.cpu), "mem_mb": mb(g.mem),
                   "count": g.count, "locked": g.locked, "inst": inst})
        })
        .collect();
    (
        json!({"total": total, "group_count": groups.len(), "groups": list}),
        pids,
    )
}

fn round1(v: f64) -> f64 {
    (v * 10.0).round() / 10.0
}

fn mb(bytes: u64) -> f64 {
    round1(bytes as f64 / 1048576.0)
}

/// Stateful sampler around `sysinfo`.
pub struct ProcSampler {
    sys: Option<System>,
    listed: SharedListed,
}

impl ProcSampler {
    pub fn new(listed: SharedListed) -> Self {
        ProcSampler { sys: None, listed }
    }

    pub fn sample(&mut self) -> Result<Value> {
        let sys = match self.sys.as_mut() {
            Some(s) => s,
            None => self
                .sys
                .insert(System::new().map_err(|e| anyhow!("sysinfo: {e}"))?),
        };
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_cpu().with_memory(),
        );
        let cores = std::thread::available_parallelism().map_or(1.0, |n| n.get() as f64);
        let rows: Vec<_> = sys
            .processes()
            .iter()
            .map(|(pid, p)| {
                (
                    pid.as_u32(),
                    p.name().to_string_lossy().into_owned(),
                    p.start_time(),
                    p.cpu_usage() as f64,
                    p.memory(),
                )
            })
            .collect();
        let groups = group_rows(&rows, cores);
        let (json, pids) = feed_json(&groups, rows.len(), 24, 8);
        let mut l = self.listed.lock().unwrap();
        l.map.clear();
        for g in &groups {
            for i in g.inst.iter().filter(|i| pids.contains(&i.pid)) {
                l.map.insert(i.pid, (i.start, g.name.clone()));
            }
        }
        Ok(json)
    }
}

/// Arguments of `sys.kill`.
#[derive(Debug, PartialEq)]
pub struct KillArgs {
    pub pid: u32,
    pub start: u64,
    pub all: bool,
}

pub fn parse_kill_args(args: &Value) -> Result<KillArgs> {
    let pid = args["pid"].as_u64().ok_or_else(|| anyhow!("missing pid"))?;
    Ok(KillArgs {
        pid: u32::try_from(pid).map_err(|_| anyhow!("bad pid"))?,
        start: args["start"].as_u64().ok_or_else(|| anyhow!("missing start"))?,
        all: args["all"].as_bool().unwrap_or(false),
    })
}

/// Pids to end for `a` according to the last listing, each verified: listed with the same start time,
/// not locked, not this process. Pure so it can be tested without killing anything.
pub fn kill_targets(listed: &Listed, a: &KillArgs, own_pid: u32) -> Result<Vec<(u32, u64)>> {
    let (start, key) = listed
        .map
        .get(&a.pid)
        .ok_or_else(|| anyhow!("that process is not in the list any more"))?;
    if *start != a.start {
        bail!("the process was replaced; refresh and try again");
    }
    if is_locked(key) {
        bail!("{key} is a protected system process");
    }
    let mut out: Vec<(u32, u64)> = if a.all {
        listed
            .map
            .iter()
            .filter(|(_, (_, k))| k == key)
            .map(|(p, (s, _))| (*p, *s))
            .collect()
    } else {
        vec![(a.pid, *start)]
    };
    out.retain(|(p, _)| *p != own_pid && *p != 0 && *p != 4);
    if out.is_empty() {
        bail!("refusing to end the agent itself");
    }
    Ok(out)
}

/// Ends the verified processes; returns how many were ended.
pub fn kill(listed: &SharedListed, args: &Value) -> Result<usize> {
    let a = parse_kill_args(args)?;
    let own = std::process::id();
    let targets = kill_targets(&listed.lock().unwrap(), &a, own)?;
    let mut sys = System::new().map_err(|e| anyhow!("sysinfo: {e}"))?;
    let pids: Vec<Pid> = targets.iter().map(|(p, _)| Pid::from_u32(*p)).collect();
    sys.refresh_processes_specifics(ProcessesToUpdate::Some(&pids), true, ProcessRefreshKind::nothing());
    let mut ended = 0;
    for (pid, start) in targets {
        let Some(p) = sys.process(Pid::from_u32(pid)) else {
            continue; // already gone
        };
        if p.start_time() != start {
            continue; // pid reused by another process
        }
        if p.kill() {
            ended += 1;
        }
    }
    if ended == 0 {
        bail!("could not end the process (access denied or already gone)");
    }
    Ok(ended)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::{Command, Stdio};

    fn rows() -> Vec<(u32, String, u64, f64, u64)> {
        vec![
            (10, "chrome.exe".into(), 100, 40.0, 300 << 20),
            (11, "chrome.exe".into(), 101, 20.0, 100 << 20),
            (12, "Code.exe".into(), 102, 10.0, 500 << 20),
            (13, "svchost.exe".into(), 103, 0.0, 10 << 20),
        ]
    }

    #[test]
    fn grouping_and_titles() {
        let g = group_rows(&rows(), 4.0);
        let chrome = g.iter().find(|g| g.name == "chrome").unwrap();
        assert_eq!(chrome.count, 2);
        assert!((chrome.cpu - 15.0).abs() < 1e-9);
        assert_eq!(chrome.title, "Chrome");
        assert_eq!(chrome.inst[0].pid, 10); // biggest first
        assert_eq!(g.iter().find(|g| g.name == "code").unwrap().title, "Code");
        assert!(g.iter().find(|g| g.name == "svchost").unwrap().locked);
    }

    #[test]
    fn feed_has_both_sorts_and_pids() {
        let g = group_rows(&rows(), 1.0);
        let (j, pids) = feed_json(&g, 4, 1, 8);
        let names: Vec<&str> = j["groups"].as_array().unwrap().iter().map(|g| g["name"].as_str().unwrap()).collect();
        assert_eq!(names, ["chrome", "code"]); // top cpu + top mem
        assert_eq!(j["total"], 4);
        assert_eq!(j["group_count"], 3);
        assert_eq!(pids.len(), 3);
        assert_eq!(j["groups"][0]["inst"][0]["start"], 100);
    }

    fn listed() -> Listed {
        let mut l = Listed::default();
        for (pid, exe, start, _, _) in rows() {
            l.map.insert(pid, (start, group_key(&exe)));
        }
        l
    }

    #[test]
    fn kill_validation() {
        let l = listed();
        let a = |pid, start, all| KillArgs { pid, start, all };
        assert_eq!(kill_targets(&l, &a(12, 102, false), 1).unwrap(), vec![(12, 102)]);
        let mut all = kill_targets(&l, &a(10, 100, true), 1).unwrap();
        all.sort();
        assert_eq!(all, vec![(10, 100), (11, 101)]);
        // unknown pid, wrong start time (pid reuse), protected process
        assert!(kill_targets(&l, &a(99, 1, false), 1).is_err());
        assert!(kill_targets(&l, &a(10, 999, false), 1).is_err());
        assert!(kill_targets(&l, &a(13, 103, false), 1).unwrap_err().to_string().contains("protected"));
        // never the agent itself, even when listed under a harmless name
        assert!(kill_targets(&l, &a(12, 102, false), 12).unwrap_err().to_string().contains("agent"));
        assert_eq!(kill_targets(&l, &a(10, 100, true), 10).unwrap(), vec![(11, 101)]);
    }

    #[test]
    fn kill_args_parse() {
        assert_eq!(
            parse_kill_args(&json!({"pid": 5, "start": 7, "all": true})).unwrap(),
            KillArgs { pid: 5, start: 7, all: true }
        );
        assert!(parse_kill_args(&json!({"pid": 5})).is_err());
        assert!(parse_kill_args(&json!({"pid": -1, "start": 1})).is_err());
    }

    fn sleeper() -> std::process::Child {
        let mut c = if cfg!(windows) {
            let mut c = Command::new("ping");
            c.args(["-n", "60", "127.0.0.1"]);
            c
        } else {
            let mut c = Command::new("sleep");
            c.arg("60");
            c
        };
        c.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap()
    }

    #[test]
    fn end_to_end_kill_of_a_real_child() {
        let mut child = sleeper();
        let listed: SharedListed = Arc::default();
        let mut s = ProcSampler::new(listed.clone());
        let mut start = 0;
        for _ in 0..3 {
            std::thread::sleep(std::time::Duration::from_millis(300));
            s.sample().unwrap();
            if let Some((st, _)) = listed.lock().unwrap().map.get(&child.id()) {
                start = *st;
            }
            if start != 0 {
                break;
            }
        }
        // The child may not be among the top groups on a busy machine: list it explicitly then.
        if start == 0 {
            let sys = System::new().unwrap();
            let mut sys = sys;
            sys.refresh_processes_specifics(ProcessesToUpdate::Some(&[Pid::from_u32(child.id())]), true, ProcessRefreshKind::nothing());
            start = sys.process(Pid::from_u32(child.id())).unwrap().start_time();
            listed.lock().unwrap().map.insert(child.id(), (start, "ping".into()));
        }
        let wrong = json!({"pid": child.id(), "start": start + 5});
        assert!(kill(&listed, &wrong).is_err());
        assert!(child.try_wait().unwrap().is_none(), "wrong start time must not kill");
        let ok = json!({"pid": child.id(), "start": start});
        assert_eq!(kill(&listed, &ok).unwrap(), 1);
        let st = child.wait().unwrap();
        assert!(!st.success());
        // own pid is refused even if somebody put it into the list
        listed.lock().unwrap().map.insert(std::process::id(), (1, "x".into()));
        let me = json!({"pid": std::process::id(), "start": 1});
        assert!(kill(&listed, &me).is_err());
    }
}
