//! Group "system" (Computer category): GPU and extra sensors, processes, Docker, batteries,
//! installed apps and computer time.
//!
//! Feeds (all demand driven, see `docs/PROTOCOL.md` section 8; schemas in `docs/PROTOCOL.md` 14):
//!
//! | feed | interval | data |
//! |---|---|---|
//! | `sys-x` | 1 s | swap, CPU name/temperature/power, `gpus[]`, 90-sample `hist` of the extra metrics |
//! | `sys-procs` | 2 s | process groups with instances (pid + start time) |
//! | `sys-docker` | 4 s | containers with state, CPU and memory |
//! | `sys-battery` | 20 s | battery devices |
//! | `sys-apps` | 60 s | installed applications |
//! | `sys-ctime` | 30 s | computer time totals |
//!
//! Actions: `sys.kill`, `sys.docker`, `sys.open`, `sys.ctime`.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};
use sysinfo::System;

use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};

#[path = "system/apps.rs"]
mod apps;
#[path = "system/battery.rs"]
mod battery;
#[path = "system/ctime.rs"]
mod ctime;
#[path = "system/docker.rs"]
mod docker;
#[path = "system/gpu.rs"]
mod gpu;
#[path = "system/names.rs"]
mod names;
#[path = "system/procs.rs"]
mod procs;
#[cfg(windows)]
#[path = "system/winprocs.rs"]
mod winprocs;

/// Samples kept per metric (`hist`): 90 s at the 1 s feed interval.
pub const HIST_LEN: usize = 90;

/// Rolling histories of the extra metrics.
#[derive(Default)]
pub struct Hist {
    map: HashMap<&'static str, VecDeque<f64>>,
}

impl Hist {
    pub fn push(&mut self, key: &'static str, v: Option<f64>) {
        // No reading, no sample: a metric the PC cannot report keeps an empty history.
        let Some(v) = v.filter(|x| x.is_finite()) else {
            return;
        };
        let q = self.map.entry(key).or_default();
        if q.len() == HIST_LEN {
            q.pop_front();
        }
        q.push_back(v);
    }

    pub fn json(&self) -> Value {
        let mut m = serde_json::Map::new();
        for (k, q) in &self.map {
            m.insert((*k).into(), json!(q.iter().map(|v| (v * 10.0).round() / 10.0).collect::<Vec<_>>()));
        }
        Value::Object(m)
    }
}

/// Percent of `used / total`.
fn pct(used: Option<u64>, total: Option<u64>) -> Option<f64> {
    match (used, total) {
        (Some(u), Some(t)) if t > 0 => Some(u as f64 / t as f64 * 100.0),
        _ => None,
    }
}

/// Appends the main GPU's numbers to the histories (`gpupower` falls back to percent of the limit).
pub fn push_gpu_hist(h: &mut Hist, g: Option<&gpu::Gpu>, swap_pct: Option<f64>, cpu_temp: Option<f64>, cpu_power: Option<f64>) {
    h.push("gpu", g.and_then(|g| g.util));
    h.push("vram", g.and_then(mem_pct));
    h.push("swap", swap_pct);
    h.push("gputemp", g.and_then(|g| g.temp));
    h.push("hotspot", g.and_then(|g| g.hot_spot));
    h.push("gpupower", g.and_then(|g| g.power));
    h.push("gpuclock", g.and_then(|g| g.clock));
    h.push("cputemp", cpu_temp);
    h.push("cpupower", cpu_power);
}

/// GPU memory share like the original: an integrated GPU counts dedicated + shared memory.
pub fn mem_pct(g: &gpu::Gpu) -> Option<f64> {
    if g.integrated && g.shared_total.is_some_and(|t| t > 0) {
        let used = g.vram_used.unwrap_or(0) + g.shared_used.unwrap_or(0);
        let total = g.vram_total.unwrap_or(0) + g.shared_total.unwrap_or(0);
        return pct(Some(used), Some(total));
    }
    pct(g.vram_used, g.vram_total)
}

struct XState {
    sys: Option<System>,
    cpu_name: Option<String>,
    #[cfg(windows)]
    win: Option<gpu::Windows>,
    #[cfg(windows)]
    win_tried: bool,
    nvidia_retry_at: Option<Instant>,
    hist: Hist,
}

struct Extra(Mutex<XState>);

impl Extra {
    fn new() -> Self {
        Extra(Mutex::new(XState {
            sys: None,
            cpu_name: None,
            #[cfg(windows)]
            win: None,
            #[cfg(windows)]
            win_tried: false,
            nvidia_retry_at: None,
            hist: Hist::default(),
        }))
    }
}

