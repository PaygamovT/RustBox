//! Text in big system fonts. macroquad expands every glyph of a font when it loads it, which
//! costs 313 MB for Android's Chinese/Japanese/Korean font. Here the font file is only mapped
//! into memory, and the few strings on the screen are rasterised one by one. In a browser the
//! page draws them.

use std::cell::RefCell;
use std::collections::HashMap;

use macroquad::prelude::*;

#[cfg(not(target_arch = "wasm32"))]
#[path = "glyphs_file.rs"]
mod face;
#[cfg(target_arch = "wasm32")]
#[path = "glyphs_web.rs"]
mod face;
use face::Face;

/// Strings kept as textures; unused ones go first.
const MAX_RUNS: usize = 160;

pub struct GlyphFont {
    face: Face,
    runs: RefCell<HashMap<(String, u16), Run>>,
}

/// A rasterised string: its picture and where it sits relative to the start of the baseline
/// (device pixels, `top` upwards).
struct Run {
    texture: Option<Texture2D>,
    left: f32,
    top: f32,
    used: f64,
}

/// Coverage of a string, one byte per pixel.
#[derive(Debug, PartialEq)]
struct Bitmap {
    w: usize,
    h: usize,
    left: f32,
    top: f32,
    alpha: Vec<u8>,
}

impl GlyphFont {
    /// `index` picks a face of a font collection (the first one when there is no such face).
    pub fn open(path: &str, index: u32) -> Option<Self> {
        Some(GlyphFont {
            face: Face::open(path, index)?,
            runs: RefCell::default(),
        })
    }

    /// Width of `text` at `px` pixels per em.
    pub fn width(&self, text: &str, px: u16) -> f32 {
        self.face.width(text, px)
    }

    /// Height of the drawn part above the baseline.
    pub fn ascent(&self, text: &str, px: u16) -> f32 {
        self.face.ascent(text, px)
    }

    /// Draw with the baseline starting at `(x, y)`; `k` = device pixels per logical pixel.
    pub fn draw(&self, text: &str, x: f32, y: f32, px: u16, k: f32, color: Color) {
        let now = get_time();
        let mut runs = self.runs.borrow_mut();
        let key = (text.to_string(), px);
        if !runs.contains_key(&key) {
            if runs.len() >= MAX_RUNS {
                let mut ages: Vec<f64> = runs.values().map(|r| r.used).collect();
                ages.sort_by(f64::total_cmp);
                let old = ages[ages.len() / 2];
                runs.retain(|_, r| r.used > old);
            }
            let bitmap = self.face.rasterise(text, px);
            let (left, top) = bitmap.as_ref().map_or((0.0, 0.0), |b| (b.left, b.top));
            let texture = bitmap.map(|b| {
                let rgba: Vec<u8> = b.alpha.iter().flat_map(|a| [255, 255, 255, *a]).collect();
                Texture2D::from_rgba8(b.w as u16, b.h as u16, &rgba)
            });
            runs.insert(
                key.clone(),
                Run {
                    texture,
                    left,
                    top,
                    used: now,
                },
            );
        }
        let run = runs.get_mut(&key).expect("inserted above");
        run.used = now;
        if let Some(t) = &run.texture {
            draw_texture_ex(
                t,
                x + run.left / k,
                y - run.top / k,
                color,
                DrawTextureParams {
                    dest_size: Some(vec2(t.width() / k, t.height() / k)),
                    ..Default::default()
                },
            );
        }
    }
}
