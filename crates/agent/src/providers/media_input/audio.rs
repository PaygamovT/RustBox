//! Master volume / mute (Core Audio endpoint) and the loopback capture behind the spectrum.
//!
//! The spectrum feed is sampled once a second (platform minimum), so each sample returns the
//! 20 frames/s computed since the previous sample and the phone plays them back.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::Result;

use super::fft;

/// Frames per second of the spectrum stream.
pub const FPS: usize = 20;
const WINDOW: usize = 2048;
/// The capture thread stops when nobody asked for data for this long.
const IDLE_STOP: Duration = Duration::from_secs(6);

pub struct Volume {
    /// 0..=100
    pub level: u8,
    pub muted: bool,
}

pub fn volume() -> Result<Volume> {
    imp::volume()
}
pub fn set_level(level: u8) -> Result<()> {
    imp::set_level(level.min(100))
}
pub fn set_mute(muted: bool) -> Result<()> {
    imp::set_mute(muted)
}

/// Mono samples of the last ~1.5 s plus how many samples were ever written.
#[derive(Default)]
pub struct Ring {
    pub buf: VecDeque<f32>,
    pub total: u64,
    pub rate: u32,
}

impl Ring {
    pub fn push(&mut self, s: f32) {
        if self.buf.len() >= 96_000 {
            self.buf.pop_front();
        }
        self.buf.push_back(s);
        self.total += 1;
    }

    /// Frames (`bars` values each) for every 1/FPS since `*from` (a `total` position), at most 40.
    pub fn frames_since(&self, from: &mut u64, bars: usize) -> Vec<Vec<u8>> {
        let hop = (self.rate as usize / FPS).max(1) as u64;
        let first = self.total - self.buf.len() as u64;
        let mut out = Vec::new();
        if *from == 0 || *from < first || *from > self.total {
            *from = self.total.saturating_sub(hop);
        }
        let mut pos = *from + hop;
        while pos <= self.total && out.len() < 40 {
            if pos >= first + WINDOW as u64 {
                let end = (pos - first) as usize;
                let win: Vec<f32> = (end - WINDOW..end).map(|i| self.buf[i]).collect();
                out.push(fft::bands(&win, self.rate as f32, bars));
            } else {
                out.push(vec![0; bars]);
            }
            *from = pos;
            pos += hop;
        }
        out
    }
}

pub struct Capture {
    pub ring: Mutex<Ring>,
    pub cursor: Mutex<u64>,
    pub running: AtomicBool,
    pub last_request: AtomicU64,
    pub error: Mutex<Option<String>>,
}

static CAPTURE: std::sync::OnceLock<Arc<Capture>> = std::sync::OnceLock::new();
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

fn now_ms() -> u64 {
    START.get_or_init(Instant::now).elapsed().as_millis() as u64
}

/// Frames captured since the last call (starts the capture thread on demand).
pub fn spectrum_frames(bars: usize) -> Result<Vec<Vec<u8>>> {
    let cap = CAPTURE
        .get_or_init(|| {
            Arc::new(Capture {
                ring: Mutex::new(Ring::default()),
                cursor: Mutex::new(0),
                running: AtomicBool::new(false),
                last_request: AtomicU64::new(0),
                error: Mutex::new(None),
            })
        })
        .clone();
    cap.last_request.store(now_ms() + 1, Ordering::SeqCst);
    if !cap.running.swap(true, Ordering::SeqCst) {
        *cap.error.lock().unwrap_or_else(|e| e.into_inner()) = None;
        let c = cap.clone();
        std::thread::Builder::new()
            .name("rustbox-spectrum".into())
            .spawn(move || {
                let r = imp::capture_loop(&c);
                if let Err(e) = r {
                    *c.error.lock().unwrap_or_else(|e| e.into_inner()) = Some(e.to_string());
                }
                c.running.store(false, Ordering::SeqCst);
            })?;
    }
    if let Some(e) = cap.error.lock().unwrap_or_else(|e| e.into_inner()).clone() {
        anyhow::bail!("{e}");
    }
    let ring = cap.ring.lock().unwrap_or_else(|e| e.into_inner());
    if ring.rate == 0 {
        return Ok(Vec::new()); // device not opened yet
    }
    let mut cur = cap.cursor.lock().unwrap_or_else(|e| e.into_inner());
    Ok(ring.frames_since(&mut cur, bars))
}

/// True while the thread should keep capturing.
pub fn wanted(c: &Capture) -> bool {
    let last = c.last_request.load(Ordering::SeqCst);
    now_ms().saturating_sub(last) < IDLE_STOP.as_millis() as u64
}

#[cfg(windows)]
mod imp {
    use std::time::Duration;

