//! Filter definitions (the `Filter:` command), biquad design and frequency response.
//!
//! Every second-order type is designed from an analog prototype in normalized frequency
//! (`s' = s / w0`) and mapped with the bilinear transform at the pre-warped centre frequency,
//! which is exactly how the well-known audio-EQ cookbook formulas are derived.

use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, SQRT_2};

/// Q used by the pass, band and notch types when a line gives none.
pub const DEFAULT_Q: f64 = 1.0 / SQRT_2;

/// Empirical constant of the `LSC x dB` / `HSC x dB` slope-to-Q mapping, fitted to the two
/// documented equivalences `LSC 10.8 dB (gain 5 dB) = Q 0.6473` and `HSC 6 dB (gain -6 dB) = Q 0.4272`.
const SLOPE_K: f64 = 3.4798;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    /// Peaking. `PK`, `PEQ` and `Modal` all design the same bell.
    Peak,
    LowPass,
    HighPass,
    BandPass,
    /// Shelf with centre frequency and optional Q (`LS`, `LSC`).
    LowShelf,
    HighShelf,
    /// First-order shelf (`LS 6dB`).
    LowShelf6,
    HighShelf6,
    /// Second-order shelf with corner frequency (`LS 12dB`): two 6 dB shelves of half the gain.
    LowShelf12,
    HighShelf12,
    Notch,
    AllPass,
}

/// How a filter's width was written on its line.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Width {
    /// Type default.
    Default,
    Q(f64),
    /// `BW Oct x`: bandwidth in octaves.
    Octaves(f64),
    /// `LSC x dB` / `HSC x dB`: shelf slope in dB per octave.
    SlopeDbPerOct(f64),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Filter {
    Biquad {
        kind: Kind,
        fc: f64,
        gain_db: f64,
        width: Width,
    },
    /// `IIR Order m Coefficients b0..bm a0..am`.
    Iir { b: Vec<f64>, a: Vec<f64> },
}

