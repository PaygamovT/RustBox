//! Fonts and text helpers (crisp on high-DPI screens): measure, draw, fit,
//! align, ellipsize, wrap and icon glyphs.

use crate::core::phrases::say;
use crate::ui::glyphs::GlyphFont;
use crate::ui::screen::screen_dpi_scale;
use macroquad::prelude::*;
use std::cell::{Cell, OnceCell, RefCell};
use std::collections::{HashMap, HashSet};

/// Android's own font. Everywhere else [`ROBOTO`] stands in for it.
const FONT_CANDIDATES: &[&str] = &[
    "/system/fonts/Roboto-Regular.ttf",
    "/system/fonts/DroidSans.ttf",
];

const BOLD_CANDIDATES: &[&str] = &[
    "/system/fonts/Roboto-Bold.ttf",
    "/system/fonts/DroidSans-Bold.ttf",
];

/// The font of Android phones (Apache License 2.0, see `assets/fonts/APACHE-Roboto.txt`), so that
/// the previews on a computer and in a browser look like the phone.
#[cfg(not(target_os = "android"))]
const ROBOTO: &[u8] = include_bytes!("../../assets/fonts/Roboto-Regular.ttf");

/// Nearest-neighbour sampling drops thin glyphs (`'`, `I`, `|`) that land between two pixels.
fn load_font(bytes: &[u8]) -> Option<Font> {
    let mut f = load_ttf_font_from_bytes(bytes).ok()?;
    f.set_filter(FilterMode::Linear);
    Some(f)
}

/// Fitted texts come in sizes a few pixels apart, or every number that gets longer would add its
/// letters in one more size.
fn coarse(px: f32) -> f32 {
    let step = match px {
        p if p > 80.0 => 4.0,
        p if p > 40.0 => 2.0,
        _ => 1.0,
    };
    (px / step).floor() * step
}

/// Characters are measured at this size: their widths grow in proportion.
const MEASURE_PX: u16 = 16;
/// macroquad keeps every letter in every size it has drawn. With this many square pixels its
/// texture of 2048 x 2048 is about full, and the next one takes 128 MB with its copy.
const FULL: f32 = 2.4e6;

