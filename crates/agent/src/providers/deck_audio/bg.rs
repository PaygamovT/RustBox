//! Background threads: the level meter (20 frames/s of the default output and microphone) and the
//! ducking loop. Both start on demand when a feed asks and stop by themselves when nobody asks for
//! a few seconds, so nothing runs while no phone looks at a widget.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::model::{ducked, Backend, Flow};
use super::win::com_init;

pub const FPS: u64 = 20;
const IDLE_STOP_MS: u64 = 6000;

fn now_ms() -> u64 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

pub fn clock_ms() -> u64 {
    now_ms()
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- meter

#[derive(Default)]
struct Frames {
    buf: VecDeque<[u8; 4]>,
    total: u64,
    cursor: u64,
    error: Option<String>,
}

struct Meter {
    frames: Mutex<Frames>,
    running: AtomicBool,
    last_request: AtomicU64,
}

fn meter() -> &'static Meter {
    static M: OnceLock<Meter> = OnceLock::new();
    M.get_or_init(|| Meter {
        frames: Mutex::new(Frames::default()),
        running: AtomicBool::new(false),
        last_request: AtomicU64::new(0),
    })
}

fn level(v: f32) -> u8 {
    // a gentle curve so quiet sound is visible
    (v.clamp(0.0, 1.0).sqrt() * 255.0).round() as u8
}

/// Frames `[out left, out right, mic left, mic right]` (0..=255) since the previous call.
pub fn meter_frames(be: &Arc<dyn Backend>) -> anyhow::Result<Vec<[u8; 4]>> {
    let m = meter();
    m.last_request.store(now_ms(), Ordering::SeqCst);
    if !m.running.swap(true, Ordering::SeqCst) {
        lock(&m.frames).error = None;
        let be = be.clone();
        std::thread::Builder::new().name("rustbox-audio-meter".into()).spawn(move || {
            com_init();
            let mut errors = 0;
            while now_ms().saturating_sub(m.last_request.load(Ordering::SeqCst)) < IDLE_STOP_MS {
                let o = be.default_peaks(Flow::Out);
                let i = be.default_peaks(Flow::In);
                let mut f = lock(&m.frames);
                if o.is_err() && i.is_err() {
                    errors += 1;
                    if errors > 20 {
                        f.error = Some("no audio device".into());
                        break;
                    }
                } else {
                    errors = 0;
                    let (o, i) = (o.unwrap_or((0.0, 0.0)), i.unwrap_or((0.0, 0.0)));
                    if f.buf.len() >= 60 {
                        f.buf.pop_front();
                    }
                    f.buf.push_back([level(o.0), level(o.1), level(i.0), level(i.1)]);
                    f.total += 1;
                }
                drop(f);
                std::thread::sleep(Duration::from_millis(1000 / FPS));
            }
            m.running.store(false, Ordering::SeqCst);
        })?;
    }
    let mut f = lock(&m.frames);
    if let Some(e) = f.error.clone() {
        anyhow::bail!("{e}");
    }
    let first = f.total - f.buf.len() as u64;
    if f.cursor < first || f.cursor > f.total {
        f.cursor = first.max(f.total.saturating_sub(FPS));
    }
    let skip = (f.cursor - first) as usize;
    let out: Vec<[u8; 4]> = f.buf.iter().skip(skip).copied().collect();
    f.cursor = f.total;
    Ok(out)
}

// ---------------------------------------------------------------- ducking

#[derive(Default)]
struct Duck {
    /// Original volumes while ducked: `(app, original, ducked value we set)`.
    saved: Vec<(String, u8, u8)>,
    active: bool,
    level: u8,
}

struct DuckRt {
    state: Mutex<Duck>,
    running: AtomicBool,
    last_request: AtomicU64,
    file: Mutex<Option<PathBuf>>,
}

fn duck_rt() -> &'static DuckRt {
    static D: OnceLock<DuckRt> = OnceLock::new();
    D.get_or_init(|| DuckRt {
        state: Mutex::new(Duck::default()),
        running: AtomicBool::new(false),
        last_request: AtomicU64::new(0),
        file: Mutex::new(None),
    })
}

