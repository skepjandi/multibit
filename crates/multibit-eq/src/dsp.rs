//! Signal-processing building blocks: graphic EQ design, loudness contours, delay.

use rustfft::{num_complex::Complex, FftPlanner};
use std::f64::consts::PI;

const DESIGN_SIZE: usize = 16_384;
const DESIGN_TAPS: usize = 8_192;

/// Gain in dB at `freq` for sorted `(frequency, gain)` points: linear in log-frequency between
/// points and constant beyond the first and last.
pub fn interpolate_db(points: &[(f64, f64)], freq: f64) -> f64 {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return 0.0;
    };
    if freq <= first.0 {
        return first.1;
    }
    if freq >= last.0 {
        return last.1;
    }
    let upper = points.partition_point(|p| p.0 <= freq);
    let (f0, g0) = points[upper - 1];
    let (f1, g1) = points[upper];
    if f1 <= f0 {
        return g0;
    }
    g0 + (g1 - g0) * (freq.ln() - f0.ln()) / (f1.ln() - f0.ln())
}

/// Minimum-phase FIR realising a magnitude response given in dB by `gain_at(freq)`.
/// Designed with the cepstral method, so latency stays low.
pub fn minimum_phase_fir(gain_at: &dyn Fn(f64) -> f64, sample_rate: f64) -> Vec<f32> {
    let n = DESIGN_SIZE;
    let mut planner = FftPlanner::<f64>::new();
    let forward = planner.plan_fft_forward(n);
    let inverse = planner.plan_fft_inverse(n);

    let mut spectrum: Vec<Complex<f64>> = (0..n)
        .map(|k| {
            let bin = if k <= n / 2 { k } else { n - k };
            let freq = bin as f64 * sample_rate / n as f64;
            let db = gain_at(freq.max(1.0));
            Complex::new(db * std::f64::consts::LN_10 / 20.0, 0.0)
        })
        .collect();
    // Real cepstrum of the log magnitude.
    inverse.process(&mut spectrum);
    let scale = 1.0 / n as f64;
    let mut folded = vec![Complex::new(0.0, 0.0); n];
    folded[0] = spectrum[0] * scale;
    for i in 1..n / 2 {
        folded[i] = spectrum[i] * (2.0 * scale);
    }
    folded[n / 2] = spectrum[n / 2] * scale;
    forward.process(&mut folded);
    for v in &mut folded {
        *v = v.exp();
    }
    inverse.process(&mut folded);
    let mut taps: Vec<f32> = folded
        .iter()
        .take(DESIGN_TAPS)
        .map(|v| (v.re * scale) as f32)
        .collect();
    // Fade the last tenth so truncation does not ring.
    let fade = DESIGN_TAPS / 10;
    for i in 0..fade {
        let w = 0.5 * (1.0 + (PI * i as f64 / fade as f64).cos()) as f32;
        taps[DESIGN_TAPS - fade + i] *= w;
    }
    while taps.len() > 1 && taps.last().is_some_and(|t| t.abs() < 1e-9) {
        taps.pop();
    }
    taps
}

// ISO 226:2003 equal-loudness contour parameters.
const ISO_FREQ: [f64; 29] = [
    20.0, 25.0, 31.5, 40.0, 50.0, 63.0, 80.0, 100.0, 125.0, 160.0, 200.0, 250.0, 315.0, 400.0,
    500.0, 630.0, 800.0, 1000.0, 1250.0, 1600.0, 2000.0, 2500.0, 3150.0, 4000.0, 5000.0, 6300.0,
    8000.0, 10000.0, 12500.0,
];
const ISO_AF: [f64; 29] = [
    0.532, 0.506, 0.480, 0.455, 0.432, 0.409, 0.387, 0.367, 0.349, 0.330, 0.315, 0.301, 0.288,
    0.276, 0.267, 0.259, 0.253, 0.250, 0.246, 0.244, 0.243, 0.243, 0.243, 0.242, 0.242, 0.245,
    0.254, 0.271, 0.301,
];
const ISO_LU: [f64; 29] = [
    -31.6, -27.2, -23.0, -19.1, -15.9, -13.0, -10.3, -8.1, -6.2, -4.5, -3.1, -2.0, -1.1, -0.4, 0.0,
    0.3, 0.5, 0.0, -2.7, -4.1, -1.0, 1.7, 2.5, 1.2, -2.1, -7.1, -11.2, -10.7, -3.1,
];
const ISO_TF: [f64; 29] = [
    78.5, 68.7, 59.5, 51.1, 44.0, 37.5, 31.5, 26.5, 22.1, 17.9, 14.4, 11.4, 8.6, 6.2, 4.4, 3.0,
    2.2, 2.4, 3.5, 1.7, -1.3, -4.2, -6.0, -5.4, -1.5, 6.0, 12.6, 13.9, 12.3,
];

/// Sound pressure level (dB) at table index `i` that is perceived as `phon` loud.
fn contour_spl(i: usize, phon: f64) -> f64 {
    let af = ISO_AF[i];
    let a = 4.47e-3 * (10f64.powf(0.025 * phon) - 1.15)
        + (0.4 * 10f64.powf((ISO_TF[i] + ISO_LU[i]) / 10.0 - 9.0)).powf(af);
    10.0 / af * a.log10() - ISO_LU[i] + 94.0
}