    use anyhow::{anyhow, Result};
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL};

    use super::{wanted, Capture, Volume};
    use crate::providers::media_input::com;

    fn device() -> Result<IMMDevice> {
        com::init();
        // SAFETY: standard Core Audio device lookup.
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            Ok(en.GetDefaultAudioEndpoint(eRender, eMultimedia)?)
        }
    }

    fn endpoint() -> Result<IAudioEndpointVolume> {
        // SAFETY: activating the endpoint volume interface of the default render device.
        unsafe { Ok(device()?.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)?) }
    }

    pub fn volume() -> Result<Volume> {
        let ep = endpoint()?;
        // SAFETY: plain getters.
        unsafe {
            let v = ep.GetMasterVolumeLevelScalar()?;
            let m = ep.GetMute()?.as_bool();
            Ok(Volume {
                level: (v * 100.0).round().clamp(0.0, 100.0) as u8,
                muted: m,
            })
        }
    }

    pub fn set_level(level: u8) -> Result<()> {
        let ep = endpoint()?;
        // SAFETY: setter with a null event context.
        unsafe { ep.SetMasterVolumeLevelScalar(f32::from(level) / 100.0, std::ptr::null())? };
        Ok(())
    }

    pub fn set_mute(muted: bool) -> Result<()> {
        let ep = endpoint()?;
        // SAFETY: setter with a null event context.
        unsafe { ep.SetMute(muted, std::ptr::null())? };
        Ok(())
    }

    pub fn capture_loop(cap: &Capture) -> Result<()> {
        let dev = device()?;
        // SAFETY: the usual WASAPI loopback sequence; every buffer pointer is used only between
        // GetBuffer and ReleaseBuffer and bounded by the frame count the API reports.
        unsafe {
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let fmt = client.GetMixFormat()?;
            let f = *fmt;
            let channels = f.nChannels.max(1) as usize;
            let bits = f.wBitsPerSample;
            let tag = f.wFormatTag;
            let float = tag == 3 || (tag == 0xFFFE && {
                let ext = fmt as *const WAVEFORMATEXTENSIBLE;
                std::ptr::addr_of!((*ext).SubFormat).read_unaligned().data1 == 3
            });
            let rate = f.nSamplesPerSec;
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_LOOPBACK, 10_000_000, 0, fmt, None)?;
            CoTaskMemFree(Some(fmt as *const _));
            let capture: IAudioCaptureClient = client.GetService()?;
            cap.ring.lock().unwrap_or_else(|e| e.into_inner()).rate = rate;
            client.Start()?;
            let mut last_push = std::time::Instant::now();
            let res: Result<()> = (|| {
                while wanted(cap) {
                    let mut got = false;
                    while capture.GetNextPacketSize()? > 0 {
                        let mut data = std::ptr::null_mut();
                        let mut frames = 0u32;
                        let mut flags = 0u32;
                        capture.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                        let n = frames as usize;
                        let silent = flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0;
                        let mut ring = cap.ring.lock().unwrap_or_else(|e| e.into_inner());
                        for i in 0..n {
                            let mut sum = 0.0f32;
                            if !silent {
                                for c in 0..channels {
                                    let idx = i * channels + c;
                                    sum += if float && bits == 32 {
                                        (data as *const f32).add(idx).read_unaligned()
                                    } else if bits == 16 {
                                        f32::from((data as *const i16).add(idx).read_unaligned()) / 32768.0
                                    } else if bits == 32 {
                                        (data as *const i32).add(idx).read_unaligned() as f32 / 2_147_483_648.0
                                    } else {
                                        0.0
                                    };
                                }
                            }
                            ring.push(sum / channels as f32);
                        }
                        drop(ring);
                        capture.ReleaseBuffer(frames)?;
                        got = true;
                        last_push = std::time::Instant::now();
                    }
                    if !got {
                        // nothing is playing: keep the time axis moving with silence
                        let el = last_push.elapsed();
                        if el > Duration::from_millis(40) {
                            let n = (el.as_secs_f64() * f64::from(rate)) as usize;
                            let mut ring = cap.ring.lock().unwrap_or_else(|e| e.into_inner());
                            for _ in 0..n {
                                ring.push(0.0);
                            }
                            last_push = std::time::Instant::now();
                        }
                    }
                    std::thread::sleep(Duration::from_millis(8));
                }
                Ok(())
            })();
            let _ = client.Stop();
            res.map_err(|e| anyhow!("audio capture failed: {e}"))
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use anyhow::{bail, Result};

    use super::{Capture, Volume};

    const NO: &str = "audio is only supported on Windows";
    pub fn volume() -> Result<Volume> {
        let v = crate::hostos::audio::volume()?;
        Ok(Volume { level: v.level, muted: v.muted })
    }
    pub fn set_level(level: u8) -> Result<()> {
        crate::hostos::audio::set_level(level)
    }
    pub fn set_mute(muted: bool) -> Result<()> {
        crate::hostos::audio::set_mute(muted)
    }
    pub fn capture_loop(_: &Capture) -> Result<()> {
        bail!(NO)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_yields_frames_at_fps() {
        let mut r = Ring { rate: 40_000, ..Ring::default() };
        for i in 0..40_000 {
            r.push((i as f32 * 0.05).sin() * 0.4);
        }
        let mut cur = 0;
        let f = r.frames_since(&mut cur, 16);
        assert_eq!(f.len(), 1, "first call starts one hop back");
        for i in 0..20_000 {
            r.push((i as f32 * 0.05).sin() * 0.4);
        }
        let f = r.frames_since(&mut cur, 16);
        assert_eq!(f.len(), 10); // 0.5 s at 20 fps
        assert!(f[0].len() == 16 && f[0].iter().any(|v| *v > 0));
    }
}
