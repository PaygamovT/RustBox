//! Radix-2 FFT and the log-band spectrum used by the spectrum bars.

use std::f32::consts::PI;

/// In-place FFT; `re.len()` must be a power of two.
pub fn fft(re: &mut [f32], im: &mut [f32]) {
    let n = re.len();
    let mut j = 0;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2;
    while len <= n {
        let ang = -2.0 * PI / len as f32;
        let (wr, wi) = (ang.cos(), ang.sin());
        for start in (0..n).step_by(len) {
            let (mut cr, mut ci) = (1.0f32, 0.0f32);
            for k in 0..len / 2 {
                let (a, b) = (start + k, start + k + len / 2);
                let tr = re[b] * cr - im[b] * ci;
                let ti = re[b] * ci + im[b] * cr;
                re[b] = re[a] - tr;
                im[b] = im[a] - ti;
                re[a] += tr;
                im[a] += ti;
                let ncr = cr * wr - ci * wi;
                ci = cr * wi + ci * wr;
                cr = ncr;
            }
        }
        len <<= 1;
    }
}

/// `bars` values 0..=255 from `samples` (a power-of-two window of mono audio at `rate` Hz):
/// Hann window, magnitude per log-spaced band between 50 Hz and 16 kHz, mapped from -75..-15 dB.
pub fn bands(samples: &[f32], rate: f32, bars: usize) -> Vec<u8> {
    let n = samples.len();
    debug_assert!(n.is_power_of_two());
    let mut re: Vec<f32> = samples
        .iter()
        .enumerate()
        .map(|(i, s)| s * (0.5 - 0.5 * (2.0 * PI * i as f32 / (n as f32 - 1.0)).cos()))
        .collect();
    let mut im = vec![0.0f32; n];
    fft(&mut re, &mut im);
    let mag: Vec<f32> = (0..n / 2).map(|k| (re[k] * re[k] + im[k] * im[k]).sqrt() * 4.0 / n as f32).collect();
    let hz = |k: f32| k * rate / n as f32;
    let (lo, hi) = (50.0f32, (rate / 2.0).min(16_000.0));
    (0..bars)
        .map(|b| {
            let f0 = lo * (hi / lo).powf(b as f32 / bars as f32);
            let f1 = lo * (hi / lo).powf((b + 1) as f32 / bars as f32);
            let k0 = ((f0 / hz(1.0)).floor() as usize).clamp(1, n / 2 - 1);
            let k1 = ((f1 / hz(1.0)).ceil() as usize).clamp(k0 + 1, n / 2);
            let peak = mag[k0..k1].iter().copied().fold(0.0f32, f32::max);
            let db = 20.0 * (peak + 1e-9).log10();
            (((db + 75.0) / 60.0).clamp(0.0, 1.0) * 255.0).round() as u8
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_lights_the_right_band() {
        let rate = 48_000.0;
        let s: Vec<f32> = (0..2048)
            .map(|i| 0.5 * (2.0 * PI * 1000.0 * i as f32 / rate).sin())
            .collect();
        let b = bands(&s, rate, 24);
        let top = b.iter().enumerate().max_by_key(|(_, v)| **v).unwrap().0;
        // 1 kHz on a log axis 50 Hz..16 kHz is at ~ log(20)/log(320) = 0.52 of the way
        assert!((11..=14).contains(&top), "top band {top}");
        assert!(b[0] < b[top] && b[23] < b[top]);
    }

    #[test]
    fn silence_is_zero() {
        assert!(bands(&vec![0.0; 1024], 44_100.0, 8).iter().all(|v| *v == 0));
    }
}
