//! Monitor brightness: DDC/CI through the Windows monitor configuration API for external monitors
//! and the WMI brightness classes (via a PowerShell one-liner with fixed text) for laptop panels.

use anyhow::Result;

#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    /// `ddc:<index>` or `panel`.
    pub id: String,
    pub name: String,
    /// 0..=100
    pub level: u8,
}

pub fn list() -> Result<Vec<Monitor>> {
    imp::list()
}

pub fn set(id: &str, level: u8) -> Result<()> {
    imp::set(id, level.min(100))
}

/// Scale a raw value in `min..=max` to a percentage and back.
pub fn to_pct(raw: u32, min: u32, max: u32) -> u8 {
    if max <= min {
        return 0;
    }
    ((raw.saturating_sub(min) as f64 / (max - min) as f64) * 100.0).round().clamp(0.0, 100.0) as u8
}

pub fn from_pct(p: u8, min: u32, max: u32) -> u32 {
    min + ((f64::from(p.min(100)) / 100.0) * (max.saturating_sub(min)) as f64).round() as u32
}

#[cfg(windows)]
mod imp {
    use std::os::windows::process::CommandExt;
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    use anyhow::{anyhow, bail, Result};
    use windows::Win32::Devices::Display::{
        DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
        GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
    };
    use windows::core::BOOL;
    use windows::Win32::Foundation::{LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};

    use super::{from_pct, to_pct, Monitor};

    unsafe extern "system" fn collect(h: HMONITOR, _: HDC, _: *mut RECT, data: LPARAM) -> BOOL {
        // SAFETY: `data` is the address of the Vec passed to EnumDisplayMonitors below.
        let v = unsafe { &mut *(data.0 as *mut Vec<HMONITOR>) };
        v.push(h);
        BOOL(1)
    }

    fn handles() -> Vec<HMONITOR> {
        let mut v: Vec<HMONITOR> = Vec::new();
        // SAFETY: the callback only pushes into `v`, which outlives the call.
        unsafe {
            let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&mut v as *mut _ as isize));
        }
        v
    }

    /// Run `f` over the physical monitors of every display (handles are destroyed afterwards).
    fn each_physical(mut f: impl FnMut(usize, &PHYSICAL_MONITOR)) {
        let mut index = 0;
        for h in handles() {
            // SAFETY: the buffer is sized by the count the API reports; handles are released below.
            unsafe {
                let mut n = 0u32;
                if GetNumberOfPhysicalMonitorsFromHMONITOR(h, &mut n).is_err() || n == 0 {
                    continue;
                }
                let mut arr = vec![PHYSICAL_MONITOR::default(); n as usize];
                if GetPhysicalMonitorsFromHMONITOR(h, &mut arr).is_err() {
                    continue;
                }
                for m in &arr {
                    f(index, m);
                    index += 1;
                }
                let _ = DestroyPhysicalMonitors(&arr);
            }
        }
    }

    fn ps(script: &str) -> Result<String> {
        let mut child = Command::new("powershell.exe")
            .args(["-NoProfile", "-NonInteractive", "-Command", script])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .stdin(Stdio::null())
            .creation_flags(0x0800_0000)
            .spawn()?;
        let start = Instant::now();
        loop {
            if child.try_wait()?.is_some() {
                break;
            }
            if start.elapsed() > Duration::from_secs(7) {
                let _ = child.kill();
                bail!("PowerShell did not answer");
            }
            std::thread::sleep(Duration::from_millis(40));
        }
        let out = child.wait_with_output()?;
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    }

    pub fn list() -> Result<Vec<Monitor>> {
        let mut out = Vec::new();
        each_physical(|i, m| {
            let (mut lo, mut cur, mut hi) = (0u32, 0u32, 0u32);
            // SAFETY: getter on a live physical monitor handle.
            if unsafe { GetMonitorBrightness(m.hPhysicalMonitor, &mut lo, &mut cur, &mut hi) } != 0 {
                let desc = m.szPhysicalMonitorDescription;
                let name = String::from_utf16_lossy(&desc)
                    .trim_end_matches('\0')
                    .to_string();
                out.push(Monitor {
                    id: format!("ddc:{i}"),
                    name: if name.is_empty() { format!("Monitor {}", i + 1) } else { name },
                    level: to_pct(cur, lo, hi),
                });
            }
        });
        if out.is_empty() {
            // laptop panel through WMI
            let v = ps("(Get-CimInstance -Namespace root/wmi -ClassName WmiMonitorBrightness -ErrorAction SilentlyContinue | Select-Object -First 1).CurrentBrightness")?;
            if let Ok(n) = v.parse::<u32>() {
                out.push(Monitor { id: "panel".into(), name: "Built-in display".into(), level: n.min(100) as u8 });
            }
        }
        Ok(out)
    }

    pub fn set(id: &str, level: u8) -> Result<()> {
        if id == "panel" {
            // `level` is a validated integer: nothing user text reaches the script
            ps(&format!(
                "(Get-CimInstance -Namespace root/wmi -ClassName WmiMonitorBrightnessMethods | Select-Object -First 1) | Invoke-CimMethod -MethodName WmiSetBrightness -Arguments @{{Timeout=1;Brightness={level}}} | Out-Null"
            ))?;
            return Ok(());
        }
        let want: usize = id.strip_prefix("ddc:").and_then(|n| n.parse().ok()).ok_or_else(|| anyhow!("unknown monitor"))?;
        let mut result: Option<Result<()>> = None;
        each_physical(|i, m| {
            if i != want {
                return;
            }
            let (mut lo, mut cur, mut hi) = (0u32, 0u32, 0u32);
            // SAFETY: getter then setter on a live physical monitor handle.
            unsafe {
                if GetMonitorBrightness(m.hPhysicalMonitor, &mut lo, &mut cur, &mut hi) == 0 {
                    result = Some(Err(anyhow!("this monitor does not answer DDC/CI")));
                } else if SetMonitorBrightness(m.hPhysicalMonitor, from_pct(level, lo, hi)) == 0 {
                    result = Some(Err(anyhow!("the monitor refused the brightness")));
                } else {
                    result = Some(Ok(()));
                }
            }
        });
        result.unwrap_or_else(|| Err(anyhow!("that monitor is not present")))
    }
}

#[cfg(not(windows))]
mod imp {
    use anyhow::bail;

    use super::*;
    pub fn list() -> Result<Vec<Monitor>> {
        if !cfg!(target_os = "linux") {
            bail!("brightness is only supported on Windows and Linux");
        }
        Ok(crate::hostos::bright::list()?
            .into_iter()
            .map(|p| Monitor { name: format!("Panel {}", p.id), id: p.id, level: p.level })
            .collect())
    }
    pub fn set(id: &str, level: u8) -> Result<()> {
        crate::hostos::bright::set(id, level)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_scaling() {
        assert_eq!(to_pct(50, 0, 100), 50);
        assert_eq!(to_pct(150, 100, 200), 50);
        assert_eq!(to_pct(5, 0, 0), 0);
        assert_eq!(from_pct(50, 100, 200), 150);
        assert_eq!(from_pct(200, 0, 100), 100, "over 100 % is clamped");
        assert_eq!(from_pct(0, 16, 80), 16);
    }
}