/// `size` cut to whole device pixels: glyphs exist in those only, and rounding up would make a
/// fitted text too wide again.
fn whole_pixels(size: f32) -> f32 {
    let k = screen_dpi_scale().max(1.0);
    (size * k).floor() / k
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

/// Does the bundled Roboto have every character?
#[cfg(target_arch = "wasm32")]
fn roboto_covers(text: &str) -> bool {
    thread_local! {
        static FACE: Option<ttf_parser::Face<'static>> = ttf_parser::Face::parse(ROBOTO, 0).ok();
    }
    text.chars().all(|c| {
        c < '\u{180}' || FACE.with(|f| f.as_ref().is_some_and(|f| f.glyph_index(c).is_some()))
    })
}

#[cfg(not(target_arch = "wasm32"))]
fn roboto_covers(_: &str) -> bool {
    true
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
    /// Characters macroquad has drawn, by font and size, and the area they take.
    known: RefCell<HashSet<(usize, u16, char)>>,
    area: Cell<f32>,
    /// Width of a character at a size of one pixel, by font.
    ems: RefCell<HashMap<(usize, char), f32>>,
    rearranged: Cell<bool>,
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
        #[cfg(target_os = "android")]
        let regular = load_first(FONT_CANDIDATES);
        #[cfg(not(target_os = "android"))]
        let regular = load_font(ROBOTO);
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
            area: Cell::default(),
            ems: RefCell::default(),
            rearranged: Cell::default(),
        }
    }

    /// The font for Chinese, Japanese and Korean text (`None`: other text, or no such font).
    fn cjk(&self, text: &str) -> Option<&GlyphFont> {
        let cjk = |c: char| matches!(c as u32, 0x3040..=0x9fff | 0xac00..=0xd7af | 0xf900..=0xfaff);
        let wanted = if cfg!(target_arch = "wasm32") {
            // there are no other font files in a browser
            !roboto_covers(text)
        } else if self.lang.is_empty() {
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
        let id = self.id(font);
        let mut known = self.known.borrow_mut();
        let new = text.chars().filter(|c| known.insert((id, px, *c))).count();
        if new > 0 {
            // an average letter with the gap around it
            let size = f32::from(px);
            let letter = (size * 0.55 + 4.0) * (size * 0.75 + 4.0);
            self.area.set(self.area.get() + new as f32 * letter);
            self.new_characters();
        }
    }

    fn new_characters(&self) {
        self.rearranged.set(true);
        crate::ui::pace::want(60.0);
    }

    /// The bold font is often the regular one: they share their letters then.
    fn id(&self, font: Option<&Font>) -> usize {
        let same = |a: &Option<Font>, b: Option<&Font>| {
            a.as_ref().map(std::ptr::from_ref) == b.map(std::ptr::from_ref)
        };
        let font = if self.fake_bold && same(&self.bold, font) {
            self.regular.as_ref()
        } else {
            font
        };
        font.map_or(0, |f| std::ptr::from_ref(f) as usize)
    }

    /// So many letters in different sizes were drawn that it is time to load the fonts again.
    pub fn full(&self) -> bool {
        self.area.get() > FULL
    }

    /// Width of `text` at a size of one pixel. Measuring at the real size would leave the letters of
    /// every size that a fitted text tries in macroquad's texture.
    fn em(&self, font: Option<&Font>, text: &str) -> f32 {
        let id = self.id(font);
        let mut ems = self.ems.borrow_mut();
        let mut em = |c: char| {
            *ems.entry((id, c)).or_insert_with(|| {
                self.new_characters();
                let text = c.encode_utf8(&mut [0; 4]).to_string();
                measure_text(&text, font, MEASURE_PX, 1.0).width / f32::from(MEASURE_PX)
            })
        };
        text.chars().map(&mut em).sum()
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
        let text = say(text);
        let text = printable(&text);
        let text = text.as_ref();
        let k = screen_dpi_scale().max(1.0);
        let px = (size * k).round().max(1.0) as u16;
        match self.cjk(text) {
            Some(f) => f.width(text, px) / k,
            None => self.em(self.font(w, text), text) * f32::from(px) / k,
        }
    }

    /// Draw with the baseline at `y`.
    pub fn draw(&self, text: &str, x: f32, y: f32, size: f32, w: Weight, color: Color) {
        let text = say(text);
        let text = printable(&text);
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
            return max_size;
        }
        let k = screen_dpi_scale().max(1.0);
        // in proportion to the whole pixels that `natural` was measured with
        let px = (max_size * k).round().max(1.0);
        let mut size = (coarse(px * max_w / natural) / k).max(6.0);
        // a browser rounds the widths of the letters it draws itself
        let step = 1.0 / k;
        while size - step >= 6.0 && self.width(text, size, w) > max_w {
            size -= step;
        }
        size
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
        if width > max_w + 1.0 && max_w > 0.0 {
            // too long for the smallest size: cut it instead of leaving the widget
            let text = self.ellipsize(text, size, max_w, w);
            let width = self.width(&text, size, w);
            return self.draw(&text, x - width * anchor_x, y, size, w, color);
        }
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

    /// One row (baseline `y`, span `x..x+w`) with a bold title on the left and a note on the right.
    /// Both shrink a little to fit; after that the title is cut, or a long note left out.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_pair(
        &self,
        title: (&str, f32, Color),
        note: (&str, f32, Weight, Color),
        x: f32,
        y: f32,
        w: f32,
    ) {
        const LEAST: f32 = 0.8;
        let (title, ts, title_color) = title;
        let (note, ns, weight, note_color) = note;
        let (tw, nw) = (
            self.width(title, ts, Weight::Bold),
            self.width(note, ns, weight),
        );
        let gap = if note.is_empty() { 0.0 } else { 8.0 };
        let k = ((w - gap) / (tw + nw).max(1.0)).min(1.0);
        let (k, noted) = if k >= LEAST || nw * LEAST <= w * 0.45 {
            (k.max(LEAST), !note.is_empty())
        } else {
            ((w / tw.max(1.0)).clamp(LEAST, 1.0), false)
        };
        let (ts, ns) = if k < 1.0 {
            (whole_pixels(ts * k), whole_pixels(ns * k))
        } else {
            (ts, ns)
        };
        let room = if noted {
            w - self.width(note, ns, weight) - gap
        } else {
            w
        };
        self.draw_aligned(
            title,
            x,
            y,
            room + 1.0,
            ts,
            Align::Left,
            Weight::Bold,
            title_color,
        );
        if noted {
            self.draw_aligned(note, x, y, w, ns, Align::Right, weight, note_color);
        }
    }

    /// `text` shortened with a trailing `...` so that it fits `max_w` (unchanged when it fits).
    pub fn ellipsize(&self, text: &str, size: f32, max_w: f32, w: Weight) -> String {
        let text = &*say(text);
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
        let text = &*say(text);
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
    fn fitted_sizes_are_few() {
        assert_eq!(
            [12.7, 40.9, 41.9, 63.0, 97.5].map(coarse),
            [12.0, 40.0, 40.0, 62.0, 96.0]
        );
        let sizes: HashSet<u32> = (10..=200).map(|p| coarse(p as f32) as u32).collect();
        assert_eq!(sizes.len(), 31 + 20 + 30);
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
