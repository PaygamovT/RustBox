//! Weather icons drawn with shapes (no emoji font needed) and the WMO code tables.

use macroquad::prelude::Color;

use crate::ui::shapes::{circle, line, polyline, rounded_rect};
use crate::core::layout::Rect;

/// Broad weather class of an Open-Meteo / WMO weather code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sky {
    Clear,
    Partly,
    Cloud,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Storm,
    Unknown,
}

pub fn classify(code: i64) -> Sky {
    match code {
        0 | 1 => Sky::Clear,
        2 => Sky::Partly,
        3 => Sky::Cloud,
        45 | 48 => Sky::Fog,
        51..=57 => Sky::Drizzle,
        61..=67 | 80..=82 => Sky::Rain,
        71..=77 | 85 | 86 => Sky::Snow,
        95..=99 => Sky::Storm,
        _ => Sky::Unknown,
    }
}

/// Condition text, same wording as the original.
pub fn describe(code: i64) -> &'static str {
    match code {
        0 => "Clear",
        1 => "Mostly clear",
        2 => "Partly cloudy",
        3 => "Overcast",
        45 => "Fog",
        48 => "Rime fog",
        51 => "Light drizzle",
        53 => "Drizzle",
        55 => "Heavy drizzle",
        56 | 57 => "Freezing drizzle",
        61 => "Light rain",
        63 => "Rain",
        65 => "Heavy rain",
        66 | 67 => "Freezing rain",
        71 => "Light snow",
        73 => "Snow",
        75 => "Heavy snow",
        77 => "Snow grains",
        80 => "Light showers",
        81 => "Showers",
        82 => "Heavy showers",
        85 => "Snow showers",
        86 => "Heavy snow showers",
        95 => "Thunderstorm",
        96 => "Thunderstorm with hail",
        99 => "Severe hail",
        _ => "-",
    }
}

const SUN: Color = Color::new(0.98, 0.75, 0.14, 1.0);
const CLOUD: Color = Color::new(0.80, 0.84, 0.90, 1.0);
const DARK_CLOUD: Color = Color::new(0.58, 0.63, 0.72, 1.0);
const RAIN: Color = Color::new(0.38, 0.65, 0.98, 1.0);
const SNOW: Color = Color::new(0.90, 0.95, 1.0, 1.0);
const MOON: Color = Color::new(0.89, 0.91, 0.94, 1.0);

fn sun(cx: f32, cy: f32, s: f32) {
    circle(cx, cy, s * 0.2, SUN);
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::FRAC_PI_4;
        let (c, sn) = (a.cos(), a.sin());
        line(cx + c * s * 0.3, cy + sn * s * 0.3, cx + c * s * 0.44, cy + sn * s * 0.44, (s * 0.05).max(1.5), SUN);
    }
}

/// A crescent: a lit disc with a disc of the background colour cut out of it.
fn crescent(cx: f32, cy: f32, s: f32, bg: Color) {
    circle(cx, cy, s * 0.26, MOON);
    circle(cx + s * 0.12, cy - s * 0.07, s * 0.23, bg);
}

fn cloud(cx: f32, cy: f32, s: f32, col: Color) {
    circle(cx - s * 0.2, cy + s * 0.04, s * 0.2, col);
    circle(cx + s * 0.02, cy - s * 0.1, s * 0.26, col);
    circle(cx + s * 0.25, cy + s * 0.06, s * 0.18, col);
    rounded_rect(Rect::new(cx - s * 0.4, cy + s * 0.04, s * 0.8, s * 0.2), s * 0.1, col);
}

/// Draw the icon of `kind` centred on `(cx, cy)` in a box of `size` pixels; `bg` is the card colour.
pub fn draw(kind: Sky, night: bool, cx: f32, cy: f32, size: f32, bg: Color) {
    let s = size;
    let t = (s * 0.05).max(1.5);
    match kind {
        Sky::Clear if night => crescent(cx, cy, s, bg),
        Sky::Clear => sun(cx, cy, s),
        Sky::Partly => {
            if night {
                crescent(cx - s * 0.12, cy - s * 0.12, s * 0.8, bg);
            } else {
                sun(cx - s * 0.14, cy - s * 0.14, s * 0.8);
            }
            cloud(cx + s * 0.06, cy + s * 0.1, s * 0.8, CLOUD);
        }
        Sky::Cloud | Sky::Unknown => cloud(cx, cy, s, CLOUD),
        Sky::Fog => {
            cloud(cx, cy - s * 0.12, s * 0.8, DARK_CLOUD);
            for i in 0..3 {
                let y = cy + s * (0.16 + 0.12 * i as f32);
                line(cx - s * 0.32, y, cx + s * 0.32, y, t, CLOUD);
            }
        }
        Sky::Drizzle | Sky::Rain => {
            cloud(cx, cy - s * 0.14, s * 0.85, DARK_CLOUD);
            let n = if kind == Sky::Rain { 3 } else { 2 };
            for i in 0..n {
                let x = cx + (i as f32 - (n as f32 - 1.0) / 2.0) * s * 0.2;
                line(x, cy + s * 0.2, x - s * 0.06, cy + s * 0.38, t, RAIN);
            }
        }
        Sky::Snow => {
            cloud(cx, cy - s * 0.14, s * 0.85, DARK_CLOUD);
            for (i, dy) in [(0.0, 0.0), (1.0, 0.1), (2.0, 0.0)] {
                circle(cx + (i - 1.0) * s * 0.2, cy + s * (0.26 + dy), s * 0.045, SNOW);
            }
        }
        Sky::Storm => {
            cloud(cx, cy - s * 0.14, s * 0.85, DARK_CLOUD);
            polyline(
                &[
                    (cx + s * 0.04, cy + s * 0.1),
                    (cx - s * 0.08, cy + s * 0.28),
                    (cx + s * 0.04, cy + s * 0.28),
                    (cx - s * 0.06, cy + s * 0.44),
                ],
                t * 1.3,
                SUN,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_classified() {
        assert_eq!(classify(0), Sky::Clear);
        assert_eq!(classify(2), Sky::Partly);
        assert_eq!(classify(3), Sky::Cloud);
        assert_eq!(classify(48), Sky::Fog);
        assert_eq!(classify(53), Sky::Drizzle);
        assert_eq!(classify(81), Sky::Rain);
        assert_eq!(classify(86), Sky::Snow);
        assert_eq!(classify(96), Sky::Storm);
        assert_eq!(classify(1234), Sky::Unknown);
        assert_eq!(describe(71), "Light snow");
        assert_eq!(describe(1234), "-");
    }

    #[test]
    fn every_documented_code_has_a_description() {
        for c in [0, 1, 2, 3, 45, 48, 51, 53, 55, 56, 57, 61, 63, 65, 66, 67, 71, 73, 75, 77, 80, 81, 82, 85, 86, 95, 96, 99] {
            assert_ne!(describe(c), "-", "{c}");
            assert_ne!(classify(c), Sky::Unknown, "{c}");
        }
    }
}
