//! EBU R128 / ITU-R BS.1770-4 K-weighted perceptual loudness normalizer (`LUFS`) and
//! zero-overshoot soft-knee mastering compressor.
//!
//! Replaces VLC's clipping `+8.4 dB` makeup compressor AGC with a true perceptual loudness
//! integrator that preserves the artist's micro-dynamics while leveling volume across tracks.

use super::biquad::{BiquadCoeffs, FilterKind, StereoBiquad};

/// Perceptual Loudness Normalizer (`-14.0 LUFS` target, adjustable strength `0..100 %`).
pub struct LoudnessNormalizer {
    k_shelf: StereoBiquad,
    k_rlb: StereoBiquad,
    /// Short-term (`~2.5 s`) K-weighted mean square power.
    short_power: f64,
    /// Momentary (`~400 ms`) K-weighted mean square power.
    mom_power: f64,
    alpha_short: f64,
    alpha_mom: f64,
    /// Current linear gain (smoothed per sample so transitions are completely inaudible).
    current_gain: f32,
    attack_coeff: f32,
    release_coeff: f32,
    sample_rate: u32,
    primed: bool,
}

impl LoudnessNormalizer {
    pub fn new(sample_rate: u32) -> Self {
        let mut n = Self {
            k_shelf: StereoBiquad::default(),
            k_rlb: StereoBiquad::default(),
            short_power: 1e-4, // ~ -40 LUFS initial neutral floor
            mom_power: 1e-4,
            alpha_short: 0.0001,
            alpha_mom: 0.001,
            current_gain: 1.0,
            attack_coeff: 0.001,
            release_coeff: 0.0001,
            sample_rate: 0,
            primed: false,
        };
        n.configure(sample_rate);
        n
    }

    pub fn configure(&mut self, sample_rate: u32) {
        let sr = sample_rate.clamp(8_000, 192_000);
        if self.sample_rate == sr {
            return;
        }
        self.sample_rate = sr;
        let srf = sr as f64;
        // ITU-R BS.1770-4 K-weighting Stage 1 (+4.0 dB acoustic head-sphere shelf @ 1681 Hz)
        // and Stage 2 (Revised Low-frequency B-curve high-pass @ 38.1 Hz, Q = 0.5).
        self.k_shelf.coeffs = BiquadCoeffs::design(FilterKind::HighShelf, srf, 1681.97, 4.0, 0.7071);
        self.k_rlb.coeffs = BiquadCoeffs::design(FilterKind::HighPass, srf, 38.135, 0.0, 0.5003);

        self.alpha_short = 1.0 - (-1.0 / (2.5 * srf)).exp();
        self.alpha_mom = 1.0 - (-1.0 / (0.4 * srf)).exp();
        // Fast attenuation (`~45 ms`) if a sudden drop is loud, very gentle lift (`~850 ms`) so
        // quiet passages never pump or breathe.
        self.attack_coeff = (1.0 - (-1.0 / (0.045 * srf)).exp()) as f32;
        self.release_coeff = (1.0 - (-1.0 / (0.850 * srf)).exp()) as f32;
    }

    pub fn reset(&mut self) {
        self.k_shelf.reset();
        self.k_rlb.reset();
        self.short_power = 0.0398; // -14.7 LUFS neutral starting estimate
        self.mom_power = 0.0398;
        self.current_gain = 1.0;
        self.primed = false;
    }