/// Ducked apps written to disk so a crash never leaves them quiet: restored on the next start.
fn persist(path: &Option<PathBuf>, saved: &[(String, u8, u8)]) {
    let Some(p) = path else { return };
    if saved.is_empty() {
        let _ = std::fs::remove_file(p);
    } else {
        let v: Vec<_> = saved.iter().map(|(a, o, d)| serde_json::json!([a, o, d])).collect();
        let _ = std::fs::write(p, serde_json::Value::Array(v).to_string());
    }
}

fn restore_file(be: &dyn Backend, path: &PathBuf) {
    let Ok(text) = std::fs::read_to_string(path) else { return };
    if let Ok(serde_json::Value::Array(v)) = serde_json::from_str(&text) {
        let live = be.sessions().unwrap_or_default();
        for e in v {
            let (Some(a), Some(o), Some(d)) = (e[0].as_str(), e[1].as_u64(), e[2].as_u64()) else { continue };
            // only apps still sitting at the value we set
            if live.iter().any(|s| s.app == a && u64::from(s.volume) == d) {
                let _ = be.set_app_volume(a, o.min(100) as u8);
            }
        }
    }
    let _ = std::fs::remove_file(path);
}

fn release(be: &dyn Backend, d: &mut Duck, file: &Option<PathBuf>) {
    let live = be.sessions().unwrap_or_default();
    for (app, orig, set) in d.saved.drain(..) {
        // an app the user moved meanwhile keeps its new volume
        if live.iter().any(|s| s.app == app && s.volume.abs_diff(set) <= 1) {
            let _ = be.set_app_volume(&app, orig);
        }
    }
    d.active = false;
    persist(file, &[]);
}

/// Ask for ducking at `level` percent; returns `(active, ducked app names)`.
pub fn duck_status(be: &Arc<dyn Backend>, level: u8, dir: &std::path::Path) -> (bool, Vec<String>) {
    let rt = duck_rt();
    rt.last_request.store(now_ms(), Ordering::SeqCst);
    lock(&rt.state).level = level.min(100);
    if !rt.running.swap(true, Ordering::SeqCst) {
        let path = dir.join("audio-duck.json");
        *lock(&rt.file) = Some(path.clone());
        let be = be.clone();
        let spawned = std::thread::Builder::new().name("rustbox-audio-duck".into()).spawn(move || {
            com_init();
            restore_file(be.as_ref(), &path);
            let file = Some(path);
            let (mut loud_since, mut quiet_since): (Option<u64>, u64) = (None, now_ms());
            while now_ms().saturating_sub(rt.last_request.load(Ordering::SeqCst)) < IDLE_STOP_MS {
                let peak = be.default_peaks(Flow::In).map(|p| p.0.max(p.1)).unwrap_or(0.0);
                let t = now_ms();
                if peak > 0.03 {
                    loud_since.get_or_insert(t);
                    quiet_since = t;
                } else {
                    loud_since = None;
                }
                let mut d = lock(&rt.state);
                let want = loud_since.is_some_and(|s| t - s >= 200) || (d.active && t - quiet_since < 1500);
                if want {
                    let live = be.sessions().unwrap_or_default();
                    for s in live {
                        if d.saved.iter().any(|(a, _, _)| *a == s.app) {
                            continue;
                        }
                        let to = ducked(s.volume, d.level);
                        if be.set_app_volume(&s.app, to).is_ok() {
                            d.saved.push((s.app, s.volume, to));
                        }
                    }
                    d.active = true;
                    let snapshot = d.saved.clone();
                    drop(d);
                    persist(&file, &snapshot);
                } else if d.active {
                    release(be.as_ref(), &mut d, &file);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            // idle: never leave anything ducked behind
            let mut d = lock(&rt.state);
            if d.active {
                release(be.as_ref(), &mut d, &file);
            }
            drop(d);
            rt.running.store(false, Ordering::SeqCst);
        });
        if spawned.is_err() {
            rt.running.store(false, Ordering::SeqCst);
        }
    }
    let d = lock(&rt.state);
    (d.active, d.saved.iter().map(|(a, _, _)| a.clone()).collect())
}
