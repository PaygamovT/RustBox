//! Letters from a font file, read straight from the mapped file.

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Mutex;

use ab_glyph_rasterizer::{point, Point, Rasterizer};
use ttf_parser::{Face as FontFace, GlyphId, OutlineBuilder};

use super::Bitmap;

pub struct Face {
    face: FontFace<'static>,
    glyphs: RefCell<HashMap<char, (Option<GlyphId>, f32)>>,
}

/// The file stays mapped for the rest of the process (fonts are reloaded when the language or
/// the theme changes, always from the same few files).
fn map(path: &str) -> Option<&'static [u8]> {
    static MAPS: Mutex<Vec<(String, &'static [u8])>> = Mutex::new(Vec::new());
    let mut maps = MAPS.lock().unwrap();
    if let Some((_, bytes)) = maps.iter().find(|(p, _)| p == path) {
        return Some(bytes);
    }
    let file = std::fs::File::open(path).ok()?;
    // SAFETY: a system font, never written to while the system runs.
    let bytes = unsafe { memmap2::Mmap::map(&file) }.ok()?;
    let bytes: &'static [u8] = Box::leak(Box::new(bytes));
    maps.push((path.to_string(), bytes));
    Some(bytes)
}

impl Face {
    /// `index` picks a face of a font collection (the first one when there is no such face).
    pub fn open(path: &str, index: u32) -> Option<Self> {
        let bytes = map(path)?;
        let face = FontFace::parse(bytes, index)
            .or_else(|_| FontFace::parse(bytes, 0))
            .ok()?;
        Some(Face {
            face,
            glyphs: RefCell::default(),
        })
    }

    /// Glyph and advance (in em); characters the font lacks leave a gap.
    fn glyph(&self, c: char) -> (Option<GlyphId>, f32) {
        *self.glyphs.borrow_mut().entry(c).or_insert_with(|| {
            let id = self.face.glyph_index(c);
            let em = f32::from(self.face.units_per_em());
            let advance = id.and_then(|g| self.face.glyph_hor_advance(g));
            (id, advance.map_or(0.5, |a| f32::from(a) / em))
        })
    }

    /// Width of `text` at `px` pixels per em.
    pub fn width(&self, text: &str, px: u16) -> f32 {
        text.chars().map(|c| self.glyph(c).1).sum::<f32>() * f32::from(px)
    }

    /// Height of the drawn part above the baseline.
    pub fn ascent(&self, text: &str, px: u16) -> f32 {
        let k = f32::from(px) / f32::from(self.face.units_per_em());
        text.chars()
            .filter_map(|c| self.face.glyph_bounding_box(self.glyph(c).0?))
            .map(|b| f32::from(b.y_max) * k)
            .fold(0.0, f32::max)
    }

    pub fn rasterise(&self, text: &str, px: u16) -> Option<Bitmap> {
        let k = f32::from(px) / f32::from(self.face.units_per_em());
        // where every glyph starts, and the box around all of them
        let (mut pen, mut placed) = (0.0, Vec::new());
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for c in text.chars() {
            let (id, advance) = self.glyph(c);
            if let Some((id, b)) = id.and_then(|id| Some((id, self.face.glyph_bounding_box(id)?))) {
                x0 = x0.min(pen + f32::from(b.x_min) * k);
                x1 = x1.max(pen + f32::from(b.x_max) * k);
                y0 = y0.min(f32::from(b.y_min) * k);
                y1 = y1.max(f32::from(b.y_max) * k);
                placed.push((id, pen));
            }
            pen += advance * f32::from(px);
        }
        if placed.is_empty() || x1 <= x0 || y1 <= y0 {
            return None;
        }
        let (left, top) = (x0.floor() - 1.0, y1.ceil() + 1.0);
        let w = (x1.ceil() + 1.0 - left).min(4096.0) as usize;
        let h = (top - y0.floor() + 1.0).min(1024.0) as usize;
        let mut pen = Pen {
            raster: Rasterizer::new(w, h),
            k,
            origin: point(0.0, top),
            start: point(0.0, 0.0),
            at: point(0.0, 0.0),
        };
        for (id, x) in placed {
            pen.origin.x = x - left;
            self.face.outline_glyph(id, &mut pen);
        }
        let mut alpha = vec![0u8; w * h];
        pen.raster
            .for_each_pixel(|i, a| alpha[i] = (a.clamp(0.0, 1.0) * 255.0).round() as u8);
        Some(Bitmap {
            w,
            h,
            left,
            top,
            alpha,
        })
    }
}

/// Turns font units (y up) into bitmap pixels (y down).
struct Pen {
    raster: Rasterizer,
    k: f32,
    origin: Point,
    start: Point,
    at: Point,
}

impl Pen {
    fn map(&self, x: f32, y: f32) -> Point {
        point(self.origin.x + x * self.k, self.origin.y - y * self.k)
    }
}

impl OutlineBuilder for Pen {
    fn move_to(&mut self, x: f32, y: f32) {
        self.at = self.map(x, y);
        self.start = self.at;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.map(x, y);
        self.raster.draw_line(self.at, p);
        self.at = p;
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (c, p) = (self.map(x1, y1), self.map(x, y));
        self.raster.draw_quad(self.at, c, p);
        self.at = p;
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (c1, c2, p) = (self.map(x1, y1), self.map(x2, y2), self.map(x, y));
        self.raster.draw_cubic(self.at, c1, c2, p);
        self.at = p;
    }

    fn close(&mut self) {
        self.raster.draw_line(self.at, self.start);
        self.at = self.start;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The bundled font stands in for a system font: every machine has it.
    fn font() -> Face {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/assets/fonts/JetBrainsMono.ttf"
        );
        Face::open(path, 7).expect("a face index beyond the file falls back to the first")
    }

    #[test]
    fn measures_and_rasterises() {
        let f = font();
        let one = f.width("H", 100);
        assert!((55.0..65.0).contains(&one), "{one}");
        assert!((f.width("HHH", 100) - 3.0 * one).abs() < 0.01);
        let b = f.rasterise("HI", 100).unwrap();
        let at = |x: f32, up: f32| b.alpha[(b.top - up) as usize * b.w + (x - b.left) as usize];
        // capital letters stand on the baseline; the middle of the H's bar is solid
        assert!((f.ascent("HI", 100) - 73.0).abs() < 2.0);
        assert_eq!(at(30.0, 36.0), 255);
        assert_eq!(at(30.0, 60.0), 0, "between the stems");
        assert_eq!(at(one + 30.0, 40.0), 255, "the I follows");
        assert!(f.rasterise("  ", 100).is_none());
    }

    #[test]
    fn unknown_characters_leave_a_gap() {
        let f = font();
        assert_eq!(f.width("\u{e123}", 20), 10.0);
        assert!(Face::open("no such file", 0).is_none());
    }
}
