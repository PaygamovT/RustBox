//! Fonts and text helpers (crisp on high-DPI screens): measure, draw, fit,
//! align, ellipsize, wrap and icon glyphs.

use crate::ui::screen::screen_dpi_scale;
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

/// Nearest-neighbour sampling drops thin glyphs (`'`, `I`, `|`) that land between two pixels.
fn load_font(bytes: &[u8]) -> Option<Font> {
    let mut f = load_ttf_font_from_bytes(bytes).ok()?;
    f.set_filter(FilterMode::Linear);
    Some(f)
}

/// Colour emoji cannot be rasterised here; leave them out instead of drawing empty boxes.
fn printable(text: &str) -> std::borrow::Cow<'_, str> {
    let emoji = |c: char| matches!(c as u32, 0x1f000..=0x1faff | 0xfe00..=0xfe0f | 0x200d);
    if text.contains(emoji) {
        text.replace(emoji, "").trim().to_string().into()
    } else {
        text.into()
    }
}

fn load_first(paths: &[&str]) -> Option<Font> {
    paths.iter().find_map(|p| {
        let bytes = std::fs::read(p).ok()?;
        load_font(&bytes)
    })
}

/// Fonts with a monochrome symbol/emoji repertoire (first found wins).
const SYMBOL_CANDIDATES: &[&str] = &[
    "/system/fonts/NotoSansSymbols-Regular-Subsetted.ttf",
    "/system/fonts/NotoSansSymbols2-Regular.ttf",
    "C:\\Windows\\Fonts\\seguisym.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
];

/// Symbols the first Android font lacks (`⚡`, `❄`).
const SYMBOL2_CANDIDATES: &[&str] = &["/system/fonts/NotoSansSymbols-Regular-Subsetted2.ttf"];

/// How an icon is drawn on Android, whose only emoji font is a colour one (not rasterisable).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Icon {
    /// In the main symbol font.
    Font,
    /// In the second symbol font.
    Font2,
    Moon,
    Power,
    Screen,
    Lock,
    Clipboard,
    /// Replaced by a gear.
    Gear,
    /// No picture: leave the space empty rather than show an empty box.
    Missing,
}

fn android_icon(glyph: &str) -> Icon {
    match glyph.chars().next().map_or(0, |c| c as u32) {
        0x26a1 | 0x2744 => Icon::Font2,
        0x1f319 => Icon::Moon,
        0x23fb => Icon::Power,
        0x1f4bb | 0x1f5a5 => Icon::Screen,
        0x1f512 => Icon::Lock,
        0x1f4cb => Icon::Clipboard,
        0x1f6e0 | 0x1f419 => Icon::Gear,
        0x1f000.. => Icon::Missing,
        _ => Icon::Font,
    }
}

/// Bundled monospace fonts (SIL Open Font License, see `assets/fonts/OFL-*.txt`).
const JETBRAINS: &[u8] = include_bytes!("../../assets/fonts/JetBrainsMono.ttf");
const SHARETECH: &[u8] = include_bytes!("../../assets/fonts/ShareTechMono-Regular.ttf");
const VT323: &[u8] = include_bytes!("../../assets/fonts/VT323-Regular.ttf");

