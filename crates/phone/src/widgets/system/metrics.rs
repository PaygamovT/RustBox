//! Metric model of the `stat`, `gauge`, `chart` and `meters` widgets: pure functions from the PC
//! `State`, the `sys-x` feed and the rolling histories to text, percentages and normalised series.
//! No drawing and no GL, so everything here is unit tested.

use rustbox_protocol::State;
use serde_json::Value;

use crate::core::format::{format_rate, nice_max, nice_rate_max};
use crate::core::history::History;
use crate::core::model::{Histories, Metric as Old};

const GB: f64 = 1024.0 * 1024.0 * 1024.0;

/// Everything a metric can show (option values of the original, plus the MVP aliases).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Metric {
    Cpu,
    Gpu,
    Ram,
    Swap,
    Vram,
    Net,
    Down,
    Up,
    Ping,
    GpuTemp,
    HotSpot,
    GpuPower,
    GpuClock,
    CpuTemp,
    CpuPower,
    Disk,
}

impl Metric {
    pub fn parse(s: &str) -> Option<Metric> {
        Some(match s {
            "cpu" => Metric::Cpu,
            "gpu" => Metric::Gpu,
            "ram" => Metric::Ram,
            "swap" => Metric::Swap,
            "vram" => Metric::Vram,
            "net" => Metric::Net,
            "down" | "net_down" => Metric::Down,
            "up" | "net_up" => Metric::Up,
            "ping" => Metric::Ping,
            "gputemp" => Metric::GpuTemp,
            "hotspot" => Metric::HotSpot,
            "gpupower" => Metric::GpuPower,
            "gpuclock" => Metric::GpuClock,
            "cputemp" => Metric::CpuTemp,
            "cpupower" => Metric::CpuPower,
            "disk" => Metric::Disk,
            _ => return None,
        })
    }

    /// Short label (the original's `label`).
    pub fn label(self) -> &'static str {
        match self {
            Metric::Cpu => "CPU",
            Metric::Gpu => "GPU",
            Metric::Ram => "RAM",
            Metric::Swap => "SWAP",
            Metric::Vram => "VRAM",
            Metric::Net => "NETWORK",
            Metric::Down => "DOWNLOAD",
            Metric::Up => "UPLOAD",
            Metric::Ping => "PING",
            Metric::GpuTemp => "GPU TEMP",
            Metric::HotSpot => "HOT SPOT",
            Metric::GpuPower => "GPU POWER",
            Metric::GpuClock => "GPU CLOCK",
            Metric::CpuTemp => "CPU TEMP",
            Metric::CpuPower => "CPU POWER",
            Metric::Disk => "DISK",
        }
    }

    /// Long name (chart legends).
    pub fn name(self) -> &'static str {
        match self {
            Metric::Cpu => "Processor",
            Metric::Gpu => "Graphics",
            Metric::Ram => "Memory",
            Metric::Swap => "Swap",
            Metric::Vram => "Video memory",
            Metric::Net => "Network",
            Metric::Down => "Download",
            Metric::Up => "Upload",
            Metric::Ping => "Ping",
            Metric::GpuTemp => "GPU temperature",
            Metric::HotSpot => "GPU hot spot",
            Metric::GpuPower => "GPU power",
            Metric::GpuClock => "GPU clock",
            Metric::CpuTemp => "CPU temperature",
            Metric::CpuPower => "CPU power",
            Metric::Disk => "Disk",
        }
    }

    /// Index into the series palette (the same metric always has the same colour).
    pub fn color(self) -> usize {
        match self {
            Metric::Cpu | Metric::Net | Metric::Down | Metric::GpuTemp | Metric::CpuTemp => 0,
            Metric::Gpu | Metric::GpuClock | Metric::Disk => 1,
            Metric::Ram | Metric::Up | Metric::HotSpot | Metric::CpuPower => 2,
            Metric::Swap | Metric::Vram | Metric::Ping | Metric::GpuPower => 3,
        }
    }

    /// Warn / error thresholds of temperature-like metrics.
    pub fn hot(self) -> Option<(f64, f64)> {
        match self {
            Metric::GpuTemp | Metric::CpuTemp => Some((75.0, 85.0)),
            Metric::HotSpot => Some((90.0, 100.0)),
            _ => None,
        }
    }

    pub fn is_rate(self) -> bool {
        matches!(self, Metric::Net | Metric::Down | Metric::Up)
    }

    /// Key of the history array in the `sys-x` feed (`None` = kept by the phone).
    fn feed_hist(self) -> Option<&'static str> {
        Some(match self {
            Metric::Gpu => "gpu",
            Metric::Vram => "vram",
            Metric::Swap => "swap",
            Metric::GpuTemp => "gputemp",
            Metric::HotSpot => "hotspot",
            Metric::GpuPower => "gpupower",
            Metric::GpuClock => "gpuclock",
            Metric::CpuTemp => "cputemp",
            Metric::CpuPower => "cpupower",
            _ => return None,
        })
    }

    fn phone_hist(self) -> Option<Old> {
        Some(match self {
            Metric::Cpu => Old::Cpu,
            Metric::Ram => Old::Ram,
            Metric::Disk => Old::Disk,
            Metric::Net | Metric::Down => Old::NetDown,
            Metric::Up => Old::NetUp,
            Metric::Ping => Old::Ping,
            _ => return None,
        })
    }
}