/// Loudness compensation curve as `(frequency, gain dB)` points: how much each band must change
/// when the listening level falls from `reference_phon` to `current_phon`, scaled by `strength`.
pub fn loudness_curve(reference_phon: f64, current_phon: f64, strength: f64) -> Vec<(f64, f64)> {
    let reference = reference_phon.clamp(20.0, 90.0);
    let current = current_phon.clamp(20.0, 90.0);
    let k1000 = ISO_FREQ.iter().position(|f| *f == 1000.0).unwrap_or(17);
    let relative = |phon: f64, i: usize| contour_spl(i, phon) - contour_spl(k1000, phon);
    ISO_FREQ
        .iter()
        .enumerate()
        .map(|(i, f)| {
            (
                *f,
                strength * (relative(current, i) - relative(reference, i)),
            )
        })
        .collect()
}

/// Ring-buffer delay for one channel.
pub struct Delay {
    buffer: Vec<f32>,
    pos: usize,
}

impl Delay {
    pub fn new(samples: usize) -> Self {
        Self {
            buffer: vec![0.0; samples],
            pos: 0,
        }
    }

    pub fn process(&mut self, samples: &mut [f32]) {
        if self.buffer.is_empty() {
            return;
        }
        for s in samples {
            std::mem::swap(s, &mut self.buffer[self.pos]);
            self.pos = (self.pos + 1) % self.buffer.len();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::convolver::Convolver;

    #[test]
    fn interpolation_is_log_linear_and_clamped() {
        let points = [(100.0, 0.0), (10_000.0, 10.0)];
        assert_eq!(interpolate_db(&points, 50.0), 0.0);
        assert_eq!(interpolate_db(&points, 20_000.0), 10.0);
        assert!((interpolate_db(&points, 1000.0) - 5.0).abs() < 1e-9);
        assert_eq!(interpolate_db(&[], 1000.0), 0.0);
    }

    #[test]
    fn minimum_phase_fir_realises_the_requested_magnitude() {
        let points = [
            (20.0, 6.0),
            (200.0, 6.0),
            (1000.0, 0.0),
            (8000.0, -9.0),
            (20000.0, -9.0),
        ];
        let fs = 48_000.0;
        let taps = minimum_phase_fir(&|f| interpolate_db(&points, f), fs);
        let measure = |freq: f64| {
            let (mut re, mut im) = (0.0, 0.0);
            for (i, t) in taps.iter().enumerate() {
                let a = -2.0 * PI * freq * i as f64 / fs;
                re += f64::from(*t) * a.cos();
                im += f64::from(*t) * a.sin();
            }
            20.0 * re.hypot(im).log10()
        };
        for f in [50.0, 100.0, 1000.0, 5000.0, 12_000.0] {
            let want = interpolate_db(&points, f);
            assert!(
                (measure(f) - want).abs() < 0.5,
                "{f} Hz: {} vs {want}",
                measure(f)
            );
        }
        // Minimum phase: energy sits at the start, so the convolver adds only its own block.
        let early: f32 = taps[..256].iter().map(|t| t * t).sum();
        let total: f32 = taps.iter().map(|t| t * t).sum();
        assert!(early / total > 0.9);
        let mut conv = Convolver::new(&taps, 128);
        let mut out = vec![0.0f32; 1024];
        out[0] = 1.0;
        conv.process(&mut out);
        assert!(out.iter().any(|v| v.abs() > 0.1));
    }

    #[test]
    fn loudness_boosts_bass_more_when_quieter() {
        let quiet = loudness_curve(83.0, 50.0, 1.0);
        let at = |c: &[(f64, f64)], f: f64| interpolate_db(c, f);
        assert!(at(&quiet, 50.0) > 5.0, "50 Hz: {}", at(&quiet, 50.0));
        assert!(at(&quiet, 50.0) > at(&quiet, 500.0));
        assert!(at(&quiet, 1000.0).abs() < 1e-9);
        let same = loudness_curve(83.0, 83.0, 1.0);
        assert!(same.iter().all(|(_, g)| g.abs() < 1e-9));
        let half = loudness_curve(83.0, 50.0, 0.5);
        assert!((at(&half, 50.0) - at(&quiet, 50.0) / 2.0).abs() < 1e-9);
    }

    #[test]
    fn iso_contour_matches_the_standard_at_40_phon() {
        // ISO 226:2003 gives 99.85 dB SPL at 20 Hz and 40.0 dB at 1 kHz for 40 phon.
        assert!((contour_spl(0, 40.0) - 99.85).abs() < 0.1);
        assert!((contour_spl(17, 40.0) - 40.0).abs() < 0.05);
    }

    #[test]
    fn delay_shifts_by_exact_samples_across_chunks() {
        let mut d = Delay::new(3);
        let mut a = [1.0, 2.0];
        let mut b = [3.0, 4.0, 5.0];
        d.process(&mut a);
        d.process(&mut b);
        assert_eq!(a, [0.0, 0.0]);
        assert_eq!(b, [0.0, 1.0, 2.0]);
    }
}