/// Normalized coefficients, `a0 == 1`. `b`/`a` have `order + 1` entries.
#[derive(Debug, Clone, PartialEq)]
pub struct Coefficients {
    pub b: Vec<f64>,
    pub a: Vec<f64>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct FilterError(pub String);

fn bad(message: impl Into<String>) -> FilterError {
    FilterError(message.into())
}

impl Filter {
    pub fn coefficients(&self, sample_rate: f64) -> Result<Coefficients, FilterError> {
        match self {
            Filter::Iir { b, a } => normalize(b.clone(), a.clone()),
            Filter::Biquad {
                kind,
                fc,
                gain_db,
                width,
            } => design(*kind, *fc, *gain_db, *width, sample_rate),
        }
    }
}

fn normalize(mut b: Vec<f64>, mut a: Vec<f64>) -> Result<Coefficients, FilterError> {
    let a0 = *a.first().ok_or_else(|| bad("IIR needs coefficients"))?;
    if a0 == 0.0 || !a0.is_finite() {
        return Err(bad("IIR coefficient a0 must not be zero"));
    }
    b.iter_mut().for_each(|c| *c /= a0);
    a.iter_mut().for_each(|c| *c /= a0);
    Ok(Coefficients { b, a })
}

fn q_of(width: Width, w0: f64) -> Result<f64, FilterError> {
    let q = match width {
        Width::Default => DEFAULT_Q,
        Width::Q(q) => q,
        Width::Octaves(bw) => {
            if bw <= 0.0 {
                return Err(bad("bandwidth must be positive"));
            }
            // Cookbook relation between bandwidth in octaves and Q.
            1.0 / (2.0 * (std::f64::consts::LN_2 / 2.0 * bw * w0 / w0.sin()).sinh())
        }
        Width::SlopeDbPerOct(x) => {
            if x <= 0.0 {
                return Err(bad("shelf slope must be positive"));
            }
            let inverse_square = SLOPE_K * (12.0 / x - 1.0) + 2.0;
            if inverse_square <= 0.0 {
                return Err(bad("shelf slope is too steep for a second-order shelf"));
            }
            1.0 / inverse_square.sqrt()
        }
    };
    if q <= 0.0 || !q.is_finite() {
        return Err(bad("Q must be positive"));
    }
    Ok(q)
}

/// Analog prototype `(n2 s² + n1 s + n0) / (d2 s² + d1 s + d0)` mapped to a digital biquad.
fn bilinear(n: [f64; 3], d: [f64; 3], w0: f64) -> Coefficients {
    let k = (w0 / 2.0).tan();
    let map = |c: [f64; 3]| {
        [
            c[0] + c[1] * k + c[2] * k * k,
            2.0 * (c[2] * k * k - c[0]),
            c[0] - c[1] * k + c[2] * k * k,
        ]
    };
    let (n, d) = (map(n), map(d));
    Coefficients {
        b: n.iter().map(|c| c / d[0]).collect(),
        a: d.iter().map(|c| c / d[0]).collect(),
    }
}

fn design(
    kind: Kind,
    fc: f64,
    gain_db: f64,
    width: Width,
    sample_rate: f64,
) -> Result<Coefficients, FilterError> {
    if !(fc > 0.0 && fc < sample_rate / 2.0) {
        return Err(bad(format!(
            "frequency {fc} Hz must be above 0 and below half the sample rate ({} Hz)",
            sample_rate / 2.0
        )));
    }
    let w0 = 2.0 * PI * fc / sample_rate;
    let a = 10f64.powf(gain_db / 40.0);
    let g = 10f64.powf(gain_db / 20.0);
    let q = || q_of(width, w0);
    Ok(match kind {
        Kind::Peak => {
            let q = q()?;
            bilinear([1.0, a / q, 1.0], [1.0, 1.0 / (a * q), 1.0], w0)
        }
        Kind::LowPass => bilinear([0.0, 0.0, 1.0], [1.0, 1.0 / q()?, 1.0], w0),
        Kind::HighPass => bilinear([1.0, 0.0, 0.0], [1.0, 1.0 / q()?, 1.0], w0),
        Kind::BandPass => {
            let q = q()?;
            bilinear([0.0, 1.0 / q, 0.0], [1.0, 1.0 / q, 1.0], w0)
        }
        Kind::Notch => bilinear([1.0, 0.0, 1.0], [1.0, 1.0 / q()?, 1.0], w0),
        Kind::AllPass => {
            let q = q()?;
            bilinear([1.0, -1.0 / q, 1.0], [1.0, 1.0 / q, 1.0], w0)
        }
        Kind::LowShelf => {
            let r = a.sqrt() / q()?;
            bilinear([a, r * a, a * a], [a, r, 1.0], w0)
        }
        Kind::HighShelf => {
            let r = a.sqrt() / q()?;
            bilinear([a * a, r * a, a], [1.0, r, a], w0)
        }
        Kind::LowShelf6 => bilinear([0.0, 1.0, g], [0.0, 1.0, 1.0], w0),
        Kind::HighShelf6 => bilinear([0.0, g, 1.0], [0.0, 1.0, 1.0], w0),
        // Two identical first-order shelves of half the gain, written as one second-order section.
        Kind::LowShelf12 => {
            let h = g.sqrt();
            bilinear([1.0, 2.0 * h, h * h], [1.0, 2.0, 1.0], w0)
        }
        Kind::HighShelf12 => {
            let h = g.sqrt();
            bilinear([h * h, 2.0 * h, 1.0], [1.0, 2.0, 1.0], w0)
        }
    })
}

impl Coefficients {
    /// `|H(e^{jw})|` at `freq` Hz, as a complex value (re, im).
    pub fn response(&self, freq: f64, sample_rate: f64) -> (f64, f64) {
        let w = 2.0 * PI * freq / sample_rate;
        let eval = |c: &[f64]| {
            c.iter().enumerate().fold((0.0, 0.0), |(re, im), (k, v)| {
                let angle = -w * k as f64;
                (re + v * angle.cos(), im + v * angle.sin())
            })
        };
        let (nr, ni) = eval(&self.b);
        let (dr, di) = eval(&self.a);
        let denom = dr * dr + di * di;
        if denom == 0.0 {
            return (f64::INFINITY, 0.0);
        }
        ((nr * dr + ni * di) / denom, (ni * dr - nr * di) / denom)
    }

