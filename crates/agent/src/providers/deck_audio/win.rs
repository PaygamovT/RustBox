//! Windows Core Audio implementation of [`Backend`] (other systems answer "not supported").

#[cfg(not(windows))]
use anyhow::{bail, Result};

#[cfg(not(windows))]
use super::model::{Backend, Dev, Flow, Role, Session};

/// Join the multithreaded COM apartment of this thread (errors ignored: it may be set up already).
pub fn com_init() {
    #[cfg(windows)]
    // SAFETY: plain COM initialisation of the current thread.
    unsafe {
        use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

pub struct System;

#[cfg(not(windows))]
impl Backend for System {
    fn devices(&self) -> Result<Vec<Dev>> {
        bail!("audio control is only supported on Windows")
    }
    fn set_volume(&self, _: &str, _: u8) -> Result<()> {
        bail!("audio control is only supported on Windows")
    }
    fn set_mute(&self, _: &str, _: bool) -> Result<()> {
        bail!("audio control is only supported on Windows")
    }
    fn set_balance(&self, _: &str, _: u8, _: u8) -> Result<()> {
        bail!("audio control is only supported on Windows")
    }
    fn set_default(&self, _: &str, _: &[Role]) -> Result<()> {
        bail!("audio control is only supported on Windows")
    }
    fn sessions(&self) -> Result<Vec<Session>> {
        bail!("audio control is only supported on Windows")
    }
    fn set_app_volume(&self, _: &str, _: u8) -> Result<()> {
        bail!("audio control is only supported on Windows")
    }
    fn set_app_mute(&self, _: &str, _: bool) -> Result<()> {
        bail!("audio control is only supported on Windows")
    }
    fn default_peaks(&self, _: Flow) -> Result<(f32, f32)> {
        bail!("audio control is only supported on Windows")
    }
}

#[cfg(windows)]
mod imp {
    use anyhow::{anyhow, Context, Result};
    use windows::core::{Interface, PCWSTR, PWSTR};
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Media::Audio::Endpoints::{IAudioEndpointVolume, IAudioMeterInformation};
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use super::super::model::{Backend, Dev, Flow, Role, Session};
    use super::{com_init, System};

    fn enumerator() -> Result<IMMDeviceEnumerator> {
        com_init();
        // SAFETY: standard Core Audio enumerator creation.
        Ok(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? })
    }

    fn flow_of(f: Flow) -> EDataFlow {
        if f == Flow::In {
            eCapture
        } else {
            eRender
        }
    }

    fn role_of(r: Role) -> ERole {
        match r {
            Role::Console => eConsole,
            Role::Media => eMultimedia,
            Role::Communications => eCommunications,
        }
    }

    fn id_of(d: &IMMDevice) -> Result<String> {
        // SAFETY: GetId returns a CoTaskMem string that is freed right after the copy.
        unsafe {
            let p: PWSTR = d.GetId()?;
            let s = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            Ok(s)
        }
    }

    fn name_of(d: &IMMDevice) -> String {
        // SAFETY: property store read of the friendly name; the string is freed after the copy.
        unsafe {
            let Ok(store) = d.OpenPropertyStore(STGM_READ) else { return String::new() };
            let Ok(pv) = store.GetValue(&PKEY_Device_FriendlyName) else { return String::new() };
            match PropVariantToStringAlloc(&pv) {
                Ok(p) => {
                    let s = p.to_string().unwrap_or_default();
                    CoTaskMemFree(Some(p.0 as *const _));
                    s
                }
                Err(_) => String::new(),
            }
        }
    }

    fn default_id(en: &IMMDeviceEnumerator, flow: EDataFlow, role: ERole) -> Option<String> {
        // SAFETY: plain lookup; a missing default device is an error we turn into None.
        unsafe { en.GetDefaultAudioEndpoint(flow, role).ok().and_then(|d| id_of(&d).ok()) }
    }

    fn pct(v: f32) -> u8 {
        (v * 100.0).round().clamp(0.0, 100.0) as u8
    }

    fn open(id: &str) -> Result<IMMDevice> {
        let en = enumerator()?;
        let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
        // SAFETY: `wide` is NUL terminated and outlives the call.
        unsafe { en.GetDevice(PCWSTR(wide.as_ptr())).map_err(|_| anyhow!("that device is not present")) }
    }

    fn volume_of(d: &IMMDevice) -> Result<IAudioEndpointVolume> {
        // SAFETY: activating the endpoint volume interface.
        unsafe { Ok(d.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)?) }
    }

    fn peak_pair(d: &IMMDevice) -> (f32, f32) {
        // SAFETY: meter interface of the endpoint; the buffer is sized by the reported channel count.
        unsafe {
            let Ok(m) = d.Activate::<IAudioMeterInformation>(CLSCTX_ALL, None) else { return (0.0, 0.0) };
            let n = m.GetMeteringChannelCount().unwrap_or(0) as usize;
            if n >= 2 {
                let mut v = vec![0f32; n];
                if m.GetChannelsPeakValues(&mut v).is_ok() {
                    return (v[0], v[1]);
                }
            }
            let p = m.GetPeakValue().unwrap_or(0.0);
            (p, p)
        }
    }

    impl Backend for System {
        fn devices(&self) -> Result<Vec<Dev>> {
            let en = enumerator()?;
            let mut out = Vec::new();
            for input in [false, true] {
                let flow = flow_of(if input { Flow::In } else { Flow::Out });
                let (c, m, k) = (
                    default_id(&en, flow, eConsole),
                    default_id(&en, flow, eMultimedia),
                    default_id(&en, flow, eCommunications),
                );
                // SAFETY: enumeration of active endpoints and plain getters on them.
                unsafe {
                    let coll = en.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
                    for i in 0..coll.GetCount()? {
                        let Ok(d) = coll.Item(i) else { continue };
                        let Ok(id) = id_of(&d) else { continue };
                        let mut dev = Dev {
                            name: name_of(&d),
                            input,
                            is_console: c.as_deref() == Some(&id),
                            is_media: m.as_deref() == Some(&id),
                            is_comms: k.as_deref() == Some(&id),
                            id,
                            ..Dev::default()
                        };
                        if let Ok(ep) = volume_of(&d) {
                            dev.volume = pct(ep.GetMasterVolumeLevelScalar().unwrap_or(0.0));
                            dev.muted = ep.GetMute().map(|b| b.as_bool()).unwrap_or(false);
                            if ep.GetChannelCount().unwrap_or(0) >= 2 {
                                dev.left = ep.GetChannelVolumeLevelScalar(0).ok().map(pct);
                                dev.right = ep.GetChannelVolumeLevelScalar(1).ok().map(pct);
                            }
                        }
                        let (l, r) = peak_pair(&d);
                        dev.peak = pct(l.max(r));
                        out.push(dev);
                    }
                }
            }
            Ok(out)
        }

        fn set_volume(&self, id: &str, level: u8) -> Result<()> {
            let ep = volume_of(&open(id)?)?;
            // SAFETY: setter with a null event context.
            unsafe { ep.SetMasterVolumeLevelScalar(f32::from(level.min(100)) / 100.0, std::ptr::null())? };
            Ok(())
        }

        fn set_mute(&self, id: &str, muted: bool) -> Result<()> {
            let ep = volume_of(&open(id)?)?;
            // SAFETY: setter with a null event context.
            unsafe { ep.SetMute(muted, std::ptr::null())? };
            Ok(())
        }

        fn set_balance(&self, id: &str, left: u8, right: u8) -> Result<()> {
            let ep = volume_of(&open(id)?)?;
            // SAFETY: channel setters after checking that the device reports two channels.
            unsafe {
                if ep.GetChannelCount()? < 2 {
                    anyhow::bail!("this device has no separate left and right channels");
                }
                ep.SetChannelVolumeLevelScalar(0, f32::from(left.min(100)) / 100.0, std::ptr::null())?;
                ep.SetChannelVolumeLevelScalar(1, f32::from(right.min(100)) / 100.0, std::ptr::null())?;
            }
            Ok(())
        }

        fn set_default(&self, id: &str, roles: &[Role]) -> Result<()> {
            let wide: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
            for r in roles {
                policy::set_default(PCWSTR(wide.as_ptr()), role_of(*r)).context("could not change the default device")?;
            }
            Ok(())
        }

        fn sessions(&self) -> Result<Vec<Session>> {
            let mut out: Vec<Session> = Vec::new();
            for_each_session(|name, vol, peak| {
                // SAFETY: plain getters on the session volume.
                let (v, m) = unsafe { (vol.GetMasterVolume().unwrap_or(0.0), vol.GetMute().map(|b| b.as_bool()).unwrap_or(false)) };
                let p = pct(peak);
                match out.iter_mut().find(|s| s.app == name) {
                    Some(s) => s.peak = s.peak.max(p),
                    None => out.push(Session { app: name.to_string(), volume: pct(v), muted: m, peak: p }),
                }
            })?;
            out.sort_by_key(|a| a.app.to_lowercase());
            Ok(out)
        }

        fn set_app_volume(&self, app: &str, level: u8) -> Result<()> {
            let mut n = 0;
            for_each_session(|name, vol, _| {
                if super::super::model::same_app(name, app) {
                    // SAFETY: setter with a null event context.
                    if unsafe { vol.SetMasterVolume(f32::from(level.min(100)) / 100.0, std::ptr::null()) }.is_ok() {
                        n += 1;
                    }
                }
            })?;
            if n == 0 {
                anyhow::bail!("that application is not playing any more");
            }
            Ok(())
        }

        fn set_app_mute(&self, app: &str, muted: bool) -> Result<()> {
            let mut n = 0;
            for_each_session(|name, vol, _| {
                if super::super::model::same_app(name, app) {
                    // SAFETY: setter with a null event context.
                    if unsafe { vol.SetMute(muted, std::ptr::null()) }.is_ok() {
                        n += 1;
                    }
                }
            })?;
            if n == 0 {
                anyhow::bail!("that application is not playing any more");
            }
            Ok(())
        }

        fn default_peaks(&self, flow: Flow) -> Result<(f32, f32)> {
            let en = enumerator()?;
            // SAFETY: default endpoint lookup, then the meter read.
            let d = unsafe { en.GetDefaultAudioEndpoint(flow_of(flow), eConsole)? };
            Ok(peak_pair(&d))
        }
    }

    /// Program name of a process id (file name without `.exe`).
    fn process_name(pid: u32) -> Option<String> {
        // SAFETY: the handle is closed again; the buffer length is passed in/out as the API requires.
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let mut buf = [0u16; 520];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
            let _ = CloseHandle(h);
            if !ok {
                return None;
            }
            let path = String::from_utf16_lossy(&buf[..len as usize]);
            let file = path.rsplit(['\\', '/']).next()?.to_string();
            Some(file.strip_suffix(".exe").map(str::to_string).unwrap_or(file))
        }
    }

    /// Call `f(app name, session volume, peak)` for every live session of the default output.
    fn for_each_session(mut f: impl FnMut(&str, &ISimpleAudioVolume, f32)) -> Result<()> {
        let en = enumerator()?;
        // SAFETY: session enumeration of the default render device; every interface is a COM smart pointer.
        unsafe {
            let dev = en.GetDefaultAudioEndpoint(eRender, eMultimedia)?;
            let mgr: IAudioSessionManager2 = dev.Activate(CLSCTX_ALL, None)?;
            let list = mgr.GetSessionEnumerator()?;
            for i in 0..list.GetCount()? {
                let Ok(ctl) = list.GetSession(i) else { continue };
                let Ok(c2) = ctl.cast::<IAudioSessionControl2>() else { continue };
                if ctl.GetState().ok() == Some(AudioSessionStateExpired) {
                    continue;
                }
                let name = if c2.IsSystemSoundsSession().is_ok() {
                    "System sounds".to_string()
                } else {
                    match c2.GetProcessId().ok().and_then(process_name) {
                        Some(n) => n,
                        None => continue,
                    }
                };
                let Ok(vol) = ctl.cast::<ISimpleAudioVolume>() else { continue };
                let peak = ctl
                    .cast::<IAudioMeterInformation>()
                    .ok()
                    .and_then(|m| m.GetPeakValue().ok())
                    .unwrap_or(0.0);
                f(&name, &vol, peak);
            }
        }
        Ok(())
    }

    /// `IPolicyConfig::SetDefaultEndpoint` (the undocumented interface every audio switcher uses),
    /// called through its vtable because the interface is not in the `windows` crate.
    mod policy {
        use std::ffi::c_void;

        use windows::core::{Interface, GUID, HRESULT, IUnknown, PCWSTR};
        use windows::Win32::Media::Audio::ERole;
        use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};

        const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
        const IID_POLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
        /// Index of `SetDefaultEndpoint` in the vtable (3 IUnknown slots + 10 methods before it).
        const SET_DEFAULT_SLOT: usize = 13;

        type SetDefault = unsafe extern "system" fn(*mut c_void, PCWSTR, ERole) -> HRESULT;
        type Release = unsafe extern "system" fn(*mut c_void) -> u32;

        pub fn set_default(id: PCWSTR, role: ERole) -> windows::core::Result<()> {
            // SAFETY: the vtable layout of IPolicyConfig is stable since Windows 7; the interface
            // pointer is released exactly once.
            unsafe {
                let unk: IUnknown = CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL)?;
                let mut raw: *mut c_void = std::ptr::null_mut();
                unk.query(&IID_POLICY_CONFIG, &mut raw).ok()?;
                let vtbl = *(raw as *const *const usize);
                let set: SetDefault = std::mem::transmute(*vtbl.add(SET_DEFAULT_SLOT));
                let release: Release = std::mem::transmute(*vtbl.add(2));
                let hr = set(raw, id, role);
                release(raw);
                hr.ok()
            }
        }
    }
}
