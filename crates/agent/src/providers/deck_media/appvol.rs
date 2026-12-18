//! Per-application volume (Windows audio sessions), found by the player's executable name.

/// Volume (0..1) of the first audio session of the application, if it has one.
pub fn get(app: &str) -> Option<f32> {
    imp::get(app)
}

pub fn set(app: &str, v: f32) {
    imp::set(app, v.clamp(0.0, 1.0));
}

/// Does the executable (file stem) belong to the player `app` (a friendly name like `Spotify`)?
pub fn matches(exe_stem: &str, app: &str) -> bool {
    let (e, a) = (exe_stem.to_ascii_lowercase(), app.trim().to_ascii_lowercase());
    !a.is_empty() && !e.is_empty() && (e.contains(&a) || a.contains(&e))
}

#[cfg(windows)]
mod imp {
    use windows::core::{Interface, PWSTR};
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    use windows::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    use crate::providers::media_input::com;

    fn exe_stem(pid: u32) -> Option<String> {
        // SAFETY: the buffer outlives the call and `len` is its capacity in UTF-16 units.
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
            let file = path.rsplit(['\\', '/']).next()?;
            Some(file.rsplit_once('.').map_or(file, |(s, _)| s).to_string())
        }
    }

    fn volumes(app: &str) -> Vec<ISimpleAudioVolume> {
        com::init();
        let mut out = Vec::new();
        // SAFETY: Core Audio session enumeration with checked results.
        unsafe {
            let Ok(en) = CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL) else { return out };
            let Ok(dev) = en.GetDefaultAudioEndpoint(eRender, eMultimedia) else { return out };
            let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { return out };
            let Ok(list) = mgr.GetSessionEnumerator() else { return out };
            for i in 0..list.GetCount().unwrap_or(0) {
                let Ok(ctl) = list.GetSession(i) else { continue };
                let Ok(c2) = ctl.cast::<IAudioSessionControl2>() else { continue };
                let Ok(pid) = c2.GetProcessId() else { continue };
                if pid == 0 || !exe_stem(pid).is_some_and(|s| super::matches(&s, app)) {
                    continue;
                }
                if let Ok(v) = ctl.cast::<ISimpleAudioVolume>() {
                    out.push(v);
                }
            }
        }
        out
    }

    pub fn get(app: &str) -> Option<f32> {
        // SAFETY: plain getter.
        volumes(app).first().and_then(|v| unsafe { v.GetMasterVolume().ok() })
    }

    pub fn set(app: &str, v: f32) {
        for s in volumes(app) {
            // SAFETY: setter with a null event context.
            unsafe {
                let _ = s.SetMasterVolume(v, std::ptr::null());
            }
        }
    }
}

#[cfg(not(windows))]
mod imp {
    pub fn get(_: &str) -> Option<f32> {
        None
    }
    pub fn set(_: &str, _: f32) {}
}

#[cfg(test)]
mod tests {
    use super::matches;

    #[test]
    fn matches_executables_to_player_names() {
        assert!(matches("Spotify", "Spotify"));
        assert!(matches("chrome", "Chrome"));
        assert!(matches("msedge", "Msedge"));
        assert!(!matches("chrome", "Spotify"));
        assert!(!matches("chrome", ""));
    }
}