    pub fn magnitude_db(&self, freq: f64, sample_rate: f64) -> f64 {
        let (re, im) = self.response(freq, sample_rate);
        20.0 * re.hypot(im).max(1e-12).log10()
    }
}

/// Direct form II transposed filter of any order, one channel.
#[derive(Debug, Clone)]
pub struct Biquad {
    b: Vec<f64>,
    a: Vec<f64>,
    state: Vec<f64>,
}

impl Biquad {
    pub fn new(c: &Coefficients) -> Self {
        let order = c.b.len().max(c.a.len());
        let mut b = c.b.clone();
        let mut a = c.a.clone();
        b.resize(order, 0.0);
        a.resize(order, 0.0);
        Self {
            b,
            a,
            state: vec![0.0; order.saturating_sub(1)],
        }
    }

    #[inline]
    pub fn process(&mut self, input: f32) -> f32 {
        let x = f64::from(input);
        if self.state.is_empty() {
            return (self.b[0] * x) as f32;
        }
        let y = self.b[0] * x + self.state[0];
        let n = self.state.len();
        for i in 0..n - 1 {
            self.state[i] = self.b[i + 1] * x - self.a[i + 1] * y + self.state[i + 1];
        }
        self.state[n - 1] = self.b[n] * x - self.a[n] * y;
        y as f32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f64 = 48_000.0;

    fn biquad(kind: Kind, fc: f64, gain_db: f64, width: Width) -> Coefficients {
        Filter::Biquad {
            kind,
            fc,
            gain_db,
            width,
        }
        .coefficients(FS)
        .unwrap()
    }

    #[test]
    fn peak_gain_at_centre_and_flat_far_away() {
        let c = biquad(Kind::Peak, 1000.0, -6.0, Width::Q(2.0));
        assert!((c.magnitude_db(1000.0, FS) + 6.0).abs() < 1e-6);
        assert!(c.magnitude_db(20.0, FS).abs() < 0.05);
        assert!(c.magnitude_db(20_000.0, FS).abs() < 0.8);
    }

    #[test]
    fn matches_the_cookbook_peaking_coefficients() {
        // b0 = (1 + alpha*A) / (1 + alpha/A) for alpha = sin(w0) / (2 Q)
        let (fc, q, gain) = (1000.0_f64, 2.0_f64, 6.0_f64);
        let w0 = 2.0 * PI * fc / FS;
        let alpha = w0.sin() / (2.0 * q);
        let a = 10f64.powf(gain / 40.0);
        let expect_b0 = (1.0 + alpha * a) / (1.0 + alpha / a);
        let c = biquad(Kind::Peak, fc, gain, Width::Q(q));
        assert!((c.b[0] - expect_b0).abs() < 1e-12);
    }

    #[test]
    fn pass_filters_are_minus_3db_at_fc_for_default_q() {
        let lp = biquad(Kind::LowPass, 8000.0, 0.0, Width::Default);
        let hp = biquad(Kind::HighPass, 30.0, 0.0, Width::Default);
        assert!((lp.magnitude_db(8000.0, FS) + 3.01).abs() < 0.01);
        assert!((hp.magnitude_db(30.0, FS) + 3.01).abs() < 0.01);
        assert!(lp.magnitude_db(100.0, FS).abs() < 0.01);
        assert!(hp.magnitude_db(10_000.0, FS).abs() < 0.01);
    }

    #[test]
    fn band_pass_is_unity_at_centre_and_notch_is_deep() {
        let bp = biquad(Kind::BandPass, 1000.0, 0.0, Width::Q(0.1));
        assert!(bp.magnitude_db(1000.0, FS).abs() < 1e-6);
        let notch = biquad(Kind::Notch, 800.0, 0.0, Width::Default);
        assert!(notch.magnitude_db(800.0, FS) < -100.0);
    }

    #[test]
    fn all_pass_is_flat() {
        let ap = biquad(Kind::AllPass, 900.0, 0.0, Width::Q(0.707));
        for f in [50.0, 900.0, 5000.0] {
            assert!(ap.magnitude_db(f, FS).abs() < 1e-6);
        }
    }

    #[test]
    fn shelves_reach_their_gain() {
        let ls = biquad(Kind::LowShelf, 300.0, 5.0, Width::Default);
        assert!((ls.magnitude_db(10.0, FS) - 5.0).abs() < 0.05);
        assert!(ls.magnitude_db(20_000.0, FS).abs() < 0.05);
        let hs = biquad(Kind::HighShelf, 1000.0, -3.0, Width::Default);
        assert!((hs.magnitude_db(20_000.0, FS) + 3.0).abs() < 0.2);
        let hs6 = biquad(Kind::HighShelf6, 12_000.0, 10.0, Width::Default);
        assert!(hs6.magnitude_db(100.0, FS).abs() < 0.1);
        let ls12 = biquad(Kind::LowShelf12, 2000.0, -5.0, Width::Default);
        assert!((ls12.magnitude_db(20.0, FS) + 5.0).abs() < 0.05);
    }

    #[test]
    fn slope_form_equals_the_documented_q_form() {
        let slope = biquad(Kind::LowShelf, 300.0, 5.0, Width::SlopeDbPerOct(10.8));
        let q = biquad(Kind::LowShelf, 300.0, 5.0, Width::Q(0.6473));
        for (x, y) in slope.b.iter().zip(&q.b).chain(slope.a.iter().zip(&q.a)) {
            assert!((x - y).abs() < 1e-4);
        }
        let slope = biquad(Kind::HighShelf, 100.0, -6.0, Width::SlopeDbPerOct(6.0));
        let q = biquad(Kind::HighShelf, 100.0, -6.0, Width::Q(0.4272));
        for (x, y) in slope.b.iter().zip(&q.b) {
            assert!((x - y).abs() < 1e-4);
        }
    }

    #[test]
    fn bandwidth_in_octaves_matches_q() {
        let bw = biquad(Kind::Peak, 100.0, 1.0, Width::Octaves(0.167));
        let w0 = 2.0 * PI * 100.0 / FS;
        let q = 1.0 / (2.0 * (std::f64::consts::LN_2 / 2.0 * 0.167 * w0 / w0.sin()).sinh());
        let by_q = biquad(Kind::Peak, 100.0, 1.0, Width::Q(q));
        assert_eq!(bw, by_q);
    }

    #[test]
    fn rejects_bad_frequency_and_width() {
        let f = |fc, width| Filter::Biquad {
            kind: Kind::Peak,
            fc,
            gain_db: 1.0,
            width,
        };
        assert!(f(30_000.0, Width::Q(1.0)).coefficients(FS).is_err());
        assert!(f(0.0, Width::Q(1.0)).coefficients(FS).is_err());
        assert!(f(100.0, Width::Q(0.0)).coefficients(FS).is_err());
        assert!(f(100.0, Width::Octaves(-1.0)).coefficients(FS).is_err());
    }

    #[test]
    fn iir_example_from_the_reference_is_a_lowpass() {
        let f = Filter::Iir {
            b: vec![0.0380602, 0.0761205, 0.0380602],
            a: vec![1.2706, -1.84776, 0.729402],
        };
        let c = f.coefficients(FS).unwrap();
        assert!(c.magnitude_db(100.0, FS) > -1.0 || c.magnitude_db(100.0, FS).abs() < 6.0);
        assert!(c.magnitude_db(20_000.0, FS) < -20.0);
        assert!(Filter::Iir {
            b: vec![1.0],
            a: vec![0.0]
        }
        .coefficients(FS)
        .is_err());
    }

    #[test]
    fn time_domain_filter_matches_the_response() {
        let c = biquad(Kind::Peak, 1000.0, 6.0, Width::Q(1.0));
        let mut filter = Biquad::new(&c);
        let n = 48_000;
        let mut peak = 0.0f32;
        for i in 0..n {
            let x = (2.0 * PI * 1000.0 * i as f64 / FS).sin() as f32;
            let y = filter.process(x);
            if i > n / 2 {
                peak = peak.max(y.abs());
            }
        }
        let measured = 20.0 * f64::from(peak).log10();
        assert!((measured - 6.0).abs() < 0.05, "measured {measured}");
    }

    #[test]
    fn higher_order_iir_runs() {
        let c = Coefficients {
            b: vec![1.0, 0.0, 0.0, 0.0],
            a: vec![1.0, 0.0, 0.0, 0.0],
        };
        let mut f = Biquad::new(&c);
        assert_eq!(f.process(0.5), 0.5);
        let delay = Coefficients {
            b: vec![0.0, 0.0, 0.0, 1.0],
            a: vec![1.0, 0.0, 0.0, 0.0],
        };
        let mut f = Biquad::new(&delay);
        let out: Vec<f32> = [1.0, 0.0, 0.0, 0.0, 0.0]
            .iter()
            .map(|x| f.process(*x))
            .collect();
        assert_eq!(out, vec![0.0, 0.0, 0.0, 1.0, 0.0]);
    }
}