/// The data a reading is computed from.
#[derive(Clone, Copy)]
pub struct Src<'a> {
    pub state: Option<&'a State>,
    /// Data of the `sys-x` feed (when it arrived and succeeded).
    pub x: Option<&'a Value>,
    pub hist: &'a Histories,
}

impl<'a> Src<'a> {
    /// GPU `i` of the feed.
    pub fn gpu(&self, i: usize) -> Option<&'a Value> {
        self.x?.get("gpus")?.get(i).filter(|g| g.is_object())
    }

    pub fn gpu_count(&self) -> usize {
        self.x
            .and_then(|x| x["gpus"].as_array())
            .map_or(0, Vec::len)
    }

    fn cpu_f(&self, key: &str) -> Option<f64> {
        self.x?["cpu"][key].as_f64()
    }

    fn cpu_name(&self) -> Option<&'a str> {
        self.x?["cpu"]["name"].as_str()
    }
}

/// What a tile / gauge / chart legend shows for one metric.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub value: Option<f64>,
    /// Big text (`42`, `1.2`, `—`).
    pub text: String,
    pub unit: String,
    /// `0..=100` for the ring / bar; `None` without data.
    pub pct: Option<f64>,
    /// Line under the value.
    pub sub: String,
}

pub fn r1(v: f64) -> String {
    format!("{v:.1}")
}

pub fn gb_text(bytes: f64) -> String {
    let g = bytes / GB;
    if g >= 10.0 {
        format!("{g:.0}")
    } else {
        format!("{g:.1}")
    }
}

/// CPU model without the vendor, trademarks, generation and filler ("Ryzen 9 7950X").
pub fn cpu_model(n: &str) -> String {
    let cleaned = n.replace("(TM)", " ").replace("(R)", " ").replace("(tm)", " ");
    let mut words: Vec<&str> = Vec::new();
    let mut after_at = false;
    let mut iter = cleaned.split_whitespace().peekable();
    while let Some(w) = iter.next() {
        let l = w.to_lowercase();
        if after_at {
            after_at = false; // the clock speed after "@"
            continue;
        }
        if w == "@" {
            after_at = true;
            continue;
        }
        // "... with Radeon Graphics": built-in graphics are not part of the model
        if (l == "with" || l == "w/") && iter.peek().is_some_and(|nx| nx.to_lowercase().starts_with("radeon")) {
            break;
        }
        let ordinal = l.len() > 2
            && l[..l.len() - 2].chars().all(|c| c.is_ascii_digit())
            && ["th", "st", "nd", "rd"].contains(&&l[l.len() - 2..]);
        if ["amd", "intel", "cpu", "processor", "gen"].contains(&l.as_str()) || l.ends_with("-core") || ordinal {
            continue;
        }
        words.push(w);
    }
    words.join(" ")
}

/// GPU name without vendor and trademarks ("GeForce RTX 3070", "Radeon Graphics").
pub fn short_gpu(n: &str) -> String {
    let n = n.replace("(TM)", "").replace("(R)", "");
    let n = n.split_whitespace().collect::<Vec<_>>().join(" ");
    for v in ["NVIDIA ", "AMD ", "Intel "] {
        if let Some(r) = n.strip_prefix(v) {
            return r.to_string();
        }
    }
    n
}

