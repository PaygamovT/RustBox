//! Moon phase maths (mean synodic month) - no network, no drawing.

/// Mean length of the synodic month in days.
pub const SYNODIC: f64 = 29.530_588_853;
/// A known new moon: 2000-01-06 18:14 UTC in Unix milliseconds.
const NEW_MOON_2000_MS: f64 = 947_182_440_000.0;

/// Phase of the moon at one instant.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Phase {
    /// Days since the last new moon, `0..SYNODIC`.
    pub age: f64,
    /// Lit fraction of the disc, `0..=1`.
    pub illum: f64,
}

/// Moon phase at `unix_ms` (UTC).
pub fn phase(unix_ms: f64) -> Phase {
    let days = (unix_ms - NEW_MOON_2000_MS) / 86_400_000.0;
    let age = days.rem_euclid(SYNODIC);
    Phase {
        age,
        illum: (1.0 - (std::f64::consts::TAU * age / SYNODIC).cos()) / 2.0,
    }
}

impl Phase {
    /// Waxing = growing (lit side on the right in the northern hemisphere).
    pub fn waxing(&self) -> bool {
        self.age < SYNODIC / 2.0
    }

    /// One of the eight classic names, in the panel's language.
    pub fn name(&self) -> &'static str {
        self.name_in(crate::core::i18n::is_ru())
    }

    pub fn name_in(&self, ru: bool) -> &'static str {
        const RU: [&str; 8] = [
            "Новолуние",
            "Растущий серп",
            "Первая четверть",
            "Растущая луна",
            "Полнолуние",
            "Убывающая луна",
            "Последняя четверть",
            "Убывающий серп",
        ];
        const NAMES: [&str; 8] = [
            "New moon",
            "Waxing crescent",
            "First quarter",
            "Waxing gibbous",
            "Full moon",
            "Waning gibbous",
            "Last quarter",
            "Waning crescent",
        ];
        let i = (((self.age + SYNODIC / 16.0) % SYNODIC) / (SYNODIC / 8.0)) as usize;
        (if ru { RU } else { NAMES })[i.min(7)]
    }

    /// Days until the next full moon and the next new moon.
    pub fn days_to_full_and_new(&self) -> (f64, f64) {
        let to = |target: f64| (target - self.age).rem_euclid(SYNODIC);
        (to(SYNODIC / 2.0), to(SYNODIC))
    }
}

/// "Full moon tonight" / "... tomorrow" / "... in N days".
pub fn next_text(full: bool, days: f64, ru: bool) -> String {
    let which = match (full, ru) {
        (true, true) => "Полнолуние",
        (false, true) => "Новолуние",
        (true, false) => "Full moon",
        (false, false) => "New moon",
    };
    if ru {
        return match days {
            d if d < 0.5 => format!("{which} сегодня"),
            d if d < 1.5 => format!("{which} завтра"),
            d => format!("{which} через {} дн.", d.round() as i64),
        };
    }
    if days < 0.5 {
        format!("{which} tonight")
    } else if days < 1.5 {
        format!("{which} tomorrow")
    } else {
        format!("{which} in {} days", days.round() as i64)
    }
}

/// Horizontal spans `(y, x0, x1)` of the lit part of a moon of radius `r` centred on the origin,
/// one per scanline of `step` pixels. Add the disc centre when drawing.
pub fn lit_spans(p: Phase, r: f32, step: f32) -> Vec<(f32, f32, f32)> {
    let k = (std::f64::consts::TAU * p.age / SYNODIC).cos() as f32;
    let mut out = Vec::new();
    let mut y = -r + step / 2.0;
    while y < r {
        let hw = (r * r - y * y).max(0.0).sqrt();
        let (x0, x1) = if p.waxing() { (hw * k, hw) } else { (-hw, -hw * k) };
        if x1 - x0 > 0.2 {
            out.push((y, x0, x1));
        }
        y += step;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 2000-01-06 18:14 UTC.
    const NEW: f64 = NEW_MOON_2000_MS;

    #[test]
    fn reference_new_moon_has_age_zero() {
        let p = phase(NEW);
        assert!(p.age < 1e-6 && p.illum < 1e-9);
        assert_eq!(p.name_in(false), "New moon");
        assert_eq!(p.name_in(true), "Новолуние");
    }

    #[test]
    fn known_full_moons_are_nearly_full() {
        // 2024-01-25 17:54 UTC and 2025-03-14 06:55 UTC (true full moons; the mean model drifts < 1 day)
        for ms in [1_706_205_240_000.0, 1_741_935_300_000.0] {
            let p = phase(ms);
            assert!(p.illum > 0.96, "illum {} age {}", p.illum, p.age);
            let name = p.name_in(false);
            assert!(name == "Full moon" || name.ends_with("gibbous"), "{name}");
        }
    }

    #[test]
    fn known_new_moon_and_quarters() {
        // 2024-01-11 11:57 UTC new moon, 2024-01-18 03:53 UTC first quarter
        assert!(phase(1_704_974_220_000.0).illum < 0.04);
        let q = phase(1_705_549_980_000.0);
        assert!((q.illum - 0.5).abs() < 0.12, "{}", q.illum);
        assert!(q.waxing());
    }

    #[test]
    fn phases_cycle_and_name_all_eight() {
        let mut seen = std::collections::BTreeSet::new();
        for d in 0..30 {
            seen.insert(phase(NEW + d as f64 * 86_400_000.0).name_in(false));
        }
        assert_eq!(seen.len(), 8);
        let p = phase(NEW + SYNODIC * 86_400_000.0 * 3.0 + 1000.0);
        assert!(p.age < 0.01);
    }

    #[test]
    fn next_event_distances_and_text() {
        let p = Phase { age: 10.0, illum: 0.7 };
        let (full, new) = p.days_to_full_and_new();
        assert!((full - (SYNODIC / 2.0 - 10.0)).abs() < 1e-9);
        assert!((new - (SYNODIC - 10.0)).abs() < 1e-9);
        assert_eq!(next_text(true, 0.2, false), "Full moon tonight");
        assert_eq!(next_text(true, 1.0, false), "Full moon tomorrow");
        assert_eq!(next_text(false, 4.6, false), "New moon in 5 days");
        assert_eq!(next_text(false, 4.6, true), "Новолуние через 5 дн.");
    }

    #[test]
    fn lit_spans_cover_the_right_side_when_waxing() {
        let q = Phase { age: SYNODIC / 4.0, illum: 0.5 };
        let spans = lit_spans(q, 20.0, 1.0);
        assert!(!spans.is_empty());
        assert!(spans.iter().all(|s| s.1 >= -0.01 && s.2 > 0.0), "first quarter lights the right half");
        let waning = Phase { age: SYNODIC * 0.75, illum: 0.5 };
        assert!(lit_spans(waning, 20.0, 1.0).iter().all(|s| s.2 <= 0.01));
        let new = lit_spans(Phase { age: 0.0, illum: 0.0 }, 20.0, 1.0);
        assert!(new.is_empty());
        let full = lit_spans(Phase { age: SYNODIC / 2.0 + 0.001, illum: 1.0 }, 20.0, 1.0);
        assert!(full.iter().all(|s| s.2 - s.1 > 0.5));
    }
}
