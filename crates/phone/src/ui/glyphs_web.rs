//! Letters drawn by the browser: it has fonts for every script and joins Arabic correctly.

use std::cell::RefCell;
use std::collections::HashMap;

use super::Bitmap;
use crate::core::web::{text_box, text_ink, TextBox};

/// Sizes kept; asked for in every frame.
const MAX_SIZES: usize = 1000;

#[derive(Default)]
pub struct Face {
    sizes: RefCell<HashMap<(String, u16), TextBox>>,
}

impl Face {
    /// The browser picks the font by itself.
    pub fn open(_path: &str, _index: u32) -> Option<Self> {
        Some(Face::default())
    }

    fn size(&self, text: &str, px: u16) -> TextBox {
        let mut sizes = self.sizes.borrow_mut();
        if sizes.len() >= MAX_SIZES {
            sizes.clear();
        }
        *sizes
            .entry((text.to_string(), px))
            .or_insert_with(|| text_box(text, f32::from(px)))
    }

    pub fn width(&self, text: &str, px: u16) -> f32 {
        self.size(text, px).advance
    }

    pub fn ascent(&self, text: &str, px: u16) -> f32 {
        self.size(text, px).top
    }

    pub fn rasterise(&self, text: &str, px: u16) -> Option<Bitmap> {
        let b = self.size(text, px);
        (b.w > 0 && b.h > 0).then(|| Bitmap {
            w: b.w,
            h: b.h,
            left: b.left,
            top: b.top,
            alpha: text_ink(text, f32::from(px), b),
        })
    }
}
