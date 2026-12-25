//! Pictures for the phone travel as JPEG, which has no transparency.

use image::{DynamicImage, Rgb, RgbImage};

/// Grounds for the see-through parts, on the panel's dark cards: one for light drawings, one for
/// dark ones.
const DARK: [u8; 3] = [0x17, 0x17, 0x1f];
const LIGHT: [u8; 3] = [0xee, 0xee, 0xf2];

/// `img` without transparency. The colours of invisible pixels are arbitrary, so they are replaced
/// by a ground that the visible part stands out from. Call it before the picture is made smaller.
pub fn opaque(img: DynamicImage) -> DynamicImage {
    if !img.color().has_alpha() {
        return img;
    }
    let img = img.into_rgba8();
    let (mut light, mut seen) = (0u64, 0u64);
    for p in img.pixels() {
        let [r, g, b, a] = p.0.map(u64::from);
        light += (r * 3 + g * 6 + b) / 10 * a;
        seen += a;
    }
    let ground = if light < seen * 110 { LIGHT } else { DARK };
    DynamicImage::ImageRgb8(RgbImage::from_fn(img.width(), img.height(), |x, y| {
        let p = img.get_pixel(x, y).0;
        let a = u32::from(p[3]);
        Rgb([0, 1, 2]
            .map(|i| ((u32::from(p[i]) * a + u32::from(ground[i]) * (255 - a)) / 255) as u8))
    }))
}

#[cfg(test)]
mod tests {
    use image::{Rgba, RgbaImage};

    use super::*;

    #[test]
    fn invisible_colours_do_not_show() {
        // a drawing on the left, clear pixels of a loud colour on the right
        let logo = |c: [u8; 3]| {
            RgbaImage::from_fn(4, 1, |x, _| match x {
                0 | 1 => Rgba([c[0], c[1], c[2], 255]),
                2 => Rgba([c[0], c[1], c[2], 128]),
                _ => Rgba([255, 80, 0, 0]),
            })
        };
        let row = |c| {
            let img = opaque(DynamicImage::ImageRgba8(logo(c))).into_rgb8();
            (0..4).map(|x| img.get_pixel(x, 0).0).collect::<Vec<_>>()
        };
        let black = row([0, 0, 0]);
        assert_eq!((black[0], black[3]), ([0, 0, 0], LIGHT));
        assert!(
            black[2][0] > 100 && black[2][0] < 130,
            "half way: {:?}",
            black[2]
        );
        let white = row([255, 255, 255]);
        assert_eq!((white[0], white[3]), ([255, 255, 255], DARK));
        // nothing to do without transparency
        let plain = DynamicImage::ImageRgb8(RgbImage::from_pixel(2, 2, Rgb([9, 8, 7])));
        assert_eq!(opaque(plain.clone()), plain);
    }
}