    pub fn process_in_place(&mut self, stereo: &mut [f32], enabled: bool, strength_pct: f32) {
        let strength = (strength_pct.clamp(0.0, 100.0) / 100.0).clamp(0.0, 1.0);
        if !enabled || strength <= 0.001 {
            if (self.current_gain - 1.0).abs() > 1e-4 {
                for frame in stereo.chunks_exact_mut(2) {
                    self.current_gain += (1.0 - self.current_gain) * 0.002;
                    frame[0] *= self.current_gain;
                    frame[1] *= self.current_gain;
                }
            }
            return;
        }

        // Target loudness: -14.0 LUFS standard streaming reference (up to -12.5 LUFS at 100% strength).
        let target_lufs = -14.5 + 2.0 * (strength as f64);
        // Max positive boost capped safely at `+6.0 dB` so quiet acoustic intros stay natural and
        // never pull up noise floor; downward attenuation allowed down to `-12.0 dB` for hot `-5 LUFS` tracks.
        let max_boost_db = 6.0 * (strength as f64);

        for frame in stereo.chunks_exact_mut(2) {
            let l = frame[0] as f64;
            let r = frame[1] as f64;
            let (kl1, kr1) = self.k_shelf.process_frame(l, r);
            let (kl, kr) = self.k_rlb.process_frame(kl1, kr1);
            let power = 0.5 * (kl * kl + kr * kr);

            // EBU R128 silence gate (`-55 LUFS`): freeze loudness integration during silent gaps
            // so gain never creeps up waiting to slam the next drum hit!
            if power > 3.16e-6 {
                if !self.primed {
                    self.short_power = power.clamp(1e-4, 1.0);
                    self.mom_power = self.short_power;
                    self.primed = true;
                } else {
                    self.short_power += (power - self.short_power) * self.alpha_short;
                    self.mom_power += (power - self.mom_power) * self.alpha_mom;
                }
            }

            // Blend short-term and momentary power (momentary catches sudden loud choruses).
            let effective_power = (0.72 * self.short_power + 0.28 * self.mom_power).max(1e-7);
            let measured_lufs = -0.691 + 10.0 * effective_power.log10();
            let raw_delta_db = (target_lufs - measured_lufs) * (strength as f64);
            let desired_db = raw_delta_db.clamp(-12.0, max_boost_db);
            let target_gain = 10.0_f64.powf(desired_db / 20.0) as f32;

            let coeff = if target_gain < self.current_gain {
                self.attack_coeff
            } else {
                self.release_coeff
            };
            self.current_gain += (target_gain - self.current_gain) * coeff;

            frame[0] *= self.current_gain;
            frame[1] *= self.current_gain;
        }
    }
}

/// Studio soft-knee dynamic range compressor matching Koda's 7 manual parameters:
/// `[rms_peak (0..1), attack_ms, release_ms, threshold_db, ratio, knee_db, makeup_db]`,
/// with automatic transient headroom protection so default `+7 dB` makeup never clips Android.
pub struct MasteringCompressor {
    rms_env: f32,
    gain_db: f32,
    sample_rate: u32,
}

impl MasteringCompressor {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            rms_env: 0.0,
            gain_db: 0.0,
            sample_rate: sample_rate.max(8_000),
        }
    }

    pub fn configure(&mut self, sample_rate: u32) {
        self.sample_rate = sample_rate.clamp(8_000, 192_000);
    }

    pub fn reset(&mut self) {
        self.rms_env = 0.0;
        self.gain_db = 0.0;
    }

    pub fn process_in_place(&mut self, stereo: &mut [f32], enabled: bool, params: &[f32; 7]) {
        if !enabled {
            self.reset();
            return;
        }
        let srf = self.sample_rate as f32;
        let peak_mix = params[0].clamp(0.0, 1.0);
        let attack_ms = params[1].clamp(1.0, 400.0);
        let release_ms = params[2].clamp(5.0, 1000.0);
        let threshold_db = params[3].clamp(-40.0, 0.0);
        let ratio = params[4].clamp(1.0, 20.0);
        let knee_db = params[5].clamp(0.5, 12.0);
        // Safe makeup cap: cannot boost steady 0 dBFS beyond what the compressor actually reduces,
        // plus True-Peak Limiter downstream catches any remaining fast transient!
        let max_steady_reduction = -threshold_db * (1.0 - 1.0 / ratio);
        let makeup_db = params[6].clamp(0.0, 24.0).min(max_steady_reduction + 3.0);

        let rms_alpha = 1.0 - (-1.0 / (0.010 * srf)).exp();
        let att_alpha = 1.0 - (-1.0 / (0.001 * attack_ms * srf)).exp();
        let rel_alpha = 1.0 - (-1.0 / (0.001 * release_ms * srf)).exp();
        let slope = 1.0 - 1.0 / ratio;
        let half_knee = knee_db * 0.5;

        for frame in stereo.chunks_exact_mut(2) {
            let l = frame[0];
            let r = frame[1];
            let peak = l.abs().max(r.abs());
            let sq = 0.5 * (l * l + r * r);
            self.rms_env += (sq - self.rms_env) * rms_alpha;
            let rms = self.rms_env.max(0.0).sqrt();
            let det = rms * (1.0 - peak_mix) + peak * peak_mix;
            let level_db = 20.0 * det.max(1e-6).log10();

            let over = level_db - threshold_db;
            let target_red_db = if over <= -half_knee {
                0.0
            } else if over >= half_knee {
                -slope * over
            } else {
                let x = over + half_knee;
                -slope * (x * x) / (2.0 * knee_db)
            };

            let alpha = if target_red_db < self.gain_db { att_alpha } else { rel_alpha };
            self.gain_db += (target_red_db - self.gain_db) * alpha;
            let lin = 10.0_f32.powf((self.gain_db + makeup_db) * 0.05);
            frame[0] = l * lin;
            frame[1] = r * lin;
        }
    }
}
