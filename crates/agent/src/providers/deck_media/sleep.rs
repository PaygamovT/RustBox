//! Music sleep timer: after N minutes the player's own volume fades during the last 30 s, the
//! player is paused and its volume is put back. The state machine is pure (`tick` gets the time and a
//! [`Backend`]), the real backend talks to the media session and the per-application volume.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use serde_json::{json, Value};

pub const FADE_S: f64 = 30.0;
pub const MAX_MINUTES: f64 = 360.0;

pub trait Backend {
    /// Current volume (0..1) of the application's audio sessions.
    fn app_volume(&self, app: &str) -> Option<f32>;
    fn set_app_volume(&self, app: &str, v: f32);
    fn pause(&self, player_id: &str);
}

#[derive(Debug, Clone)]
struct Active {
    player_id: String,
    app: String,
    total_s: f64,
    ends: f64,
    /// Volume before the fade began (captured when it starts).
    orig: Option<f32>,
    fading: bool,
}

#[derive(Default)]
pub struct Sleep {
    active: Mutex<Option<Active>>,
}

/// Volume factor (0..=1) with `remaining` seconds left.
pub fn fade_factor(remaining: f64) -> f32 {
    (remaining / FADE_S).clamp(0.0, 1.0) as f32
}

impl Sleep {
    /// Start (or restart) the timer. Minutes are clamped to 1..=360.
    pub fn start(&self, now: f64, minutes: f64, player_id: &str, app: &str, b: &dyn Backend) {
        self.cancel(b);
        let total = minutes.clamp(1.0, MAX_MINUTES) * 60.0;
        *self.active.lock().unwrap_or_else(|e| e.into_inner()) = Some(Active {
            player_id: player_id.into(),
            app: app.into(),
            total_s: total,
            ends: now + total,
            orig: None,
            fading: false,
        });
    }

    /// Stop the timer; a fade in progress is undone.
    pub fn cancel(&self, b: &dyn Backend) {
        let prev = self.active.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(Active { app, orig: Some(v), .. }) = prev {
            b.set_app_volume(&app, v);
        }
    }

    #[cfg(test)]
    pub fn is_active(&self) -> bool {
        self.active.lock().unwrap_or_else(|e| e.into_inner()).is_some()
    }

    /// Advance the timer; returns whether it is still running.
    pub fn tick(&self, now: f64, b: &dyn Backend) -> bool {
        let mut g = self.active.lock().unwrap_or_else(|e| e.into_inner());
        let Some(a) = g.as_mut() else { return false };
        let remaining = a.ends - now;
        if remaining <= 0.0 {
            b.pause(&a.player_id);
            if let Some(v) = a.orig {
                // give the player a moment to stop before the volume returns
                std::thread::sleep(Duration::from_millis(300));
                b.set_app_volume(&a.app, v);
            }
            *g = None;
            return false;
        }
        if remaining <= FADE_S {
            if !a.fading {
                a.fading = true;
                a.orig = b.app_volume(&a.app);
            }
            if let Some(o) = a.orig {
                b.set_app_volume(&a.app, o * fade_factor(remaining));
            }
        }
        true
    }

    pub fn status(&self, now: f64) -> Value {
        match self.active.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
            None => json!({ "active": false }),
            Some(a) => json!({
                "active": true, "remaining_s": (a.ends - now).max(0.0).round(), "total_s": a.total_s,
                "player": a.app, "fading": a.fading,
            }),
        }
    }
}

static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Seconds on the agent's monotonic clock.
pub fn now_s() -> f64 {
    START.get_or_init(Instant::now).elapsed().as_secs_f64()
}

pub static SLEEP: std::sync::OnceLock<Sleep> = std::sync::OnceLock::new();
static RUNNER: AtomicBool = AtomicBool::new(false);

pub fn global() -> &'static Sleep {
    SLEEP.get_or_init(Sleep::default)
}

pub struct Real;

impl Backend for Real {
    fn app_volume(&self, app: &str) -> Option<f32> {
        super::appvol::get(app)
    }
    fn set_app_volume(&self, app: &str, v: f32) {
        super::appvol::set(app, v);
    }
    fn pause(&self, player_id: &str) {
        let _ = super::sessions::control(player_id, "pause");
    }
}

/// Make sure the thread that drives the global timer runs (it ends when the timer does).
pub fn ensure_runner() {
    if RUNNER.swap(true, Ordering::SeqCst) {
        return;
    }
    let spawned = std::thread::Builder::new().name("rustbox-sleep".into()).spawn(|| {
        while global().tick(now_s(), &Real) {
            std::thread::sleep(Duration::from_millis(500));
        }
        RUNNER.store(false, Ordering::SeqCst);
    });
    if spawned.is_err() {
        RUNNER.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Fake {
        vol: RefCell<f32>,
        paused: RefCell<Vec<String>>,
        sets: RefCell<Vec<f32>>,
    }
    impl Backend for Fake {
        fn app_volume(&self, _: &str) -> Option<f32> {
            Some(*self.vol.borrow())
        }
        fn set_app_volume(&self, _: &str, v: f32) {
            *self.vol.borrow_mut() = v;
            self.sets.borrow_mut().push(v);
        }
        fn pause(&self, id: &str) {
            self.paused.borrow_mut().push(id.into());
        }
    }

    #[test]
    fn fade_factor_is_linear_over_the_last_30_seconds() {
        assert_eq!(fade_factor(60.0), 1.0);
        assert_eq!(fade_factor(15.0), 0.5);
        assert_eq!(fade_factor(0.0), 0.0);
        assert_eq!(fade_factor(-3.0), 0.0);
    }

    #[test]
    fn fades_pauses_and_restores() {
        let s = Sleep::default();
        let b = Fake { vol: RefCell::new(0.8), ..Fake::default() };
        s.start(100.0, 1.0, "Spotify.exe", "Spotify", &b); // ends at 160
        assert!(s.tick(120.0, &b), "still before the fade");
        assert!(b.sets.borrow().is_empty());
        assert!(s.tick(145.0, &b)); // 15 s left -> half
        assert!((*b.vol.borrow() - 0.4).abs() < 1e-6);
        assert!(s.status(145.0)["fading"].as_bool().unwrap());
        assert!(!s.tick(160.0, &b), "timer is over");
        assert_eq!(b.paused.borrow().as_slice(), ["Spotify.exe"]);
        assert!((*b.vol.borrow() - 0.8).abs() < 1e-6, "volume restored after the pause");
        assert!(!s.is_active());
    }

    #[test]
    fn cancel_during_fade_restores_the_volume_and_does_not_pause() {
        let s = Sleep::default();
        let b = Fake { vol: RefCell::new(1.0), ..Fake::default() };
        s.start(0.0, 1.0, "p", "P", &b);
        s.tick(50.0, &b);
        assert!(*b.vol.borrow() < 1.0);
        s.cancel(&b);
        assert_eq!(*b.vol.borrow(), 1.0);
        assert!(b.paused.borrow().is_empty());
        assert!(!s.tick(60.0, &b));
    }

    #[test]
    fn minutes_are_clamped() {
        let s = Sleep::default();
        let b = Fake::default();
        s.start(0.0, 100_000.0, "p", "P", &b);
        assert_eq!(s.status(0.0)["total_s"], 360.0 * 60.0);
        s.start(0.0, 0.0, "p", "P", &b);
        assert_eq!(s.status(0.0)["total_s"], 60.0);
    }
}
