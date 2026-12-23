//! Koda DeepSound: Unified pure-Rust `f32`/`f64` post-decode DSP audio engine.
//!
//! Runs identical code on Windows x64 and Android ARM64 with:
//! - Zero heap allocations on the real-time audio thread.
//! - Zero CPU overhead (`0.00 %`) when all stages are bypassed or Bit-Perfect mode is active.
//! - 64-bit internal biquads for 10-band EQ + Studio Parametric PEQ + zero-copy AutoEq headphone curves.
//! - Semitone pitch shifter: Signalsmith Stretch phase vocoder with formant compensation.
//! - EBU R128 / ITU-R BS.1770-4 K-weighted perceptual loudness normalizer (`LUFS`).
//! - Psychoacoustic Sub-Bass (`22 Hz` subsonic cut + `68 Hz` shelf + warm harmonics).
//! - Meier binaural crossfeed + Mid/Side width + room ambience (diffuser + 8-line FDN, presets).
//! - `1.5 ms` Lookahead True-Peak Brickwall Limiter (`-0.8 dBTP`) guaranteeing zero digital clipping.

pub mod autoeq;
pub mod biquad;
pub mod limiter;
pub mod loudness;
pub mod pitch;
pub mod spatial;

use std::sync::atomic::{AtomicU32, Ordering};

use autoeq::AUTOEQ_PROFILES;
use biquad::{BiquadCoeffs, FilterKind, StereoBiquad, GRAPHIC_10_FREQS};
use limiter::TruePeakLimiter;
use loudness::{LoudnessNormalizer, MasteringCompressor};
use pitch::PitchShifter;
use spatial::{BinauralStereoStage, PsychoacousticBass, StudioRoomAmbience};

use crate::vlc::{Effects, EQ_BANDS, EQ_UNITY_PREAMP};

/// Latest True-Peak Limiter gain reduction (in dB, `0.0` or negative), readable lock-free by UI.
static LATEST_LIMITER_GR_DB: AtomicU32 = AtomicU32::new(0);

pub fn latest_limiter_gr_db() -> f32 {
    f32::from_bits(LATEST_LIMITER_GR_DB.load(Ordering::Relaxed))
}

const MAX_EQ_BIQUADS: usize = 23; // 10 graphic + up to 10 AutoEq + 3 Studio parametric nodes

pub struct DspChain {
    sample_rate: u32,
    pitch: PitchShifter,
    loudness: LoudnessNormalizer,
    compressor: MasteringCompressor,
    eq_biquads: [StereoBiquad; MAX_EQ_BIQUADS],
    active_biquads: usize,
    eq_linear_preamp: f32,
    sub_bass: PsychoacousticBass,
    stereo_stage: BinauralStereoStage,
    room: StudioRoomAmbience,
    limiter: TruePeakLimiter,
    cached_fx: Option<Effects>,
    smoothed_volume: f32,
    vol_initialized: bool,
    was_bypassed: bool,
}

