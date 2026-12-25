//! Drawing on demand. The panel stands on a desk all day and mostly shows the same picture, so
//! a frame is drawn only when there is a reason:
//!
//! * a finger is on the screen (or just left it): every display refresh,
//! * something moves: the widget asks for its frame rate with [`want`] while drawing,
//! * new data arrived: soon, but not more than [`DATA_FPS`] times a second,
//! * otherwise once a second, right after the wall clock's second changed.
//!
//! On Android the render loop sleeps between frames (miniquad's blocking event loop) and a small
//! thread wakes it. The desktop preview draws all the time.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Condvar, Mutex};
use std::time::{Duration, Instant};

/// Frames a second while only the data changes.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
const DATA_FPS: f64 = 4.0;
/// Full speed goes on this long after the last touch, for transitions and quick answers.
const AFTER_TOUCH: f64 = 1.5;
/// From this rate on the display's own refresh sets the pace.
const FULL: f32 = 50.0;

/// Highest rate asked for during the current frame (`f32` bits).
static WANTED: AtomicU32 = AtomicU32::new(0);
static PLAN: Mutex<Option<Plan>> = Mutex::new(None);
static CHANGED: Condvar = Condvar::new();

#[derive(Debug, Clone, Copy, PartialEq)]
struct Plan {
    last: Instant,
    next: Instant,
}

/// Called while drawing something that moves: come back in `1 / fps` seconds.
pub fn want(fps: f32) {
    WANTED.fetch_max(fps.max(0.0).to_bits(), Ordering::Relaxed);
}

/// How long the picture may stay: `wanted` frames a second, or until the clock's next second.
fn pause(wanted: f32, since_touch: f64, unix_ms: u64) -> Option<Duration> {
    if wanted >= FULL || since_touch < AFTER_TOUCH {
        return None;
    }
    let second = Duration::from_millis(1000 - unix_ms % 1000 + 5);
    Some(if wanted > 0.0 {
        second.min(Duration::from_millis((1000.0 / wanted) as u64))
    } else {
        second
    })
}

/// New data: draw soon, sharing the frame with whatever else arrives in the meantime.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn data_changed() {
    let now = Instant::now();
    let mut plan = PLAN.lock().unwrap();
    if let Some(p) = plan.as_mut() {
        let soon = now.max(p.last + Duration::from_secs_f64(1.0 / DATA_FPS));
        if soon < p.next {
            p.next = soon;
            CHANGED.notify_one();
        }
    }
}

/// In a browser the page wakes the loop: tell it when.
#[cfg(target_arch = "wasm32")]
pub fn start() {
    crate::core::wake::on_change(|| crate::core::web::frame_in(0.0));
}

/// End of a frame: decide when the next one is due. `since_touch` in seconds.
pub fn frame_done(since_touch: f64) {
    let wanted = f32::from_bits(WANTED.swap(0, Ordering::Relaxed));
    #[cfg(target_arch = "wasm32")]
    {
        let now = crate::core::clock::now_ms().max(0) as u64;
        let wait = pause(wanted, since_touch, now).unwrap_or_default();
        crate::core::web::frame_in(wait.as_secs_f64() * 1000.0);
    }
    let mut plan = PLAN.lock().unwrap();
    let Some(p) = plan.as_mut() else {
        return; // not drawing on demand
    };
    let unix_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as u64);
    let now = Instant::now();
    match pause(wanted, since_touch, unix_ms) {
        Some(d) => {
            p.next = now + d;
            p.last = now;
            CHANGED.notify_one();
        }
        None => {
            p.last = now;
            p.next = now + Duration::from_secs(1);
            drop(plan);
            #[cfg(target_os = "android")]
            wake();
        }
    }
}

/// Start waking the render loop. Call once from the render thread, with
/// `Conf::platform.blocking_event_loop` set.
#[cfg(target_os = "android")]
pub fn start() {
    let now = Instant::now();
    *PLAN.lock().unwrap() = Some(Plan {
        last: now,
        next: now,
    });
    crate::core::wake::on_change(data_changed);
    let ticker = || loop {
        let mut plan = PLAN.lock().unwrap();
        loop {
            let now = Instant::now();
            let p = plan.as_mut().expect("set above");
            if p.next <= now {
                // the frame plans the next one; without a surface there is no frame: ask again
                p.next = now + Duration::from_secs(1);
                break;
            }
            let left = p.next - now;
            plan = CHANGED.wait_timeout(plan, left).unwrap().0;
        }
        drop(plan);
        wake();
    };
    std::thread::Builder::new()
        .name("rustbox-pace".into())
        .spawn(ticker)
        .expect("start the pace thread");
}

/// Ask for a frame, unless the app is in the background: a request without a surface would keep
/// miniquad's loop spinning until the app is opened again.
#[cfg(target_os = "android")]
fn wake() {
    if visible() {
        macroquad::miniquad::window::schedule_update();
    }
}

/// Is the activity's window on the screen?
#[cfg(target_os = "android")]
fn visible() -> bool {
    use macroquad::miniquad::native::android::{attach_jni_env, ACTIVITY};
    // SAFETY: the activity reference is set before the render thread starts and stays valid;
    // the getters only read fields and may be called from any thread. All local references are
    // deleted, which matters because these threads never return to Java.
    unsafe {
        let env = attach_jni_env();
        let f = &**env;
        let get = |object, name: &std::ffi::CStr, signature: &std::ffi::CStr| {
            let class = f.GetObjectClass.unwrap()(env, object);
            let id = f.GetMethodID.unwrap()(env, class, name.as_ptr(), signature.as_ptr());
            f.DeleteLocalRef.unwrap()(env, class);
            id
        };
        let id = get(ACTIVITY, c"getWindow", c"()Landroid/view/Window;");
        let window = f.CallObjectMethod.unwrap()(env, ACTIVITY, id);
        if window.is_null() {
            return true;
        }
        let id = get(window, c"peekDecorView", c"()Landroid/view/View;");
        let view = f.CallObjectMethod.unwrap()(env, window, id);
        f.DeleteLocalRef.unwrap()(env, window);
        if view.is_null() {
            return true;
        }
        let id = get(view, c"getWindowVisibility", c"()I");
        let shown = f.CallIntMethod.unwrap()(env, view, id) == 0;
        f.DeleteLocalRef.unwrap()(env, view);
        shown
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_picture_stays_until_something_happens() {
        // idle: until just after the clock's next second
        assert_eq!(pause(0.0, 99.0, 1_250), Some(Duration::from_millis(755)));
        // an animation, but never past the second
        assert_eq!(pause(10.0, 99.0, 1_250), Some(Duration::from_millis(100)));
        assert_eq!(pause(1.0, 99.0, 1_900), Some(Duration::from_millis(105)));
        // touch and fast transitions run at the display's rate
        assert_eq!(pause(0.0, 0.2, 1_250), None);
        assert_eq!(pause(60.0, 99.0, 1_250), None);
    }

    #[test]
    fn data_shares_frames() {
        let t = Instant::now();
        let far = t + Duration::from_secs(1);
        *PLAN.lock().unwrap() = Some(Plan { last: t, next: far });
        data_changed();
        let p = PLAN.lock().unwrap().unwrap();
        assert!(p.next < far && p.next >= t + Duration::from_millis(249));
        data_changed(); // the same frame shows both
        assert_eq!(PLAN.lock().unwrap().unwrap(), p);
        *PLAN.lock().unwrap() = None;
    }
}