/// Memory a GPU works with: `(label, used bytes, total bytes)`.
pub fn gpu_mem(g: &Value) -> Option<(&'static str, f64, f64)> {
    let f = |k: &str| g[k].as_f64();
    let integrated = g["integrated"].as_bool().unwrap_or(false);
    if integrated {
        if let Some(st) = f("shared_total").filter(|t| *t > 0.0) {
            return Some((
                "GPU memory",
                f("vram_used").unwrap_or(0.0) + f("shared_used").unwrap_or(0.0),
                f("vram_total").unwrap_or(0.0) + st,
            ));
        }
    }
    f("vram_total")
        .filter(|t| *t > 0.0)
        .map(|t| ("VRAM", f("vram_used").unwrap_or(0.0), t))
}

fn mem_text(m: (&str, f64, f64)) -> String {
    format!("{} / {} GB", gb_text(m.1), gb_text(m.2))
}

pub fn gpu_power_text(g: &Value) -> Option<String> {
    if let Some(p) = g["power"].as_f64() {
        Some(format!("{p:.0} W"))
    } else {
        g["power_pct"].as_f64().map(|p| format!("{p:.0}% power"))
    }
}

pub fn gpu_fan_text(g: &Value) -> Option<String> {
    if let Some(f) = g["fan"].as_f64() {
        Some(format!("Fan {f:.0}%"))
    } else {
        g["fan_rpm"].as_f64().map(|f| format!("Fan {f:.0} rpm"))
    }
}

fn split_unit(s: &str) -> (String, String) {
    match s.rsplit_once(' ') {
        Some((a, b)) => (a.to_string(), b.to_string()),
        None => (s.to_string(), String::new()),
    }
}