impl DspChain {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.clamp(8_000, 192_000);
        Self {
            sample_rate: sr,
            pitch: PitchShifter::new(sr),
            loudness: LoudnessNormalizer::new(sr),
            compressor: MasteringCompressor::new(sr),
            eq_biquads: [StereoBiquad::default(); MAX_EQ_BIQUADS],
            active_biquads: 0,
            eq_linear_preamp: 1.0,
            sub_bass: PsychoacousticBass::new(sr),
            stereo_stage: BinauralStereoStage::new(sr),
            room: StudioRoomAmbience::new(sr),
            limiter: TruePeakLimiter::new(sr),
            cached_fx: None,
            smoothed_volume: 1.0,
            vol_initialized: false,
            was_bypassed: true,
        }
    }

    /// Delay the chain currently adds (the pitch shifter's, when it is on), in frames.
    pub fn latency_frames(&self) -> usize {
        self.pitch.latency_frames()
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.clamp(8_000, 192_000);
        if self.sample_rate == sr {
            return;
        }
        self.sample_rate = sr;
        self.pitch.configure(sr);
        self.loudness.configure(sr);
        self.compressor.configure(sr);
        self.sub_bass.configure(sr, 0.0);
        self.stereo_stage.configure(sr);
        self.room.configure(sr);
        self.limiter.configure(sr);
        self.cached_fx = None;
    }

    pub fn reset(&mut self) {
        self.pitch.reset();
        self.loudness.reset();
        self.compressor.reset();
        for bq in &mut self.eq_biquads {
            bq.reset();
        }
        self.sub_bass.reset();
        self.stereo_stage.reset();
        self.room.reset();
        self.limiter.reset();
        LATEST_LIMITER_GR_DB.store(0.0f32.to_bits(), Ordering::Relaxed);
    }

    pub fn is_bypass(fx: &Effects, bit_perfect: bool) -> bool {
        if bit_perfect && !fx.any_active() {
            return true;
        }
        !fx.any_active()
    }

    fn rebuild_eq_if_needed(&mut self, fx: &Effects) {
        if self.cached_fx.as_ref() == Some(fx) {
            return;
        }
        let srf = self.sample_rate as f64;
        let mut idx = 0usize;
        let mut net_preamp_db = 0.0f32;

        // 1. AutoEq Headphone Target Curve (active whenever index > 0).
        if fx.autoeq_index > 0 {
            if let Some(profile) = AUTOEQ_PROFILES.get(fx.autoeq_index) {
                net_preamp_db += profile.preamp_db;
                for n in profile.nodes {
                    if idx < MAX_EQ_BIQUADS {
                        self.eq_biquads[idx].coeffs = BiquadCoeffs::design(
                            n.kind,
                            srf,
                            n.freq_hz as f64,
                            n.gain_db as f64,
                            n.q as f64,
                        );
                        idx += 1;
                    }
                }
            }
        }

        // 2. 10-Band Graphic Equalizer.
        if fx.eq_enabled {
            // `EQ_UNITY_PREAMP` (12.0 dB) is 0.0 dB unity in Koda/VLC presets.
            let user_preamp_db = fx.eq_preamp - EQ_UNITY_PREAMP;
            // Automatic smart headroom: if the user boosts adjacent bands heavily without lowering
            // preamp, pad gently so tonal Dynamics stay clean before the True-Peak Limiter.
            let max_boost = fx.eq_bands.iter().copied().fold(0.0f32, f32::max);
            let auto_pad = if user_preamp_db >= -0.5 && max_boost > 6.0 {
                -(max_boost - 6.0) * 0.35
            } else {
                0.0
            };
            net_preamp_db += user_preamp_db + auto_pad;

            for band in 0..EQ_BANDS {
                let gain = fx.eq_bands[band];
                if gain.abs() >= 0.05 && idx < MAX_EQ_BIQUADS {
                    let kind = if band == 0 {
                        FilterKind::LowShelf
                    } else if band == EQ_BANDS - 1 {
                        FilterKind::HighShelf
                    } else {
                        FilterKind::Peaking
                    };
                    let q = if band == 0 || band == EQ_BANDS - 1 { 0.75 } else { 1.414 };
                    self.eq_biquads[idx].coeffs =
                        BiquadCoeffs::design(kind, srf, GRAPHIC_10_FREQS[band], gain as f64, q);
                    idx += 1;
                }
            }
        }

        // 3. Studio Parametric PEQ (active independently of 10-band graphic EQ, and stacks cleanly!).
        if fx.studio_mode {
            let max_studio_boost = fx
                .studio_nodes
                .iter()
                .map(|n| n.gain_db)
                .fold(0.0f32, f32::max);
            if !fx.eq_enabled {
                let user_preamp_db = fx.eq_preamp - EQ_UNITY_PREAMP;
                if user_preamp_db.abs() > 0.05 {
                    net_preamp_db += user_preamp_db;
                } else if max_studio_boost > 6.0 {
                    net_preamp_db += -(max_studio_boost - 6.0) * 0.35;
                }
            }
            for node in &fx.studio_nodes {
                if node.gain_db.abs() >= 0.05 && idx < MAX_EQ_BIQUADS {
                    self.eq_biquads[idx].coeffs = BiquadCoeffs::design(
                        FilterKind::Peaking,
                        srf,
                        (node.freq_hz as f64).clamp(20.0, 20_000.0),
                        (node.gain_db as f64).clamp(-18.0, 18.0),
                        (node.q as f64).clamp(0.2, 12.0),
                    );
                    idx += 1;
                }
            }
        }

        // Clear and reset any newly unused biquad slots.
        for slot in idx..MAX_EQ_BIQUADS {
            self.eq_biquads[slot].coeffs = BiquadCoeffs::IDENTITY;
            self.eq_biquads[slot].reset();
        }
        self.active_biquads = idx;
        self.eq_linear_preamp = 10.0_f32.powf(net_preamp_db.clamp(-24.0, 12.0) / 20.0);
        self.cached_fx = Some(fx.clone());
    }

    /// Processes stereo interleaved `f32` audio in place.
    /// `volume` is linear `0.0 … 2.0` (`1.0 == 100 %`).
    pub fn process_interleaved(
        &mut self,
        stereo: &mut [f32],
        fx: &Effects,
        volume: f32,
        bit_perfect: bool,
    ) {
        if stereo.is_empty() {
            return;
        }
        let target_vol = volume.clamp(0.0, 2.0);
        if !self.vol_initialized {
            self.smoothed_volume = target_vol;
            self.vol_initialized = true;
        }

        // Fast zero-CPU bypass when all effects are off AND volume does not boost above 100%
        // (or when Bit-Perfect mode is explicitly enabled with all effects off).
        let over_unity_vol = !bit_perfect && (target_vol > 1.0001 || self.smoothed_volume > 1.0001);
        if !over_unity_vol && ((bit_perfect && !fx.any_active()) || Self::is_bypass(fx, bit_perfect)) {
            self.was_bypassed = true;
            LATEST_LIMITER_GR_DB.store(0.0f32.to_bits(), Ordering::Relaxed);
            if bit_perfect && (target_vol - 1.0).abs() < 1e-4 && (self.smoothed_volume - 1.0).abs() < 1e-4 {
                return;
            }
            if (self.smoothed_volume - target_vol).abs() < 1e-4 {
                if (target_vol - 1.0).abs() > 1e-4 {
                    for s in stereo.iter_mut() {
                        *s = (*s * target_vol).clamp(-1.0, 1.0);
                    }
                }
            } else {
                for frame in stereo.chunks_exact_mut(2) {
                    self.smoothed_volume += (target_vol - self.smoothed_volume) * 0.008;
                    frame[0] = (frame[0] * self.smoothed_volume).clamp(-1.0, 1.0);
                    frame[1] = (frame[1] * self.smoothed_volume).clamp(-1.0, 1.0);
                }
            }
            return;
        }

        if self.was_bypassed {
            self.reset();
            self.was_bypassed = false;
        }

        self.rebuild_eq_if_needed(fx);

        // 1. Semitone pitch shifter (Signalsmith Stretch; same frame count in and out).
        self.pitch.process_in_place(stereo, fx.pitch_enabled, fx.pitch);

        // 2. Perceptual EBU R128 Loudness Normalizer (`Volumen automático`) & Manual Compressor.
        self.loudness.process_in_place(stereo, fx.agc_enabled, fx.agc);
        self.compressor.process_in_place(stereo, fx.compressor_enabled, &fx.compressor);

        // 3. AutoEq + 10-Band Graphic EQ + Studio Parametric PEQ (64-bit internal biquads).
        if self.active_biquads > 0 || (self.eq_linear_preamp - 1.0).abs() > 1e-4 {
            let pre = self.eq_linear_preamp;
            for frame in stereo.chunks_exact_mut(2) {
                let mut l = (frame[0] * pre) as f64;
                let mut r = (frame[1] * pre) as f64;
                for bq in &mut self.eq_biquads[..self.active_biquads] {
                    (l, r) = bq.process_frame(l, r);
                }
                frame[0] = l as f32;
                frame[1] = r as f32;
            }
        }

        // 4. Psychoacoustic Sub-Bass (`Graves X-Bass`).
        self.sub_bass.process_in_place(stereo, fx.bass_enabled, fx.bass);

        // 5. Binaural Crossfeed + Mid/Side Stereo Widener + Damped Hadamard FDN Studio Room.
        self.stereo_stage.process_in_place(stereo, fx.widen_enabled, &fx.widen);
        self.room.process_in_place(stereo, fx.spatializer_enabled, &fx.spatializer);

        // 6. Smooth deck volume before final True-Peak Limiter so even `150 %` volume never clips!
        for frame in stereo.chunks_exact_mut(2) {
            self.smoothed_volume += (target_vol - self.smoothed_volume) * 0.008;
            frame[0] *= self.smoothed_volume;
            frame[1] *= self.smoothed_volume;
        }

        // 7. 1.5 ms Lookahead True-Peak Brickwall Limiter (`-0.8 dBTP`).
        self.limiter.process_in_place(stereo);
        LATEST_LIMITER_GR_DB.store(self.limiter.last_gr_db.to_bits(), Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn bypass_is_bit_exact_at_unity_volume() {
        let mut dsp = DspChain::new(48_000);
        let fx = Effects::default();
        let original: Vec<f32> = (0..1024)
            .map(|i| 0.75 * (TAU * 440.0 * (i / 2) as f32 / 48_000.0).sin())
            .collect();
        let mut buf = original.clone();
        dsp.process_interleaved(&mut buf, &fx, 1.0, false);
        assert_eq!(buf, original, "dry bypass must not alter a single bit");
    }

    #[test]
    fn extreme_all_effects_torture_never_clips_or_produces_nan() {
        let mut dsp = DspChain::new(48_000);
        let mut fx = Effects::default();
        fx.eq_enabled = true;
        fx.eq_preamp = 20.0;
        fx.eq_bands = [20.0; EQ_BANDS];
        fx.autoeq_index = 5; // EarPods (+5.8 dB low shelf)
        fx.studio_mode = true;
        fx.studio_nodes[0].gain_db = 12.0;
        fx.bass_enabled = true;
        fx.bass = 100.0;
        fx.agc_enabled = true;
        fx.agc = 100.0;
        fx.compressor_enabled = true;
        fx.widen_enabled = true;
        fx.spatializer_enabled = true;
        fx.pitch_enabled = true;
        fx.pitch = 5.5;

        // Full-scale 0 dBFS composite kick + vocal + hi-hat signal over 0.5 seconds.
        let frames = 24_000;
        let mut buf: Vec<f32> = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let t = n as f32 / 48_000.0;
            let s = (0.65 * (TAU * 55.0 * t).sin()
                + 0.45 * (TAU * 1000.0 * t).sin()
                + 0.35 * (TAU * 8000.0 * t).sin())
                .clamp(-1.0, 1.0);
            buf.push(s);
            buf.push(-s);
        }

        for chunk in buf.chunks_mut(1024) {
            dsp.process_interleaved(chunk, &fx, 1.5, false);
        }

        assert!(buf.iter().all(|s| s.is_finite()), "no NaN or Inf allowed");
        let peak = buf.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
        assert!(
            peak <= limiter::CEILING_LINEAR + 1e-5,
            "True-Peak Limiter must hold -0.8 dBTP ceiling: peak={peak}"
        );
        assert!(peak > 0.2, "Signal must still play audibly: peak={peak}");
    }

    #[test]
    fn studio_peq_works_independently_and_over_unity_volume_engages_limiter() {
        let mut dsp = DspChain::new(48_000);
        let mut fx = Effects::default();
        fx.eq_enabled = false;
        fx.studio_mode = true;
        fx.studio_nodes[1].freq_hz = 1_000.0;
        fx.studio_nodes[1].gain_db = -12.0;
        fx.studio_nodes[1].q = 1.4;
        assert!(fx.any_active(), "Studio PEQ with non-zero gain must activate DSP");

        let frames = 4_096;
        let mut buf = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let s = 0.5 * (TAU * 1_000.0 * n as f32 / 48_000.0).sin();
            buf.push(s);
            buf.push(s);
        }
        dsp.process_interleaved(&mut buf, &fx, 1.0, false);
        let tail_peak = buf[2048..].iter().map(|s| s.abs()).fold(0.0f32, f32::max);
        assert!(tail_peak < 0.20, "1 kHz -12 dB Studio PEQ cut must attenuate 0.5 sine below 0.20 (got {tail_peak})");

        // Now test 150% volume with all effects disabled: must engage True-Peak Limiter instead of hard-clipping at 1.0!
        let mut dsp_vol = DspChain::new(48_000);
        let dry_fx = Effects::default();
        let mut loud: Vec<f32> = (0..4096)
            .map(|i| 0.9 * (TAU * 440.0 * (i / 2) as f32 / 48_000.0).sin())
            .collect();
        dsp_vol.process_interleaved(&mut loud, &dry_fx, 1.5, false);
        let loud_peak = loud.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
        assert!(
            loud_peak <= limiter::CEILING_LINEAR + 1e-5,
            "150% volume must pass through True-Peak Limiter ceiling (-0.8 dBTP), got {loud_peak}"
        );
    }

    #[test]
    fn studio_pitch_shifter_shifts_octave_cleanly_with_stereo_phase_lock() {
        let sr = 48_000u32;
        let mut pitch = PitchShifter::new(sr);
        let frames = 72_000usize; // 1.5 s, fed in audio-callback sized blocks
        let mut buf = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let s = 0.5 * (TAU * 440.0 * n as f32 / sr as f32).sin();
            buf.push(s);
            buf.push(s);
        }
        for block in buf.chunks_mut(1024) {
            pitch.process_in_place(block, true, 12.0); // +12 semitones => 880 Hz!
        }
        assert_eq!(buf.len(), frames * 2, "exact 1:1 frame count preserved");

        // Measure after the engine latency and the dry-to-processed crossfade:
        let start_frame = 36_000;
        let mut crossings = 0usize;
        let mut max_lr_diff = 0.0f32;
        for f in start_frame..(frames - 1) {
            let l0 = buf[f * 2];
            let r0 = buf[f * 2 + 1];
            let l1 = buf[(f + 1) * 2];
            max_lr_diff = max_lr_diff.max((l0 - r0).abs());
            if l0 < 0.0 && l1 >= 0.0 {
                crossings += 1;
            }
        }
        let duration_measured = (frames - 1 - start_frame) as f32 / sr as f32;
        let measured_hz = crossings as f32 / duration_measured;
        assert!(
            max_lr_diff < 1e-3,
            "identical L and R input must stay identical: diff={max_lr_diff}"
        );
        assert!(
            (measured_hz - 880.0).abs() < 18.0,
            "Expected ~880 Hz after +12 st shift of 440 Hz, got {measured_hz:.1} Hz"
        );
    }

    #[test]
    fn all_autoeq_profiles_are_stable_across_sample_rates() {
        for &sr in &[44_100u32, 48_000, 96_000] {
            for idx in 0..AUTOEQ_PROFILES.len() {
                let mut dsp = DspChain::new(sr);
                let mut fx = Effects::default();
                fx.autoeq_index = idx;
                let mut buf = vec![0.4f32; 512];
                dsp.process_interleaved(&mut buf, &fx, 1.0, false);
                assert!(
                    buf.iter().all(|x| x.is_finite() && x.abs() <= 1.0),
                    "AutoEq profile #{idx} ({}) unstable at {sr} Hz",
                    AUTOEQ_PROFILES[idx].name
                );
            }
        }
    }
}