impl Provider for Extra {
    fn name(&self) -> &'static str {
        "sys-x"
    }
    fn interval(&self, _p: Option<&str>) -> Duration {
        Duration::from_secs(1)
    }
    fn sample(&self, _ctx: &ProviderCtx, _p: Option<&str>) -> Result<Value> {
        let mut st = self.0.lock().unwrap();
        let st = &mut *st;
        if st.sys.is_none() {
            let mut s = System::new().map_err(|e| anyhow!("sysinfo: {e}"))?;
            s.refresh_cpu_specifics(sysinfo::CpuRefreshKind::nothing());
            st.cpu_name = s.cpus().first().map(|c| c.brand().trim().to_string()).filter(|b| !b.is_empty());
            st.sys = Some(s);
        }
        let sys = st.sys.as_mut().unwrap();
        sys.refresh_memory();
        let swap = (sys.total_swap() > 0).then(|| json!({"used": sys.used_swap(), "total": sys.total_swap()}));
        let swap_pct = pct(Some(sys.used_swap()), Some(sys.total_swap()));

        #[allow(unused_mut)]
        let mut gpus: Vec<gpu::Gpu> = Vec::new();
        #[cfg(windows)]
        {
            if st.win.is_none() && !st.win_tried {
                st.win_tried = true;
                st.win = gpu::Windows::new();
            }
            if let Some(w) = st.win.as_mut() {
                gpus = w.sample();
            }
        }
        if st.nvidia_retry_at.is_none_or(|t| Instant::now() >= t) {
            match gpu::nvidia_smi() {
                Some(nv) => {
                    st.nvidia_retry_at = None;
                    gpus = gpu::merge_nvidia(gpus, nv);
                }
                // Not installed: do not spawn a process every second.
                None => st.nvidia_retry_at = Some(Instant::now() + Duration::from_secs(60)),
            }
        } else {
            // Between retries of a missing nvidia-smi nothing changes; a present one answers each time.
        }
        // Discrete GPUs first (the "main GPU" of the original), then integrated ones.
        gpus.sort_by_key(|g| g.integrated);
        push_gpu_hist(&mut st.hist, gpus.first(), swap_pct, None, None);
        Ok(json!({
            "swap": swap,
            "cpu": {"name": st.cpu_name, "temp": null, "power": null},
            "gpus": gpus,
            "hist": st.hist.json(),
        }))
    }
}

struct Procs(Mutex<procs::ProcSampler>);

impl Provider for Procs {
    fn name(&self) -> &'static str {
        "sys-procs"
    }
    fn interval(&self, _p: Option<&str>) -> Duration {
        Duration::from_secs(2)
    }
    /// For the page behind the CPU and memory widgets.
    fn on_request(&self) -> bool {
        true
    }
    fn sample(&self, _ctx: &ProviderCtx, _p: Option<&str>) -> Result<Value> {
        self.0.lock().unwrap().sample()
    }
}

struct DockerFeed(Arc<docker::Sampler>);

impl Provider for DockerFeed {
    fn name(&self) -> &'static str {
        "sys-docker"
    }
    fn interval(&self, _p: Option<&str>) -> Duration {
        Duration::from_secs(4)
    }
    fn sample(&self, _ctx: &ProviderCtx, _p: Option<&str>) -> Result<Value> {
        Ok(self.0.sample())
    }
}

struct BatteryFeed;

impl Provider for BatteryFeed {
    fn name(&self) -> &'static str {
        "sys-battery"
    }
    fn interval(&self, _p: Option<&str>) -> Duration {
        Duration::from_secs(20)
    }
    fn sample(&self, _ctx: &ProviderCtx, _p: Option<&str>) -> Result<Value> {
        Ok(battery::sample())
    }
}

struct AppsFeed;

impl Provider for AppsFeed {
    fn name(&self) -> &'static str {
        "sys-apps"
    }
    fn interval(&self, _p: Option<&str>) -> Duration {
        Duration::from_secs(60)
    }
    fn sample(&self, _ctx: &ProviderCtx, _p: Option<&str>) -> Result<Value> {
        Ok(apps::feed_json(&apps::scan()))
    }
}

/// `ctime` state is created lazily because it needs the data directory.
#[derive(Default)]
struct CtimeCell(Mutex<Option<Arc<ctime::Shared>>>);

impl CtimeCell {
    fn get(&self, ctx: &ProviderCtx) -> Arc<ctime::Shared> {
        self.0
            .lock()
            .unwrap()
            .get_or_insert_with(|| ctime::Shared::new(&ctx.data_dir))
            .clone()
    }
}

struct CtimeFeed(Arc<CtimeCell>);

impl Provider for CtimeFeed {
    fn name(&self) -> &'static str {
        "sys-ctime"
    }
    fn interval(&self, _p: Option<&str>) -> Duration {
        Duration::from_secs(30)
    }
    fn sample(&self, ctx: &ProviderCtx, _p: Option<&str>) -> Result<Value> {
        Ok(ctime::feed(&self.0.get(ctx)))
    }
}

struct Actions {
    listed: procs::SharedListed,
    docker: Arc<docker::Sampler>,
    ctime: Arc<CtimeCell>,
}