/// The reading of `m`. `stat_ram_percent`: the metric tile shows RAM as a percentage (as the original),
/// the gauge and chart show gigabytes.
pub fn reading(m: Metric, s: &Src, stat_ram_percent: bool) -> Reading {
    let none = |sub: &str| Reading {
        value: None,
        text: "—".into(),
        unit: String::new(),
        pct: None,
        sub: sub.into(),
    };
    let g0 = s.gpu(0);
    let num = |v: f64, unit: &str, pct: Option<f64>, sub: String| Reading {
        value: Some(v),
        text: format!("{v:.0}"),
        unit: unit.into(),
        pct,
        sub,
    };
    match m {
        Metric::Cpu => {
            let Some(st) = s.state else { return none("") };
            let mut parts = Vec::new();
            if let Some(t) = s.cpu_f("temp") {
                parts.push(format!("{t:.0}°C"));
            }
            if let Some(p) = s.cpu_f("power") {
                parts.push(format!("{p:.0} W"));
            }
            let sub = if parts.is_empty() {
                s.cpu_name().map(cpu_model).unwrap_or_default()
            } else {
                parts.join(" · ")
            };
            let v = st.cpu.total.clamp(0.0, 100.0);
            num(v, "%", Some(v), sub)
        }
        Metric::Gpu => {
            let Some(g) = g0 else { return none("No GPU data") };
            let Some(u) = g["util"].as_f64() else {
                return none(&short_gpu(g["name"].as_str().unwrap_or("GPU")));
            };
            let mut parts = Vec::new();
            if let Some(t) = g["temp"].as_f64() {
                parts.push(format!("{t:.0}°C"));
            }
            if let Some(p) = gpu_power_text(g) {
                parts.push(p);
            }
            let sub = if !parts.is_empty() {
                parts.join(" · ")
            } else if let Some(mm) = gpu_mem(g) {
                format!("{} memory", mem_text(mm))
            } else {
                short_gpu(g["name"].as_str().unwrap_or(""))
            };
            num(u, "%", Some(u.clamp(0.0, 100.0)), sub)
        }
        Metric::Ram => {
            let Some(st) = s.state.filter(|st| st.ram.total > 0) else { return none("") };
            let pct = st.ram.used as f64 / st.ram.total as f64 * 100.0;
            let sub = format!("{} / {} GB", r1(st.ram.used as f64 / GB), (st.ram.total as f64 / GB).round());
            if stat_ram_percent {
                num(pct, "%", Some(pct), sub)
            } else {
                Reading {
                    value: Some(st.ram.used as f64 / GB),
                    text: r1(st.ram.used as f64 / GB),
                    unit: "GB".into(),
                    pct: Some(pct),
                    sub,
                }
            }
        }
        Metric::Swap => {
            let sw = s.x.map(|x| &x["swap"]).filter(|w| w.is_object());
            let Some(sw) = sw else {
                return none("No swap");
            };
            let (u, t) = (sw["used"].as_f64().unwrap_or(0.0), sw["total"].as_f64().unwrap_or(0.0));
            if t <= 0.0 {
                return none("No swap");
            }
            Reading {
                value: Some(u / GB),
                text: r1(u / GB),
                unit: "GB".into(),
                pct: Some(u / t * 100.0),
                sub: format!("{} / {} GB", r1(u / GB), r1(t / GB)),
            }
        }
        Metric::Vram => match g0.and_then(gpu_mem) {
            Some(mm) if mm.2 > 0.0 => {
                let p = (mm.1 / mm.2 * 100.0).clamp(0.0, 100.0);
                num(p, "%", Some(p), mem_text(mm))
            }
            _ => none("No GPU data"),
        },
        Metric::Net | Metric::Down | Metric::Up => {
            let Some(st) = s.state else { return none("") };
            let v = if m == Metric::Up { st.net.up_bps } else { st.net.down_bps }.max(0.0);
            let (text, unit) = split_unit(&format_rate(v));
            let sub = if m == Metric::Net {
                let mut t = format!("Up {}", format_rate(st.net.up_bps.max(0.0)));
                if let Some(ms) = st.ping.ms {
                    t += &format!(" · {ms:.0} ms");
                }
                t
            } else {
                String::new()
            };
            Reading { value: Some(v), text, unit, pct: None, sub }
        }
        Metric::Ping => {
            let Some(st) = s.state else { return none("") };
            match st.ping.ms {
                Some(ms) => Reading {
                    value: Some(ms),
                    text: format!("{ms:.0}"),
                    unit: "ms".into(),
                    pct: None,
                    sub: st.ping.host.clone(),
                },
                None => Reading { sub: st.ping.host.clone(), ..none("") },
            }
        }
        Metric::GpuTemp => {
            let Some(g) = g0 else { return none("No GPU data") };
            let Some(t) = g["temp"].as_f64() else { return none("No temperature data") };
            let mut d = Vec::new();
            if let Some(h) = g["hot_spot"].as_f64() {
                d.push(format!("Hot spot {h:.0}°"));
            }
            if let Some(f) = gpu_fan_text(g) {
                d.push(f);
            }
            if let Some(c) = g["clock"].as_f64() {
                d.push(format!("{c:.0} MHz"));
            }
            num(t, "°C", Some(t.clamp(0.0, 100.0)), if d.is_empty() { "Temperature".into() } else { d.join(" · ") })
        }
        Metric::HotSpot => {
            let Some(h) = g0.and_then(|g| g["hot_spot"].as_f64()) else {
                return none("needs LibreHardwareMonitor");
            };
            let g = g0.unwrap();
            let mut d = Vec::new();
            if let Some(t) = g["temp"].as_f64() {
                d.push(format!("Edge {t:.0}°"));
            }
            if let Some(t) = g["mem_temp"].as_f64() {
                d.push(format!("Memory {t:.0}°"));
            }
            num(h, "°C", Some((h / 110.0 * 100.0).clamp(0.0, 100.0)), d.join(" · "))
        }
        Metric::GpuPower => {
            let Some(g) = g0 else { return none("No GPU data") };
            if let Some(p) = g["power"].as_f64() {
                let lim = g["power_limit"].as_f64().filter(|l| *l > 0.0);
                let sub = lim.map_or(short_gpu(g["name"].as_str().unwrap_or("")), |l| format!("of {l:.0} W limit"));
                num(p, "W", Some((p / lim.unwrap_or(100.0) * 100.0).clamp(0.0, 100.0)), sub)
            } else if let Some(p) = g["power_pct"].as_f64() {
                num(p, "%", Some(p.clamp(0.0, 100.0)), "of the power limit".into())
            } else {
                none("No power data")
            }
        }
        Metric::GpuClock => {
            let Some(c) = g0.and_then(|g| g["clock"].as_f64()) else { return none("No clock data") };
            let sub = g0
                .and_then(|g| g["mem_clock"].as_f64())
                .map(|m| format!("Memory {m:.0} MHz"))
                .unwrap_or_default();
            num(c, "MHz", Some((c / 3000.0 * 100.0).clamp(0.0, 100.0)), sub)
        }
        Metric::CpuTemp => match s.cpu_f("temp") {
            Some(t) => num(t, "°C", Some(t.clamp(0.0, 100.0)), s.cpu_name().map(cpu_model).unwrap_or_default()),
            None => none("needs LibreHardwareMonitor"),
        },
        Metric::CpuPower => match s.cpu_f("power") {
            Some(p) => num(p, "W", Some((p / 150.0 * 100.0).clamp(0.0, 100.0)), s.cpu_name().map(cpu_model).unwrap_or_default()),
            None => none("needs LibreHardwareMonitor"),
        },
        Metric::Disk => {
            let Some(d) = s.state.and_then(|st| st.disks.first()) else { return none("") };
            let p = d.percent.clamp(0.0, 100.0);
            num(p, "%", Some(p), d.name.clone())
        }
    }
}