/// Fonts for scripts the bundled ones lack (CJK, Arabic), by language: system fonts only.
fn script_candidates(lang: &str) -> &'static [&'static str] {
    match lang {
        "ja" => &[
            "/system/fonts/NotoSansCJK-Regular.ttc",
            "/system/fonts/NotoSansJP-Regular.otf",
            "/system/fonts/SourceHanSansJP-Regular.otf",
            "C:\\Windows\\Fonts\\YuGothM.ttc",
            "C:\\Windows\\Fonts\\meiryo.ttc",
            "C:\\Windows\\Fonts\\msgothic.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        ],
        "ko" => &[
            "/system/fonts/NotoSansCJK-Regular.ttc",
            "/system/fonts/NotoSansKR-Regular.otf",
            "/system/fonts/SourceHanSansKR-Regular.otf",
            "C:\\Windows\\Fonts\\malgun.ttf",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        ],
        "zh" => &[
            "/system/fonts/NotoSansCJK-Regular.ttc",
            "/system/fonts/NotoSansSC-Regular.otf",
            "/system/fonts/SourceHanSansCN-Regular.otf",
            "/system/fonts/DroidSansFallback.ttf",
            "C:\\Windows\\Fonts\\msyh.ttc",
            "C:\\Windows\\Fonts\\simsun.ttc",
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
        ],
        "ar" => &[
            "/system/fonts/NotoNaskhArabic-Regular.ttf",
            "/system/fonts/NotoNaskhArabicUI-Regular.ttf",
            "C:\\Windows\\Fonts\\segoeui.ttf",
            "C:\\Windows\\Fonts\\arial.ttf",
        ],
        _ => &[],
    }
}

/// Does a bundled font cover every character? (Latin, Cyrillic, Greek and general punctuation.)
fn bundled_covers(text: &str) -> bool {
    text.chars().all(|c| {
        let u = c as u32;
        u < 0x250
            || (0x370..=0x4ff).contains(&u)
            || (0x2000..=0x206f).contains(&u)
            || (0x20a0..=0x20cf).contains(&u)
    })
}

/// Characters that need the script font (Arabic and friends, CJK, kana, Hangul).
fn needs_script(text: &str) -> bool {
    text.chars().any(|c| {
        let u = c as u32;
        (0x590..0x2000).contains(&u) || u >= 0x2e80
    })
}

pub struct Fonts {
    regular: Option<Font>,
    bold: Option<Font>,
    symbols: Option<Font>,
    symbols2: Option<Font>,
    /// The system has no real bold face (variable fonts load at regular weight): thicken it.
    fake_bold: bool,
    /// The font the user picked (`None` = system).
    bundled: Option<Font>,
    /// System font for the language's script (CJK / Arabic).
    script: Option<Font>,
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
        Self::load_with("system", "en")
    }

    /// `font`: `system`, `jetbrains`, `sharetech` or `vt323`; `lang` picks the script fallback.
    pub fn load_with(font: &str, lang: &str) -> Self {
        let regular = load_first(FONT_CANDIDATES);
        let bold = load_first(BOLD_CANDIDATES).or_else(|| regular.clone());
        let symbols = load_first(SYMBOL_CANDIDATES).or_else(|| regular.clone());
        let symbols2 = load_first(SYMBOL2_CANDIDATES);
        let probe = |f: &Option<Font>| measure_text("Wmag08", f.as_ref(), 64, 1.0).width;
        let fake_bold = regular.is_some() && probe(&regular) == probe(&bold);
        let bytes = match font {
            "jetbrains" => Some(JETBRAINS),
            "sharetech" => Some(SHARETECH),
            "vt323" => Some(VT323),
            _ => None,
        };
        let bundled = bytes.and_then(load_font);
        let script = load_first(script_candidates(lang));
        Fonts {
            regular,
            bold,
            symbols,
            symbols2,
            fake_bold,
            bundled,
            script,
        }
    }

    fn font(&self, w: Weight, text: &str) -> Option<&Font> {
        if self.script.is_some() && needs_script(text) {
            return self.script.as_ref();
        }
        if self.bundled.is_some() && bundled_covers(text) {
            return self.bundled.as_ref();
        }
        match w {
            Weight::Regular => self.regular.as_ref(),
            Weight::Bold => self.bold.as_ref(),
        }
    }

    /// Width of `text` at logical size `size`.
    pub fn width(&self, text: &str, size: f32, w: Weight) -> f32 {
        let text = printable(text);
        let text = text.as_ref();
        let k = screen_dpi_scale().max(1.0);
        measure_text(
            text,
            self.font(w, text),
            (size * k).round().max(1.0) as u16,
            1.0 / k,
        )
        .width
    }

    /// Draw with the baseline at `y`.
    pub fn draw(&self, text: &str, x: f32, y: f32, size: f32, w: Weight, color: Color) {
        let text = printable(text);
        let text = text.as_ref();
        let k = screen_dpi_scale().max(1.0);
        // whole device pixels keep the glyphs crisp
        let snap = |v: f32| (v * k).round() / k;
        let font = self.font(w, text);
        let thick = w == Weight::Bold
            && self.fake_bold
            && match (font, self.bold.as_ref()) {
                (Some(a), Some(b)) => std::ptr::eq(a, b),
                _ => false,
            };
        // a second pass, shifted by a fraction of the stem, stands in for the bold face
        let shift = (size * k / 26.0).max(0.6) / k;
        let passes = if thick { 2 } else { 1 };
        for i in 0..passes {
            draw_text_ex(
                text,
                snap(x) + shift * i as f32,
                snap(y),
                TextParams {
                    font,
                    font_size: (size * k).round().max(1.0) as u16,
                    font_scale: 1.0 / k,
                    color,
                    ..Default::default()
                },
            );
        }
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
        let icon = if cfg!(target_os = "android") {
            android_icon(glyph)
        } else {
            Icon::Font
        };
        let (glyph, font) = match icon {
            Icon::Font => (glyph, self.symbols.as_ref()),
            Icon::Font2 => (glyph, self.symbols2.as_ref().or(self.symbols.as_ref())),
            Icon::Gear => ("\u{2699}", self.symbols.as_ref()),
            other => return draw_shape_icon(other, cx, cy, size, color),
        };
        let k = screen_dpi_scale().max(1.0);
        let px = (size * k).round().max(1.0) as u16;
        let m = measure_text(glyph, font, px, 1.0 / k);
        draw_text_ex(
            glyph,
            cx - m.width / 2.0,
            cy + m.offset_y / 2.0 - m.height / 2.0 + m.height * 0.5,
            TextParams {
                font,
                font_size: px,
                font_scale: 1.0 / k,
                color,
                ..Default::default()
            },
        );
    }
}

