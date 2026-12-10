//! 64-bit internal precision Audio EQ Cookbook biquads (Direct-Form II Transposed).
//!
//! Processing uses `f64` state accumulators even on `f32` audio buffers so sub-bass filters
//! (`20–60 Hz` at `48–192 kHz`) stay completely free of quantization noise and limit cycles.

use std::f64::consts::{LN_2, PI};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    Peaking,
    LowShelf,
    HighShelf,
    HighPass,
    LowPass,
}

#[derive(Clone, Copy, Debug)]
pub struct BiquadCoeffs {
    pub b0: f64,
    pub b1: f64,
    pub b2: f64,
    pub a1: f64,
    pub a2: f64,
    pub bypass: bool,
}

impl Default for BiquadCoeffs {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl BiquadCoeffs {
    pub const IDENTITY: Self = Self {
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
        a1: 0.0,
        a2: 0.0,
        bypass: true,
    };

    pub fn design(kind: FilterKind, sample_rate: f64, freq_hz: f64, gain_db: f64, q: f64) -> Self {
        let sr = sample_rate.max(8_000.0);
        let nyquist = sr * 0.495;
        let f0 = freq_hz.clamp(10.0, nyquist);
        let q = q.clamp(0.1, 24.0);

        if matches!(kind, FilterKind::Peaking | FilterKind::LowShelf | FilterKind::HighShelf)
            && gain_db.abs() < 0.01
        {
            return Self::IDENTITY;
        }

        let w0 = 2.0 * PI * f0 / sr;
        let (sin_w0, cos_w0) = w0.sin_cos();
        let alpha = sin_w0 / (2.0 * q);
        let a = 10.0_f64.powf(gain_db / 40.0);

        let (b0, b1, b2, a0, a1, a2) = match kind {
            FilterKind::Peaking => (
                1.0 + alpha * a,
                -2.0 * cos_w0,
                1.0 - alpha * a,
                1.0 + alpha / a,
                -2.0 * cos_w0,
                1.0 - alpha / a,
            ),
            FilterKind::LowShelf => {
                let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                    2.0 * a * ((a - 1.0) - (a + 1.0) * cos_w0),
                    a * ((a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                    (a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                    -2.0 * ((a - 1.0) + (a + 1.0) * cos_w0),
                    (a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
                )
            }
            FilterKind::HighShelf => {
                let two_sqrt_a_alpha = 2.0 * a.sqrt() * alpha;
                (
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 + two_sqrt_a_alpha),
                    -2.0 * a * ((a - 1.0) + (a + 1.0) * cos_w0),
                    a * ((a + 1.0) + (a - 1.0) * cos_w0 - two_sqrt_a_alpha),
                    (a + 1.0) - (a - 1.0) * cos_w0 + two_sqrt_a_alpha,
                    2.0 * ((a - 1.0) - (a + 1.0) * cos_w0),
                    (a + 1.0) - (a - 1.0) * cos_w0 - two_sqrt_a_alpha,
                )
            }
            FilterKind::HighPass => (
                (1.0 + cos_w0) * 0.5,
                -(1.0 + cos_w0),
                (1.0 + cos_w0) * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
            FilterKind::LowPass => (
                (1.0 - cos_w0) * 0.5,
                1.0 - cos_w0,
                (1.0 - cos_w0) * 0.5,
                1.0 + alpha,
                -2.0 * cos_w0,
                1.0 - alpha,
            ),
        };

        if a0.abs() < 1e-12 || !a0.is_finite() {
            return Self::IDENTITY;
        }
        let inv_a0 = 1.0 / a0;
        let _ = LN_2;
        Self {
            b0: b0 * inv_a0,
            b1: b1 * inv_a0,
            b2: b2 * inv_a0,
            a1: a1 * inv_a0,
            a2: a2 * inv_a0,
            bypass: false,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct StereoBiquad {
    pub coeffs: BiquadCoeffs,
    z1_l: f64,
    z2_l: f64,
    z1_r: f64,
    z2_r: f64,
}

impl StereoBiquad {
    pub fn reset(&mut self) {
        self.z1_l = 0.0;
        self.z2_l = 0.0;
        self.z1_r = 0.0;
        self.z2_r = 0.0;
    }

    #[inline(always)]
    pub fn process_frame(&mut self, l: f64, r: f64) -> (f64, f64) {
        let c = &self.coeffs;
        if c.bypass {
            return (l, r);
        }
        let out_l = c.b0 * l + self.z1_l;
        self.z1_l = c.b1 * l - c.a1 * out_l + self.z2_l;
        self.z2_l = c.b2 * l - c.a2 * out_l;

        let out_r = c.b0 * r + self.z1_r;
        self.z1_r = c.b1 * r - c.a1 * out_r + self.z2_r;
        self.z2_r = c.b2 * r - c.a2 * out_r;

        // Flush tiny denormals to zero so silent passages cost zero extra CPU cycles.
        if self.z1_l.abs() < 1e-24 {
            self.z1_l = 0.0;
        }
        if self.z2_l.abs() < 1e-24 {
            self.z2_l = 0.0;
        }
        if self.z1_r.abs() < 1e-24 {
            self.z1_r = 0.0;
        }
        if self.z2_r.abs() < 1e-24 {
            self.z2_r = 0.0;
        }
        (out_l, out_r)
    }

    pub fn process_interleaved(&mut self, stereo: &mut [f32]) {
        if self.coeffs.bypass {
            return;
        }
        for frame in stereo.chunks_exact_mut(2) {
            let (l, r) = self.process_frame(frame[0] as f64, frame[1] as f64);
            frame[0] = l as f32;
            frame[1] = r as f32;
        }
    }
}

/// VLC/ISO 10-band center frequencies matching Koda's graphic equalizer UI (`31 Hz … 16 kHz`).
pub const GRAPHIC_10_FREQS: [f64; 10] = [
    31.25, 62.5, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
];