/// `0` = normal, `1` = warn, `2` = error colour for a reading.
pub fn level(m: Metric, r: &Reading) -> u8 {
    let Some(v) = r.value else { return 0 };
    if let Some((w, e)) = m.hot() {
        return if v > e { 2 } else if v > w { 1 } else { 0 };
    }
    match r.pct {
        Some(p) if m != Metric::GpuClock && p >= 95.0 => 2,
        Some(p) if m != Metric::GpuClock && p >= 85.0 => 1,
        _ => 0,
    }
}

/// Raw history of `m`, oldest first, at most `HISTORY_LEN` samples.
pub fn history(m: Metric, s: &Src) -> Vec<f64> {
    if let Some(k) = m.feed_hist() {
        let v: Vec<f64> = s
            .x
            .and_then(|x| x["hist"][k].as_array())
            .map(|a| a.iter().filter_map(Value::as_f64).collect())
            .unwrap_or_default();
        let skip = v.len().saturating_sub(crate::core::history::HISTORY_LEN);
        return v[skip..].to_vec();
    }
    m.phone_hist()
        .and_then(|o| s.hist.get(o))
        .map(History::to_vec)
        .unwrap_or_default()
}

/// Upper end of the scale of `m` given its history; `floor_bps` is the user's minimum network scale.
pub fn scale(m: Metric, s: &Src, hist: &[f64], floor_bps: f64) -> f64 {
    let peak = hist.iter().cloned().fold(0.0_f64, f64::max);
    match m {
        Metric::Cpu | Metric::Gpu | Metric::Ram | Metric::Swap | Metric::Vram | Metric::Disk => 100.0,
        Metric::GpuTemp | Metric::CpuTemp => 100.0,
        Metric::HotSpot => 110.0,
        Metric::Net | Metric::Down | Metric::Up => nice_rate_max(peak, floor_bps.max(100.0 * 1024.0)),
        Metric::Ping => nice_max(peak, 50.0),
        Metric::GpuPower => {
            let lim = s.gpu(0).and_then(|g| g["power_limit"].as_f64()).filter(|l| *l > 0.0);
            if s.gpu(0).is_some_and(|g| g["power"].as_f64().is_some()) {
                lim.unwrap_or(50.0).max(peak).max(50.0)
            } else {
                100.0
            }
        }
        Metric::GpuClock => (peak.max(1000.0)) * 1.1,
        Metric::CpuPower => peak.max(50.0),
    }
}

/// Scale label for the chart corner.
pub fn scale_text(m: Metric, scale: f64) -> String {
    match m {
        Metric::Cpu | Metric::Gpu | Metric::Ram | Metric::Swap | Metric::Vram | Metric::Disk => "100%".into(),
        Metric::GpuTemp | Metric::CpuTemp | Metric::HotSpot => format!("{scale:.0}°C"),
        Metric::Net | Metric::Down | Metric::Up => format_rate(scale),
        Metric::Ping => format!("{scale:.0} ms"),
        Metric::GpuPower | Metric::CpuPower => format!("{scale:.0} W"),
        Metric::GpuClock => format!("{scale:.0} MHz"),
    }
}

/// Normalised points `0..=1` and the scale used.
pub fn series(m: Metric, s: &Src, floor_bps: f64) -> (Vec<f32>, f64) {
    let h = history(m, s);
    let sc = scale(m, s, &h, floor_bps);
    let pts = h.iter().map(|v| (v / sc).clamp(0.0, 1.0) as f32).collect();
    (pts, sc)
}

