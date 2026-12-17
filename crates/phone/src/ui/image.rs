//! Image decoding and an in-memory texture cache keyed by URL / id.
//!
//! The phone has no internet of its own; widgets get image bytes from a feed
//! (e.g. base64) or from the agent and hand them to [`TextureCache::insert_bytes`].

use std::collections::{HashMap, VecDeque};

use macroquad::prelude::*;

use crate::core::layout::Rect;

/// Decoded image: RGBA8 pixels.
pub struct Decoded {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Decode PNG or JPEG bytes (format sniffed from the content).
pub fn decode_image(bytes: &[u8]) -> Result<Decoded, String> {
    let img = image::load_from_memory(bytes).map_err(|e| e.to_string())?;
    let rgba = img.to_rgba8();
    Ok(Decoded {
        width: rgba.width(),
        height: rgba.height(),
        rgba: rgba.into_raw(),
    })
}

/// Bounded LRU map; generic so its logic is testable without a GL context.
pub struct Lru<T> {
    cap: usize,
    map: HashMap<String, T>,
    order: VecDeque<String>,
}

impl<T> Lru<T> {
    pub fn new(cap: usize) -> Self {
        Lru {
            cap: cap.max(1),
            map: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    fn touch(&mut self, key: &str) {
        if let Some(i) = self.order.iter().position(|k| k == key) {
            let k = self.order.remove(i).unwrap();
            self.order.push_back(k);
        }
    }

    /// Insert (or replace) and evict the least recently used entry beyond `cap`.
    pub fn insert(&mut self, key: &str, value: T) {
        if self.map.insert(key.to_string(), value).is_some() {
            self.touch(key);
        } else {
            self.order.push_back(key.to_string());
        }
        while self.map.len() > self.cap {
            if let Some(old) = self.order.pop_front() {
                self.map.remove(&old);
            }
        }
    }

    /// Lookup, marking the entry as recently used.
    pub fn get(&mut self, key: &str) -> Option<&T> {
        if self.map.contains_key(key) {
            self.touch(key);
        }
        self.map.get(key)
    }

    pub fn contains(&self, key: &str) -> bool {
        self.map.contains_key(key)
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }
}

/// How an image is fitted into a rectangle.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ImageFit {
    /// Whole image visible, aspect kept, centred.
    Contain,
    /// Rectangle filled, aspect kept, overflow cropped (caller should clip).
    Cover,
    /// Stretched to the rectangle.
    Stretch,
}

/// Textures by key (URL or any id). `None` marks bytes that failed to decode.
pub struct TextureCache(Lru<Option<Texture2D>>);

impl Default for TextureCache {
    fn default() -> Self {
        TextureCache(Lru::new(64))
    }
}

impl TextureCache {
    /// Decode `bytes` (PNG/JPEG) and store them under `key`. Returns `false` (and
    /// remembers the failure so it is not retried every frame) on bad data.
    pub fn insert_bytes(&mut self, key: &str, bytes: &[u8]) -> bool {
        match decode_image(bytes) {
            Ok(d) => {
                let tex = Texture2D::from_rgba8(d.width as u16, d.height as u16, &d.rgba);
                tex.set_filter(FilterMode::Linear);
                self.0.insert(key, Some(tex));
                true
            }
            Err(_) => {
                self.0.insert(key, None);
                false
            }
        }
    }

    /// Is `key` known (decoded or failed)? Use to avoid re-decoding every frame.
    pub fn contains(&self, key: &str) -> bool {
        self.0.contains(key)
    }

    /// Draw the image `key` into `r`; returns `false` when it is missing or broken.
    pub fn draw(&mut self, key: &str, r: Rect, fit: ImageFit, tint: Color) -> bool {
        let Some(Some(tex)) = self.0.get(key) else {
            return false;
        };
        let (iw, ih) = (tex.width(), tex.height());
        let (dest, src) = fit_rects(iw, ih, r, fit);
        draw_texture_ex(
            tex,
            dest.x,
            dest.y,
            tint,
            DrawTextureParams {
                dest_size: Some(vec2(dest.w, dest.h)),
                source: src.map(|s| macroquad::math::Rect::new(s.x, s.y, s.w, s.h)),
                ..Default::default()
            },
        );
        true
    }
}

/// Destination rectangle and optional source crop for fitting an `iw x ih` image into `r`.
pub fn fit_rects(iw: f32, ih: f32, r: Rect, fit: ImageFit) -> (Rect, Option<Rect>) {
    if iw <= 0.0 || ih <= 0.0 {
        return (r, None);
    }
    match fit {
        ImageFit::Stretch => (r, None),
        ImageFit::Contain => {
            let s = (r.w / iw).min(r.h / ih);
            let (w, h) = (iw * s, ih * s);
            (
                Rect::new(r.x + (r.w - w) / 2.0, r.y + (r.h - h) / 2.0, w, h),
                None,
            )
        }
        ImageFit::Cover => {
            let s = (r.w / iw).max(r.h / ih);
            let (vw, vh) = (r.w / s, r.h / s);
            (r, Some(Rect::new((iw - vw) / 2.0, (ih - vh) / 2.0, vw, vh)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lru_evicts_least_recently_used() {
        let mut c = Lru::new(2);
        c.insert("a", 1);
        c.insert("b", 2);
        assert_eq!(c.get("a"), Some(&1)); // a is now newer than b
        c.insert("c", 3);
        assert!(c.contains("a") && c.contains("c") && !c.contains("b"));
        c.insert("a", 9);
        assert_eq!(c.len(), 2);
        assert_eq!(c.get("a"), Some(&9));
    }

    #[test]
    fn decodes_png_and_rejects_garbage() {
        // 1x1 red PNG
        const PNG: &[u8] = &[
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x02, 0x00, 0x00,
            0x00, 0x90, 0x77, 0x53, 0xde, 0x00, 0x00, 0x00, 0x0c, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0x00, 0x00, 0x03, 0x01, 0x01, 0x00, 0xc9, 0xfe, 0x92,
            0xef, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];
        let d = decode_image(PNG).unwrap();
        assert_eq!((d.width, d.height), (1, 1));
        assert_eq!(&d.rgba[..3], &[255, 0, 0]);
        assert!(decode_image(b"not an image").is_err());
    }

    #[test]
    fn fit_modes() {
        let r = Rect::new(0.0, 0.0, 200.0, 100.0);
        let (d, s) = fit_rects(100.0, 100.0, r, ImageFit::Contain);
        assert_eq!((d.x, d.w, d.h), (50.0, 100.0, 100.0));
        assert!(s.is_none());
        let (d, s) = fit_rects(100.0, 100.0, r, ImageFit::Cover);
        assert_eq!((d.w, d.h), (200.0, 100.0));
        let s = s.unwrap();
        assert_eq!((s.w, s.h, s.y), (100.0, 50.0, 25.0));
    }
}
