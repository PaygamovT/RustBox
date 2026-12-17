//! Fonts and text helpers (crisp on high-DPI screens): measure, draw, fit,
//! align, ellipsize, wrap and icon glyphs.

use macroquad::prelude::*;

/// Fonts looked up at run time (nothing is bundled): Android system fonts first,
/// then common desktop ones. Falls back to macroquad's built-in font.
const FONT_CANDIDATES: &[&str] = &[
    "/system/fonts/Roboto-Regular.ttf",
    "/system/fonts/DroidSans.ttf",
    "C:\\Windows\\Fonts\\segoeui.ttf",
    "C:\\Windows\\Fonts\\arial.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/System/Library/Fonts/Supplemental/Arial.ttf",
];

const BOLD_CANDIDATES: &[&str] = &[
    "/system/fonts/Roboto-Bold.ttf",
    "/system/fonts/DroidSans-Bold.ttf",
    "C:\\Windows\\Fonts\\segoeuib.ttf",
    "C:\\Windows\\Fonts\\arialbd.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
];

fn load_first(paths: &[&str]) -> Option<Font> {
    paths.iter().find_map(|p| {
        let bytes = std::fs::read(p).ok()?;
        load_ttf_font_from_bytes(&bytes).ok()
    })
}

/// Fonts with a monochrome symbol/emoji repertoire (first found wins).
const SYMBOL_CANDIDATES: &[&str] = &[
    "/system/fonts/NotoSansSymbols-Regular-Subsetted.ttf",
    "/system/fonts/NotoSansSymbols2-Regular.ttf",
    "C:\\Windows\\Fonts\\seguisym.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
];

pub struct Fonts {
    regular: Option<Font>,
    bold: Option<Font>,
    symbols: Option<Font>,
}

/// Horizontal alignment inside a box.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Weight {
    Regular,
    Bold,
}

impl Fonts {
    pub fn load() -> Self {
        let regular = load_first(FONT_CANDIDATES);
        let bold = load_first(BOLD_CANDIDATES).or_else(|| regular.clone());
        let symbols = load_first(SYMBOL_CANDIDATES).or_else(|| regular.clone());
        Fonts {
            regular,
            bold,
            symbols,
        }
    }

    fn font(&self, w: Weight) -> Option<&Font> {
        match w {
            Weight::Regular => self.regular.as_ref(),
            Weight::Bold => self.bold.as_ref(),
        }
    }

    /// Width of `text` at logical size `size`.
    pub fn width(&self, text: &str, size: f32, w: Weight) -> f32 {
        let k = screen_dpi_scale().max(1.0);
        measure_text(
            text,
            self.font(w),
            (size * k).round().max(1.0) as u16,
            1.0 / k,
        )
        .width
    }

    /// Draw with the baseline at `y`.
    pub fn draw(&self, text: &str, x: f32, y: f32, size: f32, w: Weight, color: Color) {
        let k = screen_dpi_scale().max(1.0);
        draw_text_ex(
            text,
            x,
            y,
            TextParams {
                font: self.font(w),
                font_size: (size * k).round().max(1.0) as u16,
                font_scale: 1.0 / k,
                color,
                ..Default::default()
            },
        );
    }

    /// Largest size `<= max_size` at which `text` fits `max_w`.
    pub fn fit_size(&self, text: &str, max_size: f32, max_w: f32, w: Weight) -> f32 {
        let natural = self.width(text, max_size, w);
        if natural <= max_w || natural <= 0.0 {
            max_size
        } else {
            (max_size * max_w / natural).max(6.0)
        }
    }

    /// Draw text shrunk to fit `max_w`; `anchor_x` 0 = left, 0.5 = centre, 1 = right of `x`.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_fit(
        &self,
        text: &str,
        x: f32,
        y: f32,
        max_size: f32,
        max_w: f32,
        anchor_x: f32,
        w: Weight,
        color: Color,
    ) {
        let size = self.fit_size(text, max_size, max_w, w);
        let width = self.width(text, size, w);
        self.draw(text, x - width * anchor_x, y, size, w, color);
    }

    /// Draw `text` (baseline `y`) aligned inside the horizontal span `x..x+max_w`;
    /// when it is too wide it is cut with an ellipsis (`...`) instead of shrinking.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_aligned(
        &self,
        text: &str,
        x: f32,
        y: f32,
        max_w: f32,
        size: f32,
        align: Align,
        w: Weight,
        color: Color,
    ) {
        let t = self.ellipsize(text, size, max_w, w);
        let width = self.width(&t, size, w);
        let dx = match align {
            Align::Left => 0.0,
            Align::Center => (max_w - width) / 2.0,
            Align::Right => max_w - width,
        };
        self.draw(&t, x + dx.max(0.0), y, size, w, color);
    }

    /// `text` shortened with a trailing `...` so that it fits `max_w` (unchanged when it fits).
    pub fn ellipsize(&self, text: &str, size: f32, max_w: f32, w: Weight) -> String {
        if self.width(text, size, w) <= max_w {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        let (mut lo, mut hi) = (0usize, chars.len());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let cand: String = chars[..mid].iter().collect::<String>() + "...";
            if self.width(&cand, size, w) <= max_w {
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        chars[..lo].iter().collect::<String>() + "..."
    }

    /// Greedy word wrap into lines no wider than `max_w` (words longer than a line are cut).
    pub fn wrap(&self, text: &str, size: f32, max_w: f32, w: Weight) -> Vec<String> {
        let mut lines = Vec::new();
        for para in text.split('\n') {
            let mut cur = String::new();
            for word in para.split_whitespace() {
                let cand = if cur.is_empty() {
                    word.to_string()
                } else {
                    format!("{cur} {word}")
                };
                if self.width(&cand, size, w) <= max_w || cur.is_empty() {
                    cur = cand;
                } else {
                    lines.push(std::mem::take(&mut cur));
                    cur = word.to_string();
                }
            }
            lines.push(cur);
        }
        lines
    }

    /// Draw an icon glyph / emoji centred on `(cx, cy)` using the symbol font
    /// (monochrome; colour emoji are not supported by macroquad's rasteriser).
    pub fn draw_icon(&self, glyph: &str, cx: f32, cy: f32, size: f32, color: Color) {
        let k = screen_dpi_scale().max(1.0);
        let px = (size * k).round().max(1.0) as u16;
        let m = measure_text(glyph, self.symbols.as_ref(), px, 1.0 / k);
        draw_text_ex(
            glyph,
            cx - m.width / 2.0,
            cy + m.offset_y / 2.0 - m.height / 2.0 + m.height * 0.5,
            TextParams {
                font: self.symbols.as_ref(),
                font_size: px,
                font_scale: 1.0 / k,
                color,
                ..Default::default()
            },
        );
    }
}
