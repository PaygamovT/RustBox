//! Font loading and text helpers (crisp on high-DPI screens).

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

pub struct Fonts {
    regular: Option<Font>,
    bold: Option<Font>,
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
        Fonts { regular, bold }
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
}