fn opt_bool(w: &Widget, key: &str, default: bool) -> bool {
    w.options.get(key).and_then(Value::as_bool).unwrap_or(default)
}

impl ActionHandler for Actions {
    fn actions(&self) -> &'static [&'static str] {
        &["sys.kill", "sys.docker", "sys.open", "sys.ctime"]
    }

    fn handle(&self, ctx: &ProviderCtx, widget: &Widget, action: &str, args: &Value) -> Result<Value> {
        match action {
            "sys.kill" => {
                if widget.kind != "processes" || !opt_bool(widget, "allowKill", true) {
                    bail!("ending processes is not allowed for this widget");
                }
                Ok(json!({"ended": procs::kill(&self.listed, args)?}))
            }
            "sys.docker" => {
                if widget.kind != "docker" || !opt_bool(widget, "control", false) {
                    bail!("start / stop / restart is switched off in the widget settings");
                }
                let id = args["id"].as_str().unwrap_or("");
                let op = args["op"].as_str().unwrap_or("");
                if !matches!(op, "start" | "stop" | "restart") {
                    bail!("unknown operation");
                }
                if !docker::valid_id(id) {
                    bail!("bad container id");
                }
                if !self.docker.known.lock().unwrap().iter().any(|k| k == id) {
                    bail!("that container is not in the list any more");
                }
                self.docker.docker.control(id, op)?;
                Ok(json!({"id": id, "op": op}))
            }
            "sys.open" => {
                let id = args["id"].as_str().unwrap_or("");
                Ok(json!({"opened": apps::open_by_id(id)?}))
            }
            "sys.ctime" => {
                let sh = self.ctime.get(ctx);
                sh.set_enabled(args["enable"].as_bool().unwrap_or(true))?;
                ctime::ensure_tracker(&sh);
                Ok(Value::Null)
            }
            _ => bail!("unknown action"),
        }
    }
}

pub fn register(reg: &mut Registry) {
    let listed = procs::SharedListed::default();
    let docker = Arc::new(docker::Sampler::new(docker::Endpoint::detect()));
    let ctime = Arc::new(CtimeCell::default());
    reg.register_provider(Box::new(Extra::new()));
    reg.register_provider(Box::new(Procs(Mutex::new(procs::ProcSampler::new(listed.clone())))));
    reg.register_provider(Box::new(DockerFeed(docker.clone())));
    reg.register_provider(Box::new(BatteryFeed));
    reg.register_provider(Box::new(AppsFeed));
    reg.register_provider(Box::new(CtimeFeed(ctime.clone())));
    reg.register_action_handler(Box::new(Actions { listed, docker, ctime }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hist_is_bounded_and_clean() {
        let mut h = Hist::default();
        for i in 0..200 {
            h.push("gpu", Some(i as f64));
        }
        h.push("gpu", Some(f64::NAN));
        h.push("gpu", None);
        h.push("temp", None);
        let j = h.json();
        let a = j["gpu"].as_array().unwrap();
        assert_eq!(a.len(), HIST_LEN);
        assert_eq!(a.last().unwrap(), &json!(199.0));
        assert!(j.get("temp").is_none());
    }

    #[test]
    fn integrated_gpu_memory_counts_shared() {
        let g = gpu::Gpu {
            integrated: true,
            vram_used: Some(100),
            vram_total: Some(500),
            shared_used: Some(100),
            shared_total: Some(1500),
            ..gpu::Gpu::default()
        };
        assert_eq!(mem_pct(&g), Some(10.0));
        let d = gpu::Gpu { vram_used: Some(1), vram_total: Some(4), ..gpu::Gpu::default() };
        assert_eq!(mem_pct(&d), Some(25.0));
        assert_eq!(mem_pct(&gpu::Gpu::default()), None);
    }

    #[test]
    fn registration_is_consistent() {
        let mut r = Registry::new();
        register(&mut r);
        for f in ["sys-x", "sys-procs", "sys-docker", "sys-battery", "sys-apps", "sys-ctime"] {
            assert!(r.provider(f).is_some(), "{f}");
        }
        for a in ["sys.kill", "sys.docker", "sys.open", "sys.ctime"] {
            assert!(r.action_handler(a).is_some(), "{a}");
        }
    }

    #[test]
    fn catalogue_feeds_and_actions_exist() {
        let mut r = Registry::new();
        register(&mut r);
        for d in rustbox_protocol::builtin_widget_defs() {
            for f in &d.feeds {
                if f.starts_with("sys-") {
                    let name = f.split(':').next().unwrap();
                    assert!(r.provider(name).is_some(), "{} -> {f}", d.kind);
                }
            }
            for a in d.actions.iter().filter(|a| a.starts_with("sys.")) {
                assert!(r.action_handler(a).is_some(), "{} -> {a}", d.kind);
            }
        }
    }
}
