//! Pure parts of the deck-audio group: the backend trait, device matching, profile parsing, the
//! emergency-mute / push-to-talk state machines and the equalizer file text. Nothing here touches
//! the operating system, so it is all unit tested.

use anyhow::{anyhow, bail, Result};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Flow {
    Out,
    In,
}

impl Flow {
    pub fn parse(s: &str) -> Option<Flow> {
        match s {
            "out" | "output" => Some(Flow::Out),
            "in" | "input" => Some(Flow::In),
            _ => None,
        }
    }
}

/// Windows audio roles a default device can hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    Console,
    Media,
    Communications,
}

impl Role {
    /// Roles of the widget option `role` (`all` = every role).
    pub fn of_option(s: &str) -> Vec<Role> {
        match s {
            "media" => vec![Role::Media],
            "communications" => vec![Role::Communications],
            "console" => vec![Role::Console],
            _ => vec![Role::Console, Role::Media, Role::Communications],
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dev {
    pub id: String,
    pub name: String,
    pub input: bool,
    /// 0..=100
    pub volume: u8,
    pub muted: bool,
    /// Instantaneous level 0..=100.
    pub peak: u8,
    /// Channel volumes (0..=100) when the device has at least two.
    pub left: Option<u8>,
    pub right: Option<u8>,
    pub is_console: bool,
    pub is_media: bool,
    pub is_comms: bool,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Session {
    /// Program name without `.exe`, lower case is NOT applied (shown as is).
    pub app: String,
    pub volume: u8,
    pub muted: bool,
    pub peak: u8,
}

/// Everything the widgets do to the sound system. Implemented for Windows Core Audio and, in tests,
/// by a fake.
pub trait Backend: Send + Sync {
    fn devices(&self) -> Result<Vec<Dev>>;
    fn set_volume(&self, id: &str, level: u8) -> Result<()>;
    fn set_mute(&self, id: &str, muted: bool) -> Result<()>;
    fn set_balance(&self, id: &str, left: u8, right: u8) -> Result<()>;
    fn set_default(&self, id: &str, roles: &[Role]) -> Result<()>;
    fn sessions(&self) -> Result<Vec<Session>>;
    fn set_app_volume(&self, app: &str, level: u8) -> Result<()>;
    fn set_app_mute(&self, app: &str, muted: bool) -> Result<()>;
    /// Peak of the default device in 0.0..=1.0 per channel (left, right).
    fn default_peaks(&self, flow: Flow) -> Result<(f32, f32)>;
}

/// The device a selector (`id`, or part of the name, any case) names; blank = `None`.
pub fn find<'a>(devs: &'a [Dev], sel: &str) -> Option<&'a Dev> {
    let sel = sel.trim();
    if sel.is_empty() {
        return None;
    }
    let low = sel.to_lowercase();
    devs.iter()
        .find(|d| d.id == sel)
        .or_else(|| devs.iter().find(|d| d.name.to_lowercase() == low))
        .or_else(|| devs.iter().find(|d| d.name.to_lowercase().contains(&low)))
}

/// The device of `flow` a widget addresses: its selector, or the default one when blank.
pub fn pick<'a>(devs: &'a [Dev], flow: Flow, sel: &str) -> Result<&'a Dev> {
    let input = flow == Flow::In;
    let of_flow: Vec<Dev> = devs.iter().filter(|d| d.input == input).cloned().collect();
    if sel.trim().is_empty() {
        return devs
            .iter()
            .filter(|d| d.input == input)
            .find(|d| d.is_console)
            .or_else(|| devs.iter().filter(|d| d.input == input).find(|d| d.is_media))
            .or_else(|| devs.iter().find(|d| d.input == input))
            .ok_or_else(|| anyhow!("no {} device", if input { "input" } else { "output" }));
    }
    let hit = find(&of_flow, sel).map(|d| d.id.clone());
    hit.and_then(|id| devs.iter().find(|d| d.id == id))
        .ok_or_else(|| anyhow!("that device is not present"))
}

/// Does `name` pass a `devices` filter (empty = everything; entries are parts of names)?
pub fn passes_filter(name: &str, filter: &[String]) -> bool {
    let filter: Vec<String> = filter.iter().map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect();
    filter.is_empty() || filter.iter().any(|f| name.to_lowercase().contains(f))
}

