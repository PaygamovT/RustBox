//! Monitor brightness: DDC/CI through the Windows monitor configuration API for external monitors
//! and the WMI brightness classes for the built-in panel of a laptop.
//!
//! DDC/CI is slow and now and then a monitor does not answer. So its readings are cached, a
//! monitor that is still connected keeps its last one, and all DDC/CI traffic goes one by one.

use anyhow::Result;

#[derive(Debug, Clone, PartialEq)]
pub struct Monitor {
    /// `ddc:<index>` or `panel`.
    pub id: String,
    pub name: String,
    /// 0..=100
    pub level: u8,
}

impl Monitor {
    pub fn matches(&self, selector: &str) -> bool {
        let selector = selector.trim().to_lowercase();
        selector.is_empty()
            || self.id.eq_ignore_ascii_case(&selector)
            || self.name.to_lowercase().contains(&selector)
    }
}

pub fn list() -> Result<Vec<Monitor>> {
    imp::list()
}

/// Like [`list`], but a list read a moment ago will do (a slider asks many times a second).
pub fn known() -> Result<Vec<Monitor>> {
    imp::known()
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
    use std::sync::{Mutex, MutexGuard};
    use std::time::{Duration, Instant};

    use anyhow::{anyhow, bail, Result};
    use windows::core::{w, BOOL, BSTR, PCWSTR};
    use windows::Win32::Devices::Display::{
        DestroyPhysicalMonitors, GetMonitorBrightness, GetNumberOfPhysicalMonitorsFromHMONITOR,
        GetPhysicalMonitorsFromHMONITOR, SetMonitorBrightness, PHYSICAL_MONITOR,
    };
    use windows::Win32::Foundation::{CloseHandle, LPARAM, RECT};
    use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, HDC, HMONITOR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL,
        RPC_C_IMP_LEVEL_IMPERSONATE,
    };
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_GENERIC_READ, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::System::Wmi::{
        IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
        WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_GENERIC_FLAG_TYPE,
    };

    use super::{from_pct, to_pct, Monitor};

    /// External monitors are read this often; our own changes are known without reading.
    const DDC_EVERY: Duration = Duration::from_secs(20);
    /// A connected monitor that stops answering is forgotten after this many readings.
    const DDC_MISSES: u32 = 6;
    const WMI_WAIT_MS: i32 = 4000;
    /// WMI starts a helper process and searches all displays for every question, so the display
    /// driver is asked directly and only compared with WMI this often.
    const LCD_CHECK_EVERY: Duration = Duration::from_secs(120);

    /// One physical monitor as last read.
    struct Ddc {
        monitor: Monitor,
        misses: u32,
    }

    #[derive(Default)]
    struct State {
        ddc: Vec<Ddc>,
        /// Displays and physical monitors seen by the last reading, answering or not.
        connected: (usize, usize),
        read_at: Option<Instant>,
        /// The last complete list and when it was made.
        list: Option<(Instant, Vec<Monitor>)>,
        /// When WMI last confirmed that [`lcd`] tells the truth on this computer.
        lcd_checked: Option<Instant>,
    }

    static STATE: Mutex<State> = Mutex::new(State { ddc: Vec::new(), connected: (0, 0), read_at: None, list: None, lcd_checked: None });

    fn state() -> MutexGuard<'static, State> {
        STATE.lock().unwrap_or_else(|e| e.into_inner())
    }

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
    fn each_physical(mut f: impl FnMut(usize, &PHYSICAL_MONITOR)) -> usize {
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
        index
    }

    /// `(min, current, max)`; asks twice because a busy monitor drops the first question.
    fn read(m: &PHYSICAL_MONITOR) -> Option<(u32, u32, u32)> {
        for attempt in 0..2 {
            if attempt > 0 {
                std::thread::sleep(Duration::from_millis(60));
            }
            let (mut lo, mut cur, mut hi) = (0u32, 0u32, 0u32);
            let handle = m.hPhysicalMonitor;
            // SAFETY: getter on a live physical monitor handle.
            if unsafe { GetMonitorBrightness(handle, &mut lo, &mut cur, &mut hi) } != 0 && hi > lo {
                return Some((lo, cur, hi));
            }
        }
        None
    }

    fn read_ddc(s: &mut State) {
        let mut found: Vec<(usize, Option<Monitor>)> = Vec::new();
        let displays = handles().len();
        let physical = each_physical(|i, m| {
            let monitor = read(m).map(|(lo, cur, hi)| {
                let desc = m.szPhysicalMonitorDescription;
                let name = String::from_utf16_lossy(&desc).trim_end_matches('\0').to_string();
                Monitor {
                    id: format!("ddc:{i}"),
                    name: if name.is_empty() { format!("Monitor {}", i + 1) } else { name },
                    level: to_pct(cur, lo, hi),
                }
            });
            found.push((i, monitor));
        });
        let connected = (displays, physical);
        if connected != s.connected {
            s.ddc.clear(); // a display was plugged in or out: the numbering may have moved
            s.connected = connected;
        }
        for (i, now) in found {
            let id = format!("ddc:{i}");
            let old = s.ddc.iter().position(|d| d.monitor.id == id);
            match (now, old) {
                (Some(monitor), Some(k)) => s.ddc[k] = Ddc { monitor, misses: 0 },
                (Some(monitor), None) => s.ddc.push(Ddc { monitor, misses: 0 }),
                (None, Some(k)) => s.ddc[k].misses += 1,
                (None, None) => {}
            }
        }
        s.ddc.retain(|d| d.misses < DDC_MISSES);
        s.ddc.sort_by(|a, b| a.monitor.id.cmp(&b.monitor.id));
        s.read_at = Some(Instant::now());
    }

    // -------------------------------------------------------------- built-in panel

    fn wmi() -> Result<IWbemServices> {
        crate::providers::media_input::com::init();
        // SAFETY: standard connection to a local WMI namespace; the proxy needs impersonation.
        unsafe {
            let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let none = BSTR::new();
            let svc = locator.ConnectServer(&BSTR::from("root\\wmi"), &none, &none, &none, 0, &none, None)?;
            CoSetProxyBlanket(
                &svc,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                None,
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )?;
            Ok(svc)
        }
    }

    /// First object of a query; `Ok(None)` also when this PC has no such class (a desktop).
    fn first(svc: &IWbemServices, query: &str) -> Result<Option<IWbemClassObject>> {
        // SAFETY: forward-only query with one slot for one object.
        unsafe {
            let flags = WBEM_GENERIC_FLAG_TYPE(WBEM_FLAG_FORWARD_ONLY.0 | WBEM_FLAG_RETURN_IMMEDIATELY.0);
            let rows = svc.ExecQuery(&BSTR::from("WQL"), &BSTR::from(query), flags, None)?;
            let mut row = [None];
            let mut n = 0;
            let _ = rows.Next(WMI_WAIT_MS, &mut row, &mut n);
            Ok(row[0].take())
        }
    }

    fn property(obj: &IWbemClassObject, name: PCWSTR) -> Result<VARIANT> {
        let mut v = VARIANT::default();
        // SAFETY: getter into an owned variant.
        unsafe { obj.Get(name, 0, &mut v, None, None)? };
        Ok(v)
    }

    /// Brightness of the built-in panel straight from its driver (microseconds instead of WMI's
    /// 100 ms of work). Not every driver keeps it up to date, see [`State::lcd_checked`].
    fn lcd() -> Option<u8> {
        const QUERY_DISPLAY_BRIGHTNESS: u32 = 0x0023_0498; // IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS
        // SAFETY: the device is opened for reading and closed again; the buffer is a local array
        // whose size is passed along.
        unsafe {
            let read = FILE_GENERIC_READ.0;
            let share = FILE_SHARE_READ | FILE_SHARE_WRITE;
            let device =
                CreateFileW(w!(r"\\.\LCD"), read, share, None, OPEN_EXISTING, FILE_ATTRIBUTE_NORMAL, None).ok()?;
            // DISPLAY_BRIGHTNESS { policy, on mains, on battery }
            let mut out = [0u8; 3];
            let mut n = 0u32;
            let ok = DeviceIoControl(
                device,
                QUERY_DISPLAY_BRIGHTNESS,
                None,
                0,
                Some(out.as_mut_ptr().cast()),
                out.len() as u32,
                Some(&mut n),
                None,
            );
            let _ = CloseHandle(device);
            (ok.is_ok() && n == 3).then(|| lcd_level(out))
        }
    }

    pub(super) fn lcd_level([policy, mains, battery]: [u8; 3]) -> u8 {
        if policy == 2 { battery } else { mains }.min(100)
    }

    fn built_in(level: u8) -> Monitor {
        Monitor { id: "panel".into(), name: "Built-in display".into(), level }
    }

    fn panel(s: &mut State) -> Result<Option<Monitor>> {
        if s.lcd_checked.is_some_and(|t| t.elapsed() < LCD_CHECK_EVERY) {
            if let Some(level) = lcd() {
                return Ok(Some(built_in(level)));
            }
        }
        let found = panel_wmi()?;
        let agrees = found.as_ref().is_some_and(|m| lcd() == Some(m.level));
        s.lcd_checked = agrees.then(Instant::now);
        Ok(found)
    }

    fn panel_wmi() -> Result<Option<Monitor>> {
        let svc = wmi()?;
        let Some(row) = first(&svc, "SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active = TRUE")? else {
            return Ok(None);
        };
        let level = u32::try_from(&property(&row, w!("CurrentBrightness"))?)?;
        Ok(Some(built_in(level.min(100) as u8)))
    }

    fn set_panel(level: u8) -> Result<()> {
        let svc = wmi()?;
        let row = first(&svc, "SELECT * FROM WmiMonitorBrightnessMethods WHERE Active = TRUE")?
            .ok_or_else(|| anyhow!("the built-in display is off"))?;
        let path = BSTR::try_from(&property(&row, w!("__PATH"))?)?;
        // SAFETY: the method signature comes from the class itself; both arguments are plain numbers.
        unsafe {
            let mut class = None;
            svc.GetObject(&BSTR::from("WmiMonitorBrightnessMethods"), Default::default(), None, Some(&mut class), None)?;
            let class = class.ok_or_else(|| anyhow!("no brightness class"))?;
            let mut signature = None;
            class.GetMethod(w!("WmiSetBrightness"), 0, &mut signature, std::ptr::null_mut())?;
            let args = signature.ok_or_else(|| anyhow!("no brightness method"))?.SpawnInstance(0)?;
            args.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)?;
            args.Put(w!("Brightness"), 0, &VARIANT::from(level), 0)?;
            svc.ExecMethod(&path, &BSTR::from("WmiSetBrightness"), Default::default(), None, &args, None, None)?;
        }
        Ok(())
    }

    // -------------------------------------------------------------- both

    pub fn list() -> Result<Vec<Monitor>> {
        let mut s = state();
        if s.read_at.is_none_or(|t| t.elapsed() >= DDC_EVERY) || handles().len() != s.connected.0 {
            read_ddc(&mut s);
        }
        let mut out: Vec<Monitor> = Vec::new();
        match panel(&mut s) {
            // first, so that it is there in narrow widgets too
            Ok(p) => out.extend(p),
            // a hiccup of WMI: keep what we knew
            Err(e) => match s.list.as_ref().and_then(|(_, l)| l.iter().find(|m| m.id == "panel")) {
                Some(p) => out.push(p.clone()),
                None if s.ddc.is_empty() => return Err(e),
                None => {}
            },
        }
        out.extend(s.ddc.iter().map(|d| d.monitor.clone()));
        s.list = Some((Instant::now(), out.clone()));
        Ok(out)
    }

    pub fn known() -> Result<Vec<Monitor>> {
        if let Some((_, l)) = state().list.as_ref().filter(|(t, _)| t.elapsed() < Duration::from_secs(10)) {
            return Ok(l.clone());
        }
        list()
    }

    pub fn set(id: &str, level: u8) -> Result<()> {
        // held for the whole change: DDC/CI answers one question at a time
        let mut s = state();
        if id == "panel" {
            set_panel(level)?;
        } else {
            let want: usize = id.strip_prefix("ddc:").and_then(|n| n.parse().ok()).ok_or_else(|| anyhow!("unknown monitor"))?;
            let mut result = None;
            each_physical(|i, m| {
                if i == want {
                    result = Some(match read(m) {
                        None => Err(anyhow!("this monitor does not answer DDC/CI")),
                        // SAFETY: setter on a live physical monitor handle.
                        Some((lo, _, hi)) if unsafe { SetMonitorBrightness(m.hPhysicalMonitor, from_pct(level, lo, hi)) } == 0 => {
                            Err(anyhow!("the monitor refused the brightness"))
                        }
                        Some(_) => Ok(()),
                    });
                }
            });
            match result {
                None => bail!("that monitor is not present"),
                Some(r) => r?,
            }
        }
        for m in s.ddc.iter_mut().map(|d| &mut d.monitor).filter(|m| m.id == id) {
            m.level = level;
        }
        if let Some((_, l)) = &mut s.list {
            l.iter_mut().filter(|m| m.id == id).for_each(|m| m.level = level);
        }
        Ok(())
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
    pub fn known() -> Result<Vec<Monitor>> {
        list()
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

    #[cfg(windows)]
    #[test]
    fn panel_level_follows_the_power_source() {
        assert_eq!(imp::lcd_level([1, 80, 30]), 80, "on mains");
        assert_eq!(imp::lcd_level([2, 80, 30]), 30, "on battery");
        assert_eq!(imp::lcd_level([3, 80, 80]), 80);
    }

    #[test]
    fn monitor_filter_accepts_id_and_name() {
        let panel = Monitor { id: "panel".into(), name: "Built-in display".into(), level: 19 };
        assert!(panel.matches(" PANEL "));
        assert!(panel.matches("built-in"));
        assert!(panel.matches(""));
        assert!(!panel.matches("ddc:1"));
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "requires a Windows laptop with a WMI-controllable built-in screen"]
    fn live_internal_display() {
        for _ in 0..4 {
            let t = std::time::Instant::now();
            println!("{:?} in {:?}", list().expect("enumerate displays"), t.elapsed());
        }
        let monitors = known().expect("known displays");
        let panel = monitors.iter().find(|m| m.id == "panel").expect("internal panel");
        // Exercise the real setter without changing the user's brightness.
        let t = std::time::Instant::now();
        set(&panel.id, panel.level).expect("set current panel brightness");
        println!("set in {:?}", t.elapsed());
        for m in monitors.iter().filter(|m| m.id != "panel") {
            set(&m.id, m.level).expect("set current brightness of an external monitor");
        }
    }
}
