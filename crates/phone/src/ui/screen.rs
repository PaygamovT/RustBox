//! Screen metrics in logical pixels.
//!
//! miniquad reports a dpi scale of 1.0 on Android, so without this module everything there is
//! laid out in physical pixels and comes out two to three times too small. The functions below
//! shadow macroquad's functions of the same name: import them instead of the prelude ones.

use macroquad::prelude as mq;
use std::sync::atomic::{AtomicU32, Ordering};

/// Extra scale on top of macroquad's dpi scale (`f32` bits).
static UI_SCALE: AtomicU32 = AtomicU32::new(0x3f80_0000); // 1.0

pub fn set_ui_scale(scale: f32) {
    let s = if scale.is_finite() {
        scale.clamp(0.5, 6.0)
    } else {
        1.0
    };
    UI_SCALE.store(s.to_bits(), Ordering::Relaxed);
}

fn ui_scale() -> f32 {
    f32::from_bits(UI_SCALE.load(Ordering::Relaxed))
}

pub fn screen_width() -> f32 {
    mq::screen_width() / ui_scale()
}

pub fn screen_height() -> f32 {
    mq::screen_height() / ui_scale()
}

/// Physical pixels per logical pixel.
pub fn screen_dpi_scale() -> f32 {
    mq::screen_dpi_scale() * ui_scale()
}

pub fn mouse_position() -> (f32, f32) {
    let (x, y) = mq::mouse_position();
    (x / ui_scale(), y / ui_scale())
}

/// Map logical coordinates to the whole screen; call once per frame before drawing.
pub fn begin_frame() {
    let (w, h) = (screen_width(), screen_height());
    if ui_scale() == 1.0 || w <= 0.0 || h <= 0.0 {
        return;
    }
    mq::set_camera(&mq::Camera2D {
        target: mq::vec2(w / 2.0, h / 2.0),
        zoom: mq::vec2(2.0 / w, 2.0 / h),
        ..Default::default()
    });
}

/// Android's density bucket (dpi / 160).
#[cfg(target_os = "android")]
pub fn device_density() -> f32 {
    use std::os::raw::{c_char, c_int};
    extern "C" {
        fn __system_property_get(name: *const c_char, value: *mut c_char) -> c_int;
    }
    let mut buf = [0u8; 92]; // PROP_VALUE_MAX
                             // SAFETY: the name is NUL-terminated and the buffer has the size bionic requires.
    let n = unsafe {
        __system_property_get(
            c"ro.sf.lcd_density".as_ptr(),
            buf.as_mut_ptr() as *mut c_char,
        )
    };
    let text = std::str::from_utf8(&buf[..n.clamp(0, 91) as usize]).unwrap_or("");
    density_from(text)
}

/// Dpi text to scale; a missing or odd value falls back to a common phone density.
#[cfg_attr(not(target_os = "android"), allow(dead_code))]
fn density_from(text: &str) -> f32 {
    match text.trim().parse::<f32>() {
        Ok(d) if (100.0..=900.0).contains(&d) => d / 160.0,
        _ => 2.625,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn density_parsing() {
        assert_eq!(density_from("440"), 2.75);
        assert_eq!(density_from(""), 2.625);
        assert_eq!(density_from("7"), 2.625);
    }
}
