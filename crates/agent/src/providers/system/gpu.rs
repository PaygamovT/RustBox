//! GPU readings. Sources, best first:
//!
//! * `nvidia-smi` (NVIDIA, any OS): load, VRAM, temperature, power, clocks, fan, driver.
//! * Windows DXGI (adapter list, VRAM/shared sizes) + PDH counters (`GPU Engine`, `GPU Adapter
//!   Memory`): load and memory of any vendor (AMD, Intel, NVIDIA), no temperature/power.
//!
//! Everything is optional: a missing value is `None` and the widgets show "—".

use serde::Serialize;

/// One graphics adapter. Memory in bytes.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Gpu {
    pub name: String,
    pub vendor: String,
    pub integrated: bool,
    pub util: Option<f64>,
    pub vram_used: Option<u64>,
    pub vram_total: Option<u64>,
    pub shared_used: Option<u64>,
    pub shared_total: Option<u64>,
    pub temp: Option<f64>,
    pub hot_spot: Option<f64>,
    pub mem_temp: Option<f64>,
    pub power: Option<f64>,
    pub power_limit: Option<f64>,
    pub clock: Option<f64>,
    pub mem_clock: Option<f64>,
    pub fan: Option<f64>,
    pub fan_rpm: Option<f64>,
    pub driver: Option<String>,
    /// Where the numbers come from, e.g. `nvidia-smi` or `dxgi+pdh`.
    pub source: String,
}

pub const NVIDIA_QUERY: &str = "name,utilization.gpu,memory.used,memory.total,temperature.gpu,power.draw,power.limit,clocks.gr,clocks.mem,fan.speed,driver_version";

fn num(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.is_empty() || s.starts_with('[') || s.eq_ignore_ascii_case("n/a") {
        return None;
    }
    s.parse().ok()
}

/// Parses `nvidia-smi --query-gpu=<NVIDIA_QUERY> --format=csv,noheader,nounits`.
pub fn parse_nvidia_csv(text: &str) -> Vec<Gpu> {
    const MIB: f64 = 1024.0 * 1024.0;
    text.lines()
        .filter_map(|line| {
            let f: Vec<&str> = line.split(',').map(str::trim).collect();
            if f.len() < 11 || f[0].is_empty() {
                return None;
            }
            Some(Gpu {
                name: f[0].to_string(),
                vendor: "nvidia".into(),
                util: num(f[1]),
                vram_used: num(f[2]).map(|v| (v * MIB) as u64),
                vram_total: num(f[3]).map(|v| (v * MIB) as u64),
                temp: num(f[4]),
                power: num(f[5]),
                power_limit: num(f[6]),
                clock: num(f[7]),
                mem_clock: num(f[8]),
                fan: num(f[9]),
                driver: Some(f[10].to_string()).filter(|s| !s.is_empty()),
                source: "nvidia-smi".into(),
                ..Gpu::default()
            })
        })
        .collect()
}

/// Runs `nvidia-smi` (None when it is not installed or fails).
pub fn nvidia_smi() -> Option<Vec<Gpu>> {
    use std::process::{Command, Stdio};
    let mut candidates = vec![std::path::PathBuf::from("nvidia-smi")];
    if cfg!(windows) {
        candidates.push(r"C:\Windows\System32\nvidia-smi.exe".into());
        candidates.push(r"C:\Program Files\NVIDIA Corporation\NVSMI\nvidia-smi.exe".into());
    }
    for exe in candidates {
        let mut cmd = Command::new(&exe);
        cmd.args([
            &format!("--query-gpu={NVIDIA_QUERY}"),
            "--format=csv,noheader,nounits",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        if let Ok(out) = cmd.output() {
            if out.status.success() {
                let v = parse_nvidia_csv(&String::from_utf8_lossy(&out.stdout));
                if !v.is_empty() {
                    return Some(v);
                }
            }
        }
    }
    None
}

/// Parses a PDH `GPU Engine` instance name:
/// `pid_123_luid_0x00000000_0x0000F2A1_phys_0_eng_0_engtype_3D` -> (`luid_0x.._0x..`, `3D`).
pub fn parse_engine_instance(name: &str) -> Option<(String, String)> {
    let luid = adapter_key(name)?;
    let ty = name.split("engtype_").nth(1)?.to_string();
    Some((luid, ty))
}

/// `luid_0x00000000_0x0000F2A1` out of any PDH GPU instance name (lower-case).
pub fn adapter_key(name: &str) -> Option<String> {
    let l = name.to_ascii_lowercase();
    let i = l.find("luid_")?;
    let rest = &l[i..];
    let end = rest.find("_phys").unwrap_or(rest.len());
    Some(rest[..end].to_string())
}

/// Task-Manager-like load: per engine type the instances add up, the busiest type wins.
pub fn engine_load<'a>(items: impl IntoIterator<Item = (&'a str, f64)>, luid: &str) -> f64 {
    let mut by_type: std::collections::HashMap<String, f64> = Default::default();
    for (name, v) in items {
        if let Some((l, ty)) = parse_engine_instance(name) {
            if l == luid {
                *by_type.entry(ty).or_default() += v.max(0.0);
            }
        }
    }
    by_type.values().fold(0.0_f64, |a, b| a.max(*b)).min(100.0)
}