fn draw_shape_icon(icon: Icon, cx: f32, cy: f32, size: f32, col: Color) {
    use crate::core::layout::Rect;
    use crate::ui::shapes::{arc, rounded_rect};
    use std::f32::consts::{PI, TAU};
    let r = size * 0.4;
    let t = (size * 0.09).max(1.2);
    match icon {
        Icon::Moon => {
            // crescent: the strip between a big arc and a flatter one with the same ends
            const N: usize = 32;
            let (a0, a1) = (0.05 * PI, 1.45 * PI);
            let end = |a: f32| vec2(cx + r * a.cos(), cy + r * a.sin());
            let (p0, p1) = (end(a0), end(a1));
            let mid = (p0 + p1) / 2.0;
            let out = vec2(cx, cy) - mid;
            let at = |i: usize| {
                let f = i as f32 / N as f32;
                let outer = end(a0 + (a1 - a0) * f);
                let inner = p0 + (p1 - p0) * f + out * 1.6 * (PI * f).sin();
                (outer, inner)
            };
            for i in 0..N {
                let ((o0, i0), (o1, i1)) = (at(i), at(i + 1));
                draw_triangle(o0, i0, o1, col);
                draw_triangle(i0, o1, i1, col);
            }
        }
        Icon::Power => {
            arc(cx, cy, r, t, -PI / 2.0 + 0.6, -PI / 2.0 + TAU - 0.6, col);
            rounded_rect(
                Rect::new(cx - t / 2.0, cy - r * 1.15, t, r * 1.1),
                t / 2.0,
                col,
            );
        }
        Icon::Screen => {
            let (w, h) = (size * 0.8, size * 0.52);
            let (x, y) = (cx - w / 2.0, cy - h * 0.62);
            draw_rectangle_lines(x, y, w, h, t * 2.0, col);
            rounded_rect(Rect::new(cx - w * 0.6, y + h + t, w * 1.2, t), t / 2.0, col);
        }
        Icon::Lock => {
            arc(cx, cy - r * 0.15, r * 0.5, t, PI, TAU, col);
            rounded_rect(
                Rect::new(cx - r * 0.8, cy - r * 0.15, r * 1.6, r * 1.15),
                t,
                col,
            );
        }
        Icon::Clipboard => {
            draw_rectangle_lines(cx - r * 0.8, cy - r, r * 1.6, r * 2.0, t * 2.0, col);
            rounded_rect(
                Rect::new(cx - r * 0.4, cy - r * 1.2, r * 0.8, r * 0.4),
                t,
                col,
            );
        }
        Icon::Font | Icon::Font2 | Icon::Gear | Icon::Missing => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn android_icons() {
        assert_eq!(android_icon("\u{1f319}"), Icon::Moon);
        assert_eq!(android_icon("\u{23fb}"), Icon::Power);
        assert_eq!(android_icon("\u{25b6}"), Icon::Font);
        assert_eq!(android_icon("\u{1f3b9}"), Icon::Missing);
    }

    #[test]
    fn emoji_are_left_out() {
        assert_eq!(printable("Sprint \u{1f3c3}\u{200d}\u{fe0f}"), "Sprint");
        assert!(matches!(
            printable("a \u{b7} b"),
            std::borrow::Cow::Borrowed(_)
        ));
    }

    #[test]
    fn script_and_coverage_rules() {
        assert!(bundled_covers("CPU 42% \u{b7} \u{41f}\u{440}\u{438}\u{432}\u{435}\u{442} \u{2014} \u{3a9}\u{3bc}\u{2026}"));
        assert!(!bundled_covers("\u{65e5}\u{672c}\u{8a9e}"));
        assert!(
            needs_script("\u{d55c}\u{ad6d}\u{c5b4}")
                && needs_script("\u{65e5}\u{672c}\u{8a9e}")
                && needs_script("\u{627}\u{644}\u{639}")
        );
        assert!(!needs_script(
            "\u{41f}\u{440}\u{438}\u{432}, \u{c4}\u{d6}\u{dc}"
        ));
        assert!(!script_candidates("ja").is_empty() && script_candidates("de").is_empty());
    }
}
