//! Number formatting for widgets.
//!
//! Rates (`*_bps` fields of the protocol) are formatted as **bytes** per second
//! (`KB/s`, `MB/s`), the way task managers show them.

/// Clamp to 0..=100; NaN and infinities collapse to a sane value.
pub fn clamp_percent(v: f64) -> f64 {
    if v.is_nan() {
        0.0
    } else {
        v.clamp(0.0, 100.0)
    }
}

/// `clamp_percent(v) / 100` as a drawing fraction.
pub fn fraction(percent: f64) -> f32 {
    (clamp_percent(percent) / 100.0) as f32
}

/// `23%` (rounded, clamped).
pub fn format_percent(v: f64) -> String {
    format!("{:.0}%", clamp_percent(v))
}

fn with_unit(v: f64, base: f64, units: &[&str]) -> String {
    let mut v = if v.is_finite() { v.max(0.0) } else { 0.0 };
    let mut i = 0;
    while v >= base && i + 1 < units.len() {
        v /= base;
        i += 1;
    }
    if i == 0 {
        format!("{:.0} {}", v, units[0])
    } else if v < 10.0 {
        format!("{:.1} {}", v, units[i])
    } else {
        format!("{:.0} {}", v, units[i])
    }
}

/// `1.5 GB`, `512 MB`, `0 B` (binary multiples).
pub fn format_bytes(v: f64) -> String {
    with_unit(v, 1024.0, &["B", "KB", "MB", "GB", "TB", "PB"])
}

/// `1.5 MB/s` from bytes per second.
pub fn format_rate(bytes_per_s: f64) -> String {
    with_unit(
        bytes_per_s,
        1024.0,
        &["B/s", "KB/s", "MB/s", "GB/s", "TB/s"],
    )
}

/// `14 ms`, `0.8 ms`; `None` -> `--`.
pub fn format_ms(ms: Option<f64>) -> String {
    match ms {
        Some(v) if v.is_finite() && v >= 0.0 => {
            if v < 10.0 {
                format!("{v:.1} ms")
            } else {
                format!("{v:.0} ms")
            }
        }
        _ => "--".into(),
    }
}

/// `3d 4h`, `2h 05m`, `5m`, `42s`.
pub fn format_uptime(secs: u64) -> String {
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m:02}m")
    } else if m > 0 {
        format!("{m}m")
    } else {
        format!("{secs}s")
    }
}

/// Round a chart ceiling up to 1/2/5 x 10^n, never below `floor`.
pub fn nice_max(v: f64, floor: f64) -> f64 {
    let v = if v.is_finite() { v.max(floor) } else { floor };
    if v <= 0.0 {
        return 1.0;
    }
    let exp = 10f64.powf(v.log10().floor());
    let m = v / exp;
    let step = if m <= 1.0 {
        1.0
    } else if m <= 2.0 {
        2.0
    } else if m <= 5.0 {
        5.0
    } else {
        10.0
    };
    step * exp
}

/// Like [`nice_max`] but rounds in the unit that [`format_rate`] would display
/// (so the ceiling reads `5 MB/s`, not `4.8 MB/s`).
pub fn nice_rate_max(v: f64, floor: f64) -> f64 {
    let v = if v.is_finite() { v.max(floor) } else { floor };
    let mut unit = 1.0;
    while v / unit >= 1024.0 {
        unit *= 1024.0;
    }
    nice_max(v / unit, 1.0) * unit
}

/// Standard base64 decoding (padding optional, whitespace ignored); `None` on bad characters.
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' | b'\n' | b'\r' | b' ' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_clamping() {
        assert_eq!(clamp_percent(-5.0), 0.0);
        assert_eq!(clamp_percent(250.0), 100.0);
        assert_eq!(clamp_percent(f64::NAN), 0.0);
        assert_eq!(clamp_percent(f64::INFINITY), 100.0);
        assert_eq!(format_percent(23.5), "24%");
        assert_eq!(format_percent(99.99), "100%");
        assert_eq!(fraction(50.0), 0.5);
        assert_eq!(fraction(-1.0), 0.0);
    }

    #[test]
    fn bytes() {
        assert_eq!(format_bytes(0.0), "0 B");
        assert_eq!(format_bytes(1023.0), "1023 B");
        assert_eq!(format_bytes(1536.0), "1.5 KB");
        assert_eq!(format_bytes(8_589_934_592.0), "8.0 GB");
        assert_eq!(format_bytes(512.0 * 1024.0 * 1024.0), "512 MB");
        assert_eq!(format_bytes(f64::NAN), "0 B");
        assert_eq!(format_bytes(-4.0), "0 B");
    }

    #[test]
    fn rates() {
        assert_eq!(format_rate(0.0), "0 B/s");
        assert_eq!(format_rate(120_000.0), "117 KB/s");
        assert_eq!(format_rate(8_000.0), "7.8 KB/s");
        assert_eq!(format_rate(5.0 * 1024.0 * 1024.0), "5.0 MB/s");
    }

    #[test]
    fn ping_and_uptime() {
        assert_eq!(format_ms(Some(14.2)), "14 ms");
        assert_eq!(format_ms(Some(0.84)), "0.8 ms");
        assert_eq!(format_ms(None), "--");
        assert_eq!(format_ms(Some(f64::NAN)), "--");
        assert_eq!(format_uptime(42), "42s");
        assert_eq!(format_uptime(300), "5m");
        assert_eq!(format_uptime(7500), "2h 05m");
        assert_eq!(format_uptime(3 * 86_400 + 4 * 3600), "3d 4h");
    }

    #[test]
    fn nice_ceilings() {
        assert_eq!(nice_max(0.0, 100.0), 100.0);
        assert_eq!(nice_max(130.0, 100.0), 200.0);
        assert_eq!(nice_max(420.0, 100.0), 500.0);
        assert_eq!(nice_max(501.0, 100.0), 1000.0);
        assert_eq!(nice_max(1.0, 0.0), 1.0);
        assert_eq!(nice_max(f64::NAN, 10.0), 10.0);
        assert_eq!(nice_rate_max(4_700_000.0, 0.0), 5.0 * 1024.0 * 1024.0);
        assert_eq!(nice_rate_max(0.0, 100.0 * 1024.0), 100.0 * 1024.0);
    }

    #[test]
    fn base64() {
        assert_eq!(base64_decode("Zm9vYmFy").unwrap(), b"foobar");
        assert_eq!(base64_decode("Zm9v\nYg==").unwrap(), b"foob");
        assert_eq!(base64_decode("").unwrap(), b"");
        assert!(base64_decode("a$").is_none());
    }
}
