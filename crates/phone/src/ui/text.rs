//! Fonts and text helpers (crisp on high-DPI screens): measure, draw, fit,
//! align, ellipsize, wrap and icon glyphs.

use crate::ui::glyphs::GlyphFont;
use crate::ui::screen::screen_dpi_scale;
use macroquad::prelude::*;
use std::cell::{OnceCell, RefCell};
use std::collections::HashSet;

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
    /// Symbol fonts, opened when a widget shows a symbol without a drawn icon.
    symbols: [OnceCell<Option<GlyphFont>>; 2],
    /// The system has no real bold face (variable fonts load at regular weight): thicken it.
    fake_bold: bool,
    /// The font the user picked (`None` = system).
    bundled: Option<Font>,
    /// System font for Arabic.
    script: Option<Font>,
    /// Chinese, Japanese and Korean: the language of the UI, or of a device name or track title.
    cjk: OnceCell<Option<GlyphFont>>,
    lang: &'static str,
    /// Characters macroquad has rasterised, by font and size.
    known: RefCell<HashSet<(usize, u16, char)>>,
    rearranged: std::cell::Cell<bool>,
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
        // on many phones the bold font is a link to the regular (variable) one
        let file = |paths: &[&str]| paths.iter().find_map(|p| std::fs::canonicalize(p).ok());
        let bold = if file(BOLD_CANDIDATES) == file(FONT_CANDIDATES) {
            None
        } else {
            load_first(BOLD_CANDIDATES)
        }
        .or_else(|| regular.clone());
        let probe = |f: &Option<Font>| measure_text("Wmag08", f.as_ref(), 64, 1.0).width;
        let fake_bold = regular.is_some() && probe(&regular) == probe(&bold);
        let bytes = match font {
            "jetbrains" => Some(JETBRAINS),
            "sharetech" => Some(SHARETECH),
            "vt323" => Some(VT323),
            _ => None,
        };
        let bundled = bytes.and_then(load_font);
        let cjk_lang = ["zh", "ja", "ko"].into_iter().find(|l| *l == lang);
        let script = match cjk_lang {
            Some(_) => None,
            None => load_first(script_candidates(lang)),
        };
        Fonts {
            regular,
            bold,
            symbols: Default::default(),
            fake_bold,
            bundled,
            script,
            cjk: OnceCell::new(),
            lang: cjk_lang.unwrap_or(""),
            known: RefCell::default(),
            rearranged: Default::default(),
        }
    }

    /// The font for Chinese, Japanese and Korean text (`None`: other text, or no such font).
    fn cjk(&self, text: &str) -> Option<&GlyphFont> {
        let cjk = |c: char| matches!(c as u32, 0x3040..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff);
        let wanted = if self.lang.is_empty() {
            text.chars().any(cjk)
        } else {
            needs_script(text)
        };
        if !wanted {
            return None;
        }
        self.cjk
            .get_or_init(|| {
                let lang = if self.lang.is_empty() {
                    "ko"
                } else {
                    self.lang
                };
                // the faces inside Noto's collection
                let index = match lang {
                    "ko" => 1,
                    "zh" => 2,
                    _ => 0,
                };
                script_candidates(lang).iter().find_map(|p| {
                    GlyphFont::open(p, if p.contains("NotoSansCJK") { index } else { 0 })
                })
            })
            .as_ref()
    }

    /// Were there new characters since the last call (see [`Fonts::note`])?
    pub fn take_rearranged(&self) -> bool {
        self.rearranged.take()
    }

    /// New characters can make macroquad rearrange its glyph texture, which garbles the text drawn
    /// earlier in the same frame. Normally that flashes by; here the picture may stay for a
    /// second, so ask for another frame right away.
    fn note(&self, font: Option<&Font>, px: u16, text: &str) {
        let id = font.map_or(0, |f| std::ptr::from_ref(f) as usize);
        let mut known = self.known.borrow_mut();
        let mut new = false;
        for c in text.chars() {
            new |= known.insert((id, px, c));
        }
        if new {
            self.rearranged.set(true);
            crate::ui::pace::want(60.0);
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
        if let Some(f) = self.cjk(text) {
            return f.width(text, (size * k).round().max(1.0) as u16) / k;
        }
        let (font, px) = (self.font(w, text), (size * k).round().max(1.0) as u16);
        self.note(font, px, text);
        measure_text(text, font, px, 1.0 / k).width
    }

    /// Draw with the baseline at `y`.
    pub fn draw(&self, text: &str, x: f32, y: f32, size: f32, w: Weight, color: Color) {
        let text = printable(text);
        let text = text.as_ref();
        let k = screen_dpi_scale().max(1.0);
        // whole device pixels keep the glyphs crisp
        let snap = |v: f32| (v * k).round() / k;
        if let Some(f) = self.cjk(text) {
            let px = (size * k).round().max(1.0) as u16;
            return f.draw(text, snap(x), snap(y), px, k, color);
        }
        let font = self.font(w, text);
        self.note(font, (size * k).round().max(1.0) as u16, text);
        let thick = w == Weight::Bold
            && self.fake_bold
            && match (font, self.bold.as_ref()) {
                (Some(a), Some(b)) => std::ptr::eq(a, b),
                _ => false,
            };
        // a second pass, shifted by a fraction of the stem, stands in for the bold face
        let shift = (size * k / 32.0).clamp(0.6, 1.4) / k;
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
        if self.width("...", size, w) > max_w {
            return String::new();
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
        if let Some(name) = crate::ui::icons::from_glyph(glyph) {
            crate::ui::icons::draw(name, cx, cy, size, color);
            return;
        }
        let first = glyph.chars().next().map_or(0, |c| c as u32);
        // Android's emoji font cannot be rasterised: no picture instead of an empty box
        if cfg!(target_os = "android") && first >= 0x1f000 {
            return;
        }
        let k = screen_dpi_scale().max(1.0);
        let px = (size * k).round().max(1.0) as u16;
        let open = |i: usize, paths: &[&str]| {
            self.symbols[i]
                .get_or_init(|| paths.iter().find_map(|p| GlyphFont::open(p, 0)))
                .as_ref()
        };
        let font = match first {
            0x26a1 | 0x2744 => open(1, SYMBOL2_CANDIDATES),
            _ => None,
        }
        .or_else(|| open(0, SYMBOL_CANDIDATES));
        if let Some(f) = font {
            let (x, y) = (
                cx - f.width(glyph, px) / k / 2.0,
                cy + f.ascent(glyph, px) / k / 2.0,
            );
            return f.draw(glyph, x, y, px, k, color);
        }
        let font = self.regular.as_ref();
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

#[cfg(test)]
mod tests {
    use super::*;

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
