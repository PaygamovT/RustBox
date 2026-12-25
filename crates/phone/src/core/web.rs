//! The panel in a browser: what the page around it lends (clock, time zone, letters of other
//! scripts) and how the two talk. The other side is `crates/editor/assets/panel/panel.js`.

/// Functions of `panel.js`.
mod page {
    #[link(wasm_import_module = "env")]
    extern "C" {
        /// Unix time in milliseconds.
        pub fn rb_now() -> f64;
        /// Minutes the local time is ahead of UTC at this moment.
        pub fn rb_zone(ms: f64) -> f64;
        /// A message for the page, a JSON object.
        pub fn rb_out(text: *const u8, len: usize);
        /// Draw the next frame in so many milliseconds, 0 = with the next refresh.
        pub fn rb_frame(ms: f64);
        /// Size of a line of text: advance, left and top of the ink, its width and height.
        pub fn rb_text_box(text: *const u8, len: usize, px: f32, out: *mut f32);
        /// Coverage of that ink, one byte per pixel.
        pub fn rb_text_ink(text: *const u8, len: usize, px: f32, out: *mut u8);
    }
}

pub fn now_ms() -> i64 {
    // SAFETY: takes and returns numbers.
    unsafe { page::rb_now() as i64 }
}

pub fn zone_minutes(ms: i64) -> i64 {
    // SAFETY: takes and returns numbers.
    unsafe { page::rb_zone(ms as f64) as i64 }
}

pub fn frame_in(ms: f64) {
    // SAFETY: takes a number.
    unsafe { page::rb_frame(ms) }
}

/// Send a message to the page.
pub fn send(message: &serde_json::Value) {
    let text = message.to_string();
    // SAFETY: the page only reads the text during the call.
    unsafe { page::rb_out(text.as_ptr(), text.len()) }
}

/// A line of text as the browser would draw it.
#[derive(Debug, Clone, Copy, Default)]
pub struct TextBox {
    pub advance: f32,
    /// Left edge and top (upwards from the baseline) of the ink.
    pub left: f32,
    pub top: f32,
    pub w: usize,
    pub h: usize,
}

pub fn text_box(text: &str, px: f32) -> TextBox {
    let mut out = [0f32; 5];
    // SAFETY: the page reads the text and writes the five numbers during the call.
    unsafe { page::rb_text_box(text.as_ptr(), text.len(), px, out.as_mut_ptr()) };
    TextBox {
        advance: out[0],
        left: out[1],
        top: out[2],
        w: out[3].clamp(0.0, 4096.0) as usize,
        h: out[4].clamp(0.0, 1024.0) as usize,
    }
}

pub fn text_ink(text: &str, px: f32, size: TextBox) -> Vec<u8> {
    let mut out = vec![0u8; size.w * size.h];
    if !out.is_empty() {
        // SAFETY: the page writes `w * h` bytes, the size it gave for the same text before.
        unsafe { page::rb_text_ink(text.as_ptr(), text.len(), px, out.as_mut_ptr()) };
    }
    out
}

/// The version of `panel.js` this program goes with.
#[no_mangle]
pub extern "C" fn rustbox_crate_version() -> u32 {
    1
}

/// A message of the page. It fills memory it got from miniquad's `allocate_vec_u8`.
///
/// # Safety
/// `text` and `len` are what `allocate_vec_u8` returned and was asked for.
#[no_mangle]
pub unsafe extern "C" fn rb_in(text: *mut u8, len: usize) {
    let bytes = Vec::from_raw_parts(text, len, len);
    if let Err(e) = crate::core::manager::receive(&bytes) {
        send(&serde_json::json!({ "type": "error", "text": e }));
    }
}