/// Application name as the sessions list it, compared the way people type it (`Chrome`, `chrome.exe`).
pub fn same_app(a: &str, b: &str) -> bool {
    fn norm(s: &str) -> String {
        let s = s.trim().to_lowercase();
        s.strip_suffix(".exe").unwrap_or(&s).to_string()
    }
    norm(a) == norm(b)
}

// ---------------------------------------------------------------- profiles

/// One line of the `profiles` option: `Name | out=Speakers | in=Mic | volume=40 | mic=mute | app:spotify=30`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Profile {
    pub name: String,
    pub out: Option<String>,
    pub input: Option<String>,
    pub volume: Option<u8>,
    pub mic_muted: Option<bool>,
    pub apps: Vec<(String, u8)>,
}

pub fn parse_profiles(lines: &[String]) -> Vec<Profile> {
    lines
        .iter()
        .filter_map(|l| {
            let mut parts = l.split('|').map(str::trim);
            let name = parts.next().filter(|n| !n.is_empty())?.to_string();
            let mut p = Profile { name, ..Profile::default() };
            for kv in parts {
                let Some((k, v)) = kv.split_once('=') else { continue };
                let (k, v) = (k.trim().to_lowercase(), v.trim());
                match k.as_str() {
                    "out" | "output" if !v.is_empty() => p.out = Some(v.to_string()),
                    "in" | "input" if !v.is_empty() => p.input = Some(v.to_string()),
                    "volume" => p.volume = v.trim_end_matches('%').parse::<u8>().ok().map(|x| x.min(100)),
                    "mic" => {
                        p.mic_muted = match v.to_lowercase().as_str() {
                            "mute" | "muted" | "off" => Some(true),
                            "open" | "on" | "unmute" => Some(false),
                            _ => None,
                        }
                    }
                    _ => {
                        if let Some(app) = k.strip_prefix("app:") {
                            if let Ok(n) = v.trim_end_matches('%').parse::<u8>() {
                                if !app.trim().is_empty() {
                                    p.apps.push((app.trim().to_string(), n.min(100)));
                                }
                            }
                        }
                    }
                }
            }
            Some(p)
        })
        .collect()
}

// ---------------------------------------------------------------- emergency mute

/// Mute states remembered when the emergency mute was engaged: `(device id, was muted)`.
#[derive(Debug, Default)]
pub struct Panic {
    pub saved: Option<Vec<(String, bool)>>,
}

impl Panic {
    /// Mute everything; remember what was muted before.
    pub fn engage(&mut self, be: &dyn Backend) -> Result<usize> {
        let devs = be.devices()?;
        if self.saved.is_none() {
            self.saved = Some(devs.iter().map(|d| (d.id.clone(), d.muted)).collect());
        }
        let mut n = 0;
        for d in &devs {
            if !d.muted {
                be.set_mute(&d.id, true)?;
                n += 1;
            }
        }
        Ok(n)
    }

    /// Restore the remembered states; without a memory (agent restarted) unmute every device.
    pub fn release(&mut self, be: &dyn Backend) -> Result<usize> {
        let devs = be.devices()?;
        let saved = self.saved.take();
        let mut n = 0;
        for d in &devs {
            let was = match &saved {
                Some(s) => s.iter().find(|(id, _)| *id == d.id).is_some_and(|(_, m)| *m),
                None => false,
            };
            if d.muted && !was {
                be.set_mute(&d.id, false)?;
                n += 1;
            }
        }
        Ok(n)
    }
}

// ---------------------------------------------------------------- push to talk

/// The microphone held open by a push-to-talk press.
#[derive(Debug, Clone, PartialEq)]
pub struct Ptt {
    pub id: String,
    pub was_muted: bool,
    pub deadline_ms: u64,
}

/// A press is dropped after this long without a refresh from the phone (it disconnected).
pub const PTT_HOLD_MS: u64 = 3000;

impl Ptt {
    pub fn down(slot: &mut Option<Ptt>, be: &dyn Backend, id: &str, now_ms: u64) -> Result<()> {
        if let Some(p) = slot.as_mut() {
            if p.id == id {
                p.deadline_ms = now_ms + PTT_HOLD_MS;
                return Ok(());
            }
            bail!("another push to talk is active");
        }
        let d = be
            .devices()?
            .into_iter()
            .find(|d| d.id == id && d.input)
            .ok_or_else(|| anyhow!("that microphone is not present"))?;
        be.set_mute(&d.id, false)?;
        *slot = Some(Ptt {
            id: d.id,
            was_muted: d.muted,
            deadline_ms: now_ms + PTT_HOLD_MS,
        });
        Ok(())
    }