/// Option `metric` of a stat / gauge (falls back to CPU for unknown values).
pub fn parse_or_cpu(s: Option<&str>) -> Metric {
    s.and_then(Metric::parse).unwrap_or(Metric::Cpu)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustbox_protocol::{Net, Ping, Ram};
    use serde_json::json;

    fn state() -> State {
        State {
            ev: 1,
            cpu: rustbox_protocol::Cpu { total: 37.6, ..Default::default() },
            ram: Ram { used: 9 << 30, total: 16 << 30, percent: 56.25 },
            net: Net { down_bps: 1_572_864.0, up_bps: 2048.0, ifaces: vec![] },
            ping: Ping { host: "1.1.1.1".into(), ms: Some(14.4) },
            ..State::default()
        }
    }

    fn x() -> Value {
        json!({
            "swap": {"used": 1u64 << 30, "total": 4u64 << 30},
            "cpu": {"name": "AMD Ryzen 9 7950X 16-Core Processor", "temp": 61.0, "power": 88.0},
            "gpus": [{
                "name": "NVIDIA GeForce RTX 3070", "integrated": false, "util": 42.0,
                "vram_used": 2u64 << 30, "vram_total": 8u64 << 30, "temp": 66.0, "hot_spot": 78.0,
                "power": 120.4, "power_limit": 220.0, "clock": 1710.0, "mem_clock": 7000.0, "fan": 35.0
            }, {
                "name": "AMD Radeon(TM) Graphics", "integrated": true, "util": 3.0,
                "vram_used": 100u64 << 20, "vram_total": 512u64 << 20, "shared_used": 1u64 << 30, "shared_total": 8u64 << 30
            }],
            "hist": {"gpu": [1.0, 2.0, 50.0], "gputemp": [60.0, 66.0]}
        })
    }

    fn src<'a>(st: &'a State, x: &'a Value, h: &'a Histories) -> Src<'a> {
        Src { state: Some(st), x: Some(x), hist: h }
    }

    #[test]
    fn parse_options_and_aliases() {
        assert_eq!(Metric::parse("net_down"), Some(Metric::Down));
        assert_eq!(Metric::parse("down"), Some(Metric::Down));
        assert_eq!(Metric::parse("gpupower"), Some(Metric::GpuPower));
        assert_eq!(Metric::parse("nope"), None);
        assert_eq!(parse_or_cpu(Some("bogus")), Metric::Cpu);
        for k in ["cpu", "gpu", "ram", "swap", "vram", "net", "ping", "gputemp", "hotspot", "gpupower", "gpuclock", "cputemp", "cpupower"] {
            assert!(Metric::parse(k).is_some(), "{k}");
        }
    }

    #[test]
    fn readings() {
        let (st, xv, h) = (state(), x(), Histories::default());
        let s = src(&st, &xv, &h);
        let cpu = reading(Metric::Cpu, &s, false);
        assert_eq!((cpu.text.as_str(), cpu.unit.as_str()), ("38", "%"));
        assert_eq!(cpu.sub, "61°C · 88 W");
        let ram = reading(Metric::Ram, &s, false);
        assert_eq!((ram.text.as_str(), ram.unit.as_str(), ram.sub.as_str()), ("9.0", "GB", "9.0 / 16 GB"));
        let ram_tile = reading(Metric::Ram, &s, true);
        assert_eq!((ram_tile.text.as_str(), ram_tile.unit.as_str()), ("56", "%"));
        let gpu = reading(Metric::Gpu, &s, false);
        assert_eq!(gpu.text, "42");
        assert_eq!(gpu.sub, "66°C · 120 W");
        let vram = reading(Metric::Vram, &s, false);
        assert_eq!(vram.text, "25");
        assert_eq!(vram.sub, "2.0 / 8.0 GB");
        let swap = reading(Metric::Swap, &s, false);
        assert_eq!(swap.pct, Some(25.0));
        let net = reading(Metric::Net, &s, false);
        assert_eq!((net.text.as_str(), net.unit.as_str()), ("1.5", "MB/s"));
        assert_eq!(net.sub, "Up 2.0 KB/s · 14 ms");
        assert_eq!(reading(Metric::GpuTemp, &s, false).sub, "Hot spot 78° · Fan 35% · 1710 MHz");
        assert_eq!(reading(Metric::GpuPower, &s, false).sub, "of 220 W limit");
        assert_eq!(reading(Metric::GpuClock, &s, false).sub, "Memory 7000 MHz");
        assert_eq!(reading(Metric::Ping, &s, false).text, "14");
    }

    #[test]
    fn readings_without_data() {
        let h = Histories::default();
        let s = Src { state: None, x: None, hist: &h };
        for m in [Metric::Cpu, Metric::Gpu, Metric::Ram, Metric::Swap, Metric::Vram, Metric::Net, Metric::Ping, Metric::HotSpot, Metric::CpuTemp] {
            let r = reading(m, &s, false);
            assert_eq!((r.value, r.text.as_str()), (None, "—"), "{m:?}");
        }
        assert_eq!(reading(Metric::Gpu, &s, false).sub, "No GPU data");
        assert_eq!(reading(Metric::CpuPower, &s, false).sub, "needs LibreHardwareMonitor");
        let st = state();
        let no_gpu = json!({"gpus": [], "swap": null});
        let s2 = Src { state: Some(&st), x: Some(&no_gpu), hist: &h };
        assert_eq!(reading(Metric::Swap, &s2, false).sub, "No swap");
        assert_eq!(reading(Metric::Cpu, &s2, false).sub, "");
    }

    #[test]
    fn integrated_gpu_memory_adds_shared() {
        let xv = x();
        let (label, used, total) = gpu_mem(&xv["gpus"][1]).unwrap();
        assert_eq!(label, "GPU memory");
        assert_eq!(used as u64, (100u64 << 20) + (1u64 << 30));
        assert_eq!(total as u64, (512u64 << 20) + (8u64 << 30));
        assert_eq!(gpu_mem(&xv["gpus"][0]).unwrap().0, "VRAM");
        assert!(gpu_mem(&json!({})).is_none());
    }

    #[test]
    fn levels() {
        let r = |v: f64, p: Option<f64>| Reading { value: Some(v), text: String::new(), unit: String::new(), pct: p, sub: String::new() };
        assert_eq!(level(Metric::Cpu, &r(50.0, Some(50.0))), 0);
        assert_eq!(level(Metric::Cpu, &r(90.0, Some(90.0))), 1);
        assert_eq!(level(Metric::Ram, &r(97.0, Some(97.0))), 2);
        assert_eq!(level(Metric::GpuTemp, &r(80.0, Some(80.0))), 1);
        assert_eq!(level(Metric::GpuTemp, &r(86.0, Some(86.0))), 2);
        assert_eq!(level(Metric::HotSpot, &r(95.0, Some(86.0))), 1);
        assert_eq!(level(Metric::GpuClock, &r(3000.0, Some(100.0))), 0);
        assert_eq!(level(Metric::Cpu, &Reading { value: None, ..r(0.0, None) }), 0);
    }

    #[test]
    fn series_and_scales() {
        let (st, xv, h) = (state(), x(), Histories::default());
        let s = src(&st, &xv, &h);
        let (p, sc) = series(Metric::Gpu, &s, 0.0);
        assert_eq!(sc, 100.0);
        assert_eq!(p, vec![0.01, 0.02, 0.5]);
        let (_, power_scale) = series(Metric::GpuPower, &s, 0.0);
        assert_eq!(power_scale, 220.0);
        let (_, net_scale) = series(Metric::Down, &s, 0.0);
        assert_eq!(net_scale, 100.0 * 1024.0);
        let (_, floor) = series(Metric::Down, &s, 5.0 * 1024.0 * 1024.0);
        assert!(floor >= 5.0 * 1024.0 * 1024.0);
        assert!(series(Metric::Swap, &s, 0.0).0.is_empty());
        assert_eq!(scale_text(Metric::Ping, 50.0), "50 ms");
        assert_eq!(scale_text(Metric::GpuTemp, 100.0), "100°C");
    }

    #[test]
    fn names() {
        assert_eq!(cpu_model("AMD Ryzen 9 7950X 16-Core Processor"), "Ryzen 9 7950X");
        assert_eq!(cpu_model("12th Gen Intel(R) Core(TM) i7-12700K"), "Core i7-12700K");
        assert_eq!(cpu_model("Intel(R) Core(TM) i7-9700K CPU @ 3.60GHz"), "Core i7-9700K");
        assert_eq!(cpu_model("AMD Ryzen 5 5500U with Radeon Graphics"), "Ryzen 5 5500U");
        assert_eq!(short_gpu("NVIDIA GeForce RTX 3070"), "GeForce RTX 3070");
        assert_eq!(short_gpu("AMD Radeon(TM) Graphics"), "Radeon Graphics");
        assert_eq!(gb_text(12.0 * GB), "12");
        assert_eq!(gb_text(1.5 * GB), "1.5");
    }
}