pub fn vendor_name(id: u32) -> &'static str {
    match id {
        0x10de => "nvidia",
        0x1002 | 0x1022 => "amd",
        0x8086 => "intel",
        0x106b => "apple",
        _ => "",
    }
}

/// Merges generic adapters with `nvidia-smi` rows: NVIDIA adapters take the richer numbers in order.
pub fn merge_nvidia(mut generic: Vec<Gpu>, nv: Vec<Gpu>) -> Vec<Gpu> {
    let mut nv = nv.into_iter();
    for g in generic.iter_mut().filter(|g| g.vendor == "nvidia") {
        if let Some(n) = nv.next() {
            let (shared_used, shared_total) = (g.shared_used, g.shared_total);
            let integrated = g.integrated;
            *g = Gpu {
                shared_used,
                shared_total,
                integrated,
                source: format!("{}+{}", n.source, g.source),
                ..n
            };
        }
    }
    generic.extend(nv);
    generic
}

#[cfg(windows)]
pub use win::Windows;

#[cfg(windows)]
mod win {
    use super::*;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1};
    use windows::Win32::System::Performance::*;

    struct Adapter {
        key: String,
        name: String,
        vendor: u32,
        dedicated: u64,
        shared: u64,
    }

    /// DXGI adapter list + PDH counter query, kept open between samples.
    pub struct Windows {
        adapters: Vec<Adapter>,
        query: PDH_HQUERY,
        engine: PDH_HCOUNTER,
        dedicated: PDH_HCOUNTER,
        shared: PDH_HCOUNTER,
        warm: bool,
        last_util: std::collections::HashMap<String, f64>,
    }

    // The PDH handles are plain integers owned by this struct and only used under a mutex.
    unsafe impl Send for Windows {}

    fn adapters() -> Vec<Adapter> {
        let mut out = Vec::new();
        unsafe {
            let Ok(f) = CreateDXGIFactory1::<IDXGIFactory1>() else {
                return out;
            };
            let mut i = 0;
            while let Ok(a) = f.EnumAdapters1(i) {
                i += 1;
                let Ok(d) = a.GetDesc1() else { continue };
                if d.Flags & 2 != 0 {
                    continue; // DXGI_ADAPTER_FLAG_SOFTWARE (Basic Render Driver)
                }
                let len = d.Description.iter().position(|c| *c == 0).unwrap_or(128);
                out.push(Adapter {
                    key: format!(
                        "luid_0x{:08x}_0x{:08x}",
                        d.AdapterLuid.HighPart as u32, d.AdapterLuid.LowPart
                    ),
                    name: String::from_utf16_lossy(&d.Description[..len]),
                    vendor: d.VendorId,
                    dedicated: d.DedicatedVideoMemory as u64,
                    shared: d.SharedSystemMemory as u64,
                });
            }
        }
        out
    }

    impl Windows {
        pub fn new() -> Option<Windows> {
            unsafe {
                let mut query = PDH_HQUERY::default();
                if PdhOpenQueryW(PCWSTR::null(), 0, &mut query) != 0 {
                    return None;
                }
                let add = |path: PCWSTR| {
                    let mut c = PDH_HCOUNTER::default();
                    (PdhAddEnglishCounterW(query, path, 0, &mut c) == 0).then_some(c)
                };
                let engine = add(w!("\\GPU Engine(*)\\Utilization Percentage"));
                let dedicated = add(w!("\\GPU Adapter Memory(*)\\Dedicated Usage"));
                let shared = add(w!("\\GPU Adapter Memory(*)\\Shared Usage"));
                let (Some(engine), Some(dedicated), Some(shared)) = (engine, dedicated, shared)
                else {
                    PdhCloseQuery(query);
                    return None;
                };
                Some(Windows {
                    adapters: adapters(),
                    query,
                    engine,
                    dedicated,
                    shared,
                    warm: false,
                    last_util: Default::default(),
                })
            }
        }

        /// All values of a wildcard counter as `(instance name, value)`.
        fn read(&self, counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
            unsafe {
                let (mut size, mut count) = (0u32, 0u32);
                let st = PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, None);
                if st != PDH_MORE_DATA || size == 0 {
                    return Vec::new();
                }
                let mut buf = vec![0u64; (size as usize).div_ceil(8) + 1];
                let ptr = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
                if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(ptr)) != 0 {
                    return Vec::new();
                }
                (0..count as usize)
                    .filter_map(|i| {
                        let it = &*ptr.add(i);
                        if it.FmtValue.CStatus != 0 && it.FmtValue.CStatus != 0x0000_0001 {
                            return None;
                        }
                        let name = it.szName.to_string().ok()?;
                        Some((name, it.FmtValue.Anonymous.doubleValue))
                    })
                    .collect()
            }
        }

        /// One sample. The first call only primes the rate counters and returns the list with `None` load.
        pub fn sample(&mut self) -> Vec<Gpu> {
            unsafe {
                PdhCollectQueryData(self.query);
            }
            let engines = self.read(self.engine);
            let dedicated = self.read(self.dedicated);
            let shared = self.read(self.shared);
            let warm = std::mem::replace(&mut self.warm, true);
            let adapters = std::mem::take(&mut self.adapters);
            let out = adapters
                .iter()
                .map(|a| {
                    let find = |v: &[(String, f64)]| {
                        v.iter()
                            .find(|(n, _)| adapter_key(n).as_deref() == Some(a.key.as_str()))
                            .map(|(_, x)| *x as u64)
                    };
                    let integrated = a.dedicated < (1 << 30);
                    // An empty read (counters being re-enumerated) keeps the previous load.
                    let fresh = (warm && !engines.is_empty())
                        .then(|| engine_load(engines.iter().map(|(n, v)| (n.as_str(), *v)), &a.key));
                    if let Some(u) = fresh {
                        self.last_util.insert(a.key.clone(), u);
                    }
                    let util = fresh.or_else(|| self.last_util.get(&a.key).copied());
                    Gpu {
                        name: a.name.clone(),
                        vendor: vendor_name(a.vendor).into(),
                        integrated,
                        util,
                        vram_used: find(&dedicated),
                        vram_total: Some(a.dedicated),
                        shared_used: find(&shared),
                        shared_total: Some(a.shared),
                        source: "dxgi+pdh".into(),
                        ..Gpu::default()
                    }
                })
                .collect();
            self.adapters = adapters;
            out
        }
    }

    impl Drop for Windows {
        fn drop(&mut self) {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_csv() {
        let csv = "NVIDIA GeForce RTX 3070, 37, 1024, 8192, 61, 120.55, 220.00, 1710, 7001, 45, 552.22\n\
                   Quadro P2200, 5, 300, 5120, 40, [N/A], [N/A], 139, 810, [N/A], 551.00\n";
        let g = parse_nvidia_csv(csv);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].name, "NVIDIA GeForce RTX 3070");
        assert_eq!(g[0].util, Some(37.0));
        assert_eq!(g[0].vram_total, Some(8192 * 1024 * 1024));
        assert_eq!(g[0].power, Some(120.55));
        assert_eq!(g[0].fan, Some(45.0));
        assert_eq!(g[1].power, None);
        assert_eq!(g[1].fan, None);
        assert_eq!(g[1].driver.as_deref(), Some("551.00"));
        assert!(parse_nvidia_csv("garbage\n\n").is_empty());
    }

    #[test]
    fn engine_names() {
        let n = "pid_4412_luid_0x00000000_0x0000F2A1_phys_0_eng_3_engtype_Copy";
        assert_eq!(
            parse_engine_instance(n),
            Some(("luid_0x00000000_0x0000f2a1".into(), "Copy".into()))
        );
        assert_eq!(adapter_key("luid_0x00000000_0x000112AF_phys_0").unwrap(), "luid_0x00000000_0x000112af");
        assert!(parse_engine_instance("total").is_none());
    }

    #[test]
    fn load_sums_per_type_and_takes_busiest() {
        let l = "luid_0x00000000_0x0000f2a1";
        let items = [
            ("pid_1_luid_0x00000000_0x0000F2A1_phys_0_eng_0_engtype_3D", 30.0),
            ("pid_2_luid_0x00000000_0x0000F2A1_phys_0_eng_0_engtype_3D", 25.5),
            ("pid_2_luid_0x00000000_0x0000F2A1_phys_0_eng_5_engtype_Copy", 40.0),
            ("pid_3_luid_0x00000000_0x00001111_phys_0_eng_0_engtype_3D", 99.0),
        ];
        assert!((engine_load(items, l) - 55.5).abs() < 1e-9);
        assert_eq!(engine_load([], l), 0.0);
        let over = [("pid_1_luid_0x00000000_0x0000F2A1_phys_0_eng_0_engtype_3D", 250.0)];
        assert_eq!(engine_load(over, l), 100.0);
    }

    #[test]
    fn merge_keeps_shared_memory_of_generic_adapter() {
        let generic = vec![
            Gpu { name: "AMD Radeon".into(), vendor: "amd".into(), integrated: true, source: "dxgi+pdh".into(), ..Gpu::default() },
            Gpu { name: "RTX".into(), vendor: "nvidia".into(), shared_total: Some(7), source: "dxgi+pdh".into(), ..Gpu::default() },
        ];
        let nv = parse_nvidia_csv("NVIDIA RTX, 10, 100, 200, 50, 10, 100, 1, 2, 3, 551\n");
        let m = merge_nvidia(generic, nv);
        assert_eq!(m.len(), 2);
        assert_eq!(m[1].temp, Some(50.0));
        assert_eq!(m[1].shared_total, Some(7));
        assert_eq!(m[1].source, "nvidia-smi+dxgi+pdh");
        assert_eq!(m[0].temp, None);
    }
}