    /// Restore the previous mute state (also used by the watchdog).
    pub fn up(slot: &mut Option<Ptt>, be: &dyn Backend) -> Result<()> {
        if let Some(p) = slot.take() {
            if p.was_muted {
                be.set_mute(&p.id, true)?;
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- equalizer

pub const EQ_FREQS: [u32; 10] = [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000];
pub const EQ_MAX_DB: f64 = 12.0;

/// `Equalizer APO` include file text for the ten gains.
pub fn eq_apo_text(gains: &[f64; 10]) -> String {
    if gains.iter().all(|g| g.abs() < 0.05) {
        return "# RustBox equalizer (flat)\n".to_string();
    }
    let bands: Vec<String> = EQ_FREQS
        .iter()
        .zip(gains)
        .map(|(f, g)| format!("{f} {:.1}", g.clamp(-EQ_MAX_DB, EQ_MAX_DB)))
        .collect();
    format!("# RustBox equalizer\nGraphicEQ: {}\n", bands.join("; "))
}

/// Ducked volume of `orig` (0..=100) at `level` percent.
pub fn ducked(orig: u8, level: u8) -> u8 {
    (u32::from(orig) * u32::from(level.min(100)) / 100) as u8
}

#[cfg(test)]
pub mod fake {
    use std::sync::Mutex;

    use super::*;

    /// In-memory sound system.
    pub struct Fake {
        pub devs: Mutex<Vec<Dev>>,
        pub apps: Mutex<Vec<Session>>,
        pub defaults: Mutex<Vec<(String, Vec<Role>)>>,
    }

    pub fn dev(id: &str, name: &str, input: bool, muted: bool) -> Dev {
        Dev {
            id: id.into(),
            name: name.into(),
            input,
            volume: 50,
            muted,
            left: Some(50),
            right: Some(50),
            is_console: id.ends_with('1'),
            ..Dev::default()
        }
    }

    impl Fake {
        pub fn standard() -> Fake {
            Fake {
                devs: Mutex::new(vec![
                    dev("o1", "Speakers (Realtek)", false, false),
                    dev("o2", "Headphones (USB)", false, true),
                    dev("i1", "Microphone (Realtek)", true, true),
                    dev("i2", "Headset Mic", true, false),
                ]),
                apps: Mutex::new(vec![
                    Session { app: "chrome".into(), volume: 80, muted: false, peak: 0 },
                    Session { app: "spotify".into(), volume: 60, muted: false, peak: 0 },
                ]),
                defaults: Mutex::new(Vec::new()),
            }
        }
        pub fn muted(&self, id: &str) -> bool {
            self.devs.lock().unwrap().iter().find(|d| d.id == id).unwrap().muted
        }
    }

    impl Backend for Fake {
        fn devices(&self) -> Result<Vec<Dev>> {
            Ok(self.devs.lock().unwrap().clone())
        }
        fn set_volume(&self, id: &str, level: u8) -> Result<()> {
            self.devs.lock().unwrap().iter_mut().filter(|d| d.id == id).for_each(|d| d.volume = level);
            Ok(())
        }
        fn set_mute(&self, id: &str, muted: bool) -> Result<()> {
            self.devs.lock().unwrap().iter_mut().filter(|d| d.id == id).for_each(|d| d.muted = muted);
            Ok(())
        }
        fn set_balance(&self, id: &str, l: u8, r: u8) -> Result<()> {
            self.devs.lock().unwrap().iter_mut().filter(|d| d.id == id).for_each(|d| {
                d.left = Some(l);
                d.right = Some(r);
            });
            Ok(())
        }
        fn set_default(&self, id: &str, roles: &[Role]) -> Result<()> {
            self.defaults.lock().unwrap().push((id.into(), roles.to_vec()));
            Ok(())
        }
        fn sessions(&self) -> Result<Vec<Session>> {
            Ok(self.apps.lock().unwrap().clone())
        }
        fn set_app_volume(&self, app: &str, level: u8) -> Result<()> {
            self.apps.lock().unwrap().iter_mut().filter(|s| same_app(&s.app, app)).for_each(|s| s.volume = level);
            Ok(())
        }
        fn set_app_mute(&self, app: &str, muted: bool) -> Result<()> {
            self.apps.lock().unwrap().iter_mut().filter(|s| same_app(&s.app, app)).for_each(|s| s.muted = muted);
            Ok(())
        }
        fn default_peaks(&self, _: Flow) -> Result<(f32, f32)> {
            Ok((0.0, 0.0))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::*;
    use super::*;

    #[test]
    fn finds_by_id_name_and_part() {
        let f = Fake::standard();
        let d = f.devices().unwrap();
        assert_eq!(find(&d, "o2").unwrap().id, "o2");
        assert_eq!(find(&d, "headphones (usb)").unwrap().id, "o2");
        assert_eq!(find(&d, "realtek").unwrap().id, "o1");
        assert!(find(&d, "").is_none());
        assert!(find(&d, "nope").is_none());
    }

    #[test]
    fn pick_respects_flow_and_default() {
        let f = Fake::standard();
        let d = f.devices().unwrap();
        assert_eq!(pick(&d, Flow::Out, "").unwrap().id, "o1");
        assert_eq!(pick(&d, Flow::In, "").unwrap().id, "i1");
        assert_eq!(pick(&d, Flow::In, "realtek").unwrap().id, "i1");
        assert!(pick(&d, Flow::In, "speakers").is_err(), "an output is not a microphone");
    }

    #[test]
    fn filters_and_apps() {
        assert!(passes_filter("Speakers", &[]));
        assert!(passes_filter("Speakers", &["speak".into()]));
        assert!(!passes_filter("Speakers", &["hdmi".into()]));
        assert!(same_app("Chrome.exe", "chrome"));
        assert!(!same_app("chrome", "chromium"));
    }

    #[test]
    fn profile_lines() {
        let p = parse_profiles(&[
            "Headset | out=Headphones | in=Headset Mic | volume=35% | mic=open | app:spotify=30".to_string(),
            "| volume=1".to_string(),
            "Quiet | volume=500 | mic=mute".to_string(),
        ]);
        assert_eq!(p.len(), 2);
        assert_eq!(p[0].out.as_deref(), Some("Headphones"));
        assert_eq!(p[0].input.as_deref(), Some("Headset Mic"));
        assert_eq!(p[0].volume, Some(35));
        assert_eq!(p[0].mic_muted, Some(false));
        assert_eq!(p[0].apps, vec![("spotify".to_string(), 30)]);
        assert_eq!(p[1].volume, None, "out of range numbers are ignored");
        assert_eq!(p[1].mic_muted, Some(true));
    }

    #[test]
    fn panic_mutes_all_and_restores_previous() {
        let f = Fake::standard();
        let mut p = Panic::default();
        assert_eq!(p.engage(&f).unwrap(), 2, "two devices were open");
        assert!(["o1", "o2", "i1", "i2"].iter().all(|i| f.muted(i)));
        assert_eq!(p.engage(&f).unwrap(), 0, "engaging twice keeps the first memory");
        p.release(&f).unwrap();
        assert!(!f.muted("o1") && !f.muted("i2"));
        assert!(f.muted("o2") && f.muted("i1"), "devices muted before stay muted");
    }

    #[test]
    fn panic_release_without_memory_unmutes_everything() {
        let f = Fake::standard();
        Panic::default().release(&f).unwrap();
        assert!(!f.muted("o2") && !f.muted("i1"));
    }

    #[test]
    fn ptt_opens_and_restores() {
        let f = Fake::standard();
        let mut slot = None;
        Ptt::down(&mut slot, &f, "i1", 0).unwrap();
        assert!(!f.muted("i1"));
        Ptt::down(&mut slot, &f, "i1", 1000).unwrap();
        assert_eq!(slot.as_ref().unwrap().deadline_ms, 1000 + PTT_HOLD_MS);
        assert!(Ptt::down(&mut slot, &f, "i2", 1000).is_err());
        Ptt::up(&mut slot, &f).unwrap();
        assert!(f.muted("i1"), "back to muted");
        assert!(slot.is_none());
        assert!(Ptt::down(&mut None, &f, "o1", 0).is_err(), "outputs cannot be push to talk");
    }

    #[test]
    fn eq_text_and_ducking() {
        assert!(eq_apo_text(&[0.0; 10]).contains("flat"));
        let mut g = [0.0; 10];
        g[0] = 30.0;
        g[9] = -3.0;
        let t = eq_apo_text(&g);
        assert!(t.contains("GraphicEQ: 31 12.0; 62 0.0"), "{t}");
        assert!(t.contains("16000 -3.0"));
        assert_eq!(ducked(80, 25), 20);
        assert_eq!(ducked(80, 250), 80);
    }
}
