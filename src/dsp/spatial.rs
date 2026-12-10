//! Psychoacoustic Sub-Bass (`X-Bass DeepSound`), Meier Binaural Headphone Crossfeed,
//! phase-coherent Mid/Side Stereo Widener, and Damped Hadamard FDN Studio Room Ambience.

use super::biquad::{BiquadCoeffs, FilterKind, StereoBiquad};

/// Psychoacoustic Sub-Bass enhancer:
/// - `22 Hz` Butterworth subsonic high-pass protects headphone drivers & phone speakers from DC excursion.
/// - Smooth `62 Hz` low-shelf lifts real sub-bass weight.
/// - Band-isolated (`55–145 Hz`) warm soft-saturation harmonic exciter generates natural 2nd/3rd
///   overtones so deep bass lines remain punchy and audible even on small drivers without muddying vocals.
pub struct PsychoacousticBass {
    subsonic_hp: StereoBiquad,
    low_shelf: StereoBiquad,
    band_lp: StereoBiquad,
    band_hp: StereoBiquad,
    last_strength: f32,
    sample_rate: u32,
    was_active: bool,
}

impl PsychoacousticBass {
    pub fn new(sample_rate: u32) -> Self {
        let mut b = Self {
            subsonic_hp: StereoBiquad::default(),
            low_shelf: StereoBiquad::default(),
            band_lp: StereoBiquad::default(),
            band_hp: StereoBiquad::default(),
            last_strength: -1.0,
            sample_rate: 0,
            was_active: false,
        };
        b.configure(sample_rate, 0.0);
        b
    }

    pub fn configure(&mut self, sample_rate: u32, strength_pct: f32) {
        let sr = sample_rate.clamp(8_000, 192_000);
        let strength = (strength_pct.clamp(0.0, 100.0) / 100.0).clamp(0.0, 1.0);
        if self.sample_rate == sr && (self.last_strength - strength).abs() < 0.005 {
            return;
        }
        self.sample_rate = sr;
        self.last_strength = strength;
        let srf = sr as f64;
        self.subsonic_hp.coeffs = BiquadCoeffs::design(FilterKind::HighPass, srf, 22.0, 0.0, 0.7071);
        self.low_shelf.coeffs = BiquadCoeffs::design(
            FilterKind::LowShelf,
            srf,
            68.0,
            9.5 * (strength as f64),
            0.74,
        );
        self.band_hp.coeffs = BiquadCoeffs::design(FilterKind::HighPass, srf, 42.0, 0.0, 0.7071);
        self.band_lp.coeffs = BiquadCoeffs::design(FilterKind::LowPass, srf, 140.0, 0.0, 0.7071);
    }

    pub fn reset(&mut self) {
        self.subsonic_hp.reset();
        self.low_shelf.reset();
        self.band_lp.reset();
        self.band_hp.reset();
    }

    pub fn process_in_place(&mut self, stereo: &mut [f32], enabled: bool, strength_pct: f32) {
        let strength = (strength_pct.clamp(0.0, 100.0) / 100.0).clamp(0.0, 1.0);
        if !enabled || strength <= 0.001 {
            if self.was_active {
                self.reset();
                self.was_active = false;
            }
            return;
        }
        self.was_active = true;
        self.configure(self.sample_rate, strength_pct);
        // Gentle automatic headroom pad (`0 .. -4.8 dB`) keeps tonal balance natural before the limiter.
        let trim = 10.0_f32.powf((-4.8 * strength) / 20.0);
        let harm_mix = 0.22 * strength;
        let drive = 1.6 + 1.8 * strength;

        for frame in stereo.chunks_exact_mut(2) {
            let (cl, cr) = self.subsonic_hp.process_frame(frame[0] as f64, frame[1] as f64);
            // Extract fundamental bass band for psychoacoustic harmonic generation.
            let (bl1, br1) = self.band_hp.process_frame(cl, cr);
            let (bl, br) = self.band_lp.process_frame(bl1, br1);
            // Soft warm saturation (`x / (1 + |x|)`) + subtle 2nd-harmonic asymmetry without harshness.
            let sat = |x: f32| -> f32 {
                let d = x * drive;
                let soft = d / (1.0 + d.abs());
                let even = 0.18 * soft * soft * soft.signum();
                (soft + even) - x
            };
            let hl = sat(bl as f32) * harm_mix;
            let hr = sat(br as f32) * harm_mix;

            let (sl, sr) = self.low_shelf.process_frame(cl, cr);
            frame[0] = (sl as f32 + hl) * trim;
            frame[1] = (sr as f32 + hr) * trim;
        }
    }
}

/// Phase-coherent Mid/Side Stereo Widener + Bauer/Meier Binaural Headphone Crossfeed.
///
/// Replaces VLC 3's buggy `stereo_widen` (which used a `20 ms` comb-filter delay and overwrote
/// its own feedback struct field!) with clean Mid/Side width + natural `~290 µs` interaural delay
/// low-passed at `720 Hz`.
pub struct BinauralStereoStage {
    delay_l: [f32; 128],
    delay_r: [f32; 128],
    write_idx: usize,
    delay_samples: usize,
    lp_l: f32,
    lp_r: f32,
    lp_alpha: f32,
    side_hp_l: f32,
    side_hp_r: f32,
    side_hp_alpha: f32,
    sample_rate: u32,
    was_active: bool,
}

impl BinauralStereoStage {
    pub fn new(sample_rate: u32) -> Self {
        let mut s = Self {
            delay_l: [0.0; 128],
            delay_r: [0.0; 128],
            write_idx: 0,
            delay_samples: 14,
            lp_l: 0.0,
            lp_r: 0.0,
            lp_alpha: 0.1,
            side_hp_l: 0.0,
            side_hp_r: 0.0,
            side_hp_alpha: 0.05,
            sample_rate: 0,
            was_active: false,
        };
        s.configure(sample_rate);
        s
    }

    pub fn configure(&mut self, sample_rate: u32) {
        let sr = sample_rate.clamp(8_000, 192_000);
        if self.sample_rate == sr {
            return;
        }
        self.sample_rate = sr;
        let srf = sr as f32;
        // ~290 µs natural head-shadow interaural time difference (ITD), clamped within 127 frames.
        self.delay_samples = ((0.00029 * srf).round() as usize).clamp(2, 120);
        self.lp_alpha = 1.0 - (-std::f32::consts::TAU * 720.0 / srf).exp();
        // Keep sub-bass (< 140 Hz) centered in Mid when widening Side so bass never loses punch!
        self.side_hp_alpha = 1.0 - (-std::f32::consts::TAU * 140.0 / srf).exp();
    }

    pub fn reset(&mut self) {
        self.delay_l = [0.0; 128];
        self.delay_r = [0.0; 128];
        self.write_idx = 0;
        self.lp_l = 0.0;
        self.lp_r = 0.0;
        self.side_hp_l = 0.0;
        self.side_hp_r = 0.0;
    }

    /// `params` preserves compatibility with `Effects::widen`:
    /// `[delay_ms (maps to ITD depth), feedback (maps to stereo width), crossfeed (0..0.8), dry_mix (0..1)]`.
    pub fn process_in_place(&mut self, stereo: &mut [f32], enabled: bool, params: &[f32; 4]) {
        if !enabled {
            if self.was_active {
                self.reset();
                self.was_active = false;
            }
            return;
        }
        self.was_active = true;
        // Map Koda's 4 widen sliders cleanly to artifact-free studio M/S + Binaural Crossfeed:
        let itd_scale = (params[0].clamp(1.0, 100.0) / 20.0).clamp(0.4, 2.2);
        let delay = ((self.delay_samples as f32 * itd_scale).round() as usize).clamp(2, 124);
        // `params[1]` default is `0.3` -> `width = 1.38x` spacious stereo image without phase hollowing.
        let side_gain = 1.0 + params[1].clamp(0.0, 0.9) * 1.25;
        // `params[2]` default is `0.3` -> gentle `-11 dB` natural speaker-like binaural crossfeed.
        let xfeed = params[2].clamp(0.0, 0.8) * 0.42;
        let mix = params[3].clamp(0.0, 1.0);

        for frame in stereo.chunks_exact_mut(2) {
            let dry_l = frame[0];
            let dry_r = frame[1];

            // 1. Mid/Side widening above 140 Hz (bass stays solid & mono-compatible).
            self.side_hp_l += (dry_l - self.side_hp_l) * self.side_hp_alpha;
            self.side_hp_r += (dry_r - self.side_hp_r) * self.side_hp_alpha;
            let hi_l = dry_l - self.side_hp_l;
            let hi_r = dry_r - self.side_hp_r;
            let mid_hi = 0.5 * (hi_l + hi_r);
            let side_hi = 0.5 * (hi_l - hi_r) * side_gain;
            let wide_l = self.side_hp_l + mid_hi + side_hi;
            let wide_r = self.side_hp_r + mid_hi - side_hi;

            // 2. Binaural low-pass crossfeed with realistic ~290 µs ITD delay.
            self.lp_l += (wide_l - self.lp_l) * self.lp_alpha;
            self.lp_r += (wide_r - self.lp_r) * self.lp_alpha;
            let w = self.write_idx & 127;
            self.delay_l[w] = self.lp_l;
            self.delay_r[w] = self.lp_r;
            let r_idx = (self.write_idx.wrapping_sub(delay)) & 127;
            let cross_from_l = self.delay_l[r_idx];
            let cross_from_r = self.delay_r[r_idx];
            self.write_idx = self.write_idx.wrapping_add(1);

            let norm = 1.0 / (1.0 + xfeed * 0.65);
            let wet_l = (wide_l + cross_from_r * xfeed) * norm;
            let wet_r = (wide_r + cross_from_l * xfeed) * norm;

            frame[0] = dry_l * (1.0 - mix) + wet_l * mix;
            frame[1] = dry_r * (1.0 - mix) + wet_r * mix;
        }
    }
}

/// Room ambience («Ambiente»): pre-delay → 4-stage, 8-channel diffuser → 8-line feedback delay
/// network with a Householder matrix and high-frequency damping (the classic design described in
/// Signalsmith Audio's "Let's write a reverb").
///
/// The diffuser blurs the first reflections into a dense, natural onset instead of the discrete
/// flutter echoes a bare 4-line network makes; the decay time (RT60) and pre-delay follow the room
/// size, so a small room stays intimate and a stadium has a long, distant tail.
///
/// `params` (the same five values Koda has always stored, so saved profiles keep working):
/// `[size (0..1.1), width (0..1), wet (0..1), dry (0..1), damp (0..1)]`.
pub struct StudioRoomAmbience {
    sample_rate: u32,
    predelay: DelayLine,
    diffusers: [Diffuser; 4],
    fdn: [DelayLine; CH],
    fdn_len: [usize; CH],
    fdn_gain: [f32; CH],
    damp_state: [f32; CH],
    damp_coef: f32,
    predelay_len: usize,
    /// Parameters the delay lengths and gains were last computed for.
    tuned_for: Option<[u32; 2]>,
    dc_in: [f32; 2],
    dc_out: [f32; 2],
    was_active: bool,
}

const CH: usize = 8;
/// Feedback delays at the largest room size (ms): spread out so room modes don't pile up.
const FDN_MS: [f32; CH] = [53.0, 61.0, 67.0, 73.0, 79.0, 83.0, 89.0, 97.0];
/// Upper bounds used to size the buffers once, outside the audio callback's steady state.
const MAX_PREDELAY_MS: f32 = 60.0;
const MAX_DIFFUSION_MS: f32 = 90.0;

struct DelayLine {
    buf: Vec<f32>,
    pos: usize,
}

impl DelayLine {
    fn new() -> Self {
        Self { buf: Vec::new(), pos: 0 }
    }

    fn allocate(&mut self, max_samples: usize) {
        self.buf = vec![0.0; max_samples.max(4)];
        self.pos = 0;
    }

    fn clear(&mut self) {
        self.buf.fill(0.0);
        self.pos = 0;
    }

    /// The sample written `delay` samples ago.
    #[inline(always)]
    fn read(&self, delay: usize) -> f32 {
        let n = self.buf.len();
        let d = delay.clamp(1, n - 1);
        self.buf[(self.pos + n - d) % n]
    }

    #[inline(always)]
    fn write(&mut self, x: f32) {
        self.buf[self.pos] = x;
        self.pos = (self.pos + 1) % self.buf.len();
    }

    #[inline(always)]
    fn tick(&mut self, x: f32, delay: usize) -> f32 {
        let y = self.read(delay);
        self.write(x);
        y
    }
}

struct Diffuser {
    lines: [DelayLine; CH],
    lens: [usize; CH],
    /// Which channel feeds which (a fixed shuffle) and with which polarity.
    shuffle: [usize; CH],
    flip: [bool; CH],
}

impl Diffuser {
    fn new(stage: usize) -> Self {
        let mut shuffle = [0usize; CH];
        let mut flip = [false; CH];
        for c in 0..CH {
            shuffle[c] = (c * 3 + stage * 5 + 1) % CH;
            flip[c] = ((c + stage) * 7) % 3 == 0;
        }
        Self { lines: std::array::from_fn(|_| DelayLine::new()), lens: [1; CH], shuffle, flip }
    }

    #[inline(always)]
    fn process(&mut self, x: &mut [f32; CH]) {
        let mut d = [0.0f32; CH];
        for c in 0..CH {
            d[c] = self.lines[c].tick(x[c], self.lens[c]);
        }
        for c in 0..CH {
            let v = d[self.shuffle[c]];
            x[c] = if self.flip[c] { -v } else { v };
        }
        hadamard8(x);
    }
}

/// Orthonormal 8×8 Hadamard transform (energy preserving).
#[inline(always)]
fn hadamard8(x: &mut [f32; CH]) {
    let mut h = 1;
    while h < CH {
        let mut i = 0;
        while i < CH {
            for j in i..i + h {
                let a = x[j];
                let b = x[j + h];
                x[j] = a + b;
                x[j + h] = a - b;
            }
            i += h * 2;
        }
        h *= 2;
    }
    let scale = 1.0 / (CH as f32).sqrt();
    for v in x.iter_mut() {
        *v *= scale;
    }
}

/// Small deterministic pseudo-random number in `0..1` (no allocation, no global state).
fn hash01(a: usize, b: usize) -> f32 {
    let mut v = (a as u32).wrapping_mul(0x9E37_79B1) ^ (b as u32 + 1).wrapping_mul(0x85EB_CA77);
    v ^= v >> 15;
    v = v.wrapping_mul(0x2C1B_3C6D);
    v ^= v >> 12;
    (v & 0xFFFF) as f32 / 65_535.0
}

impl StudioRoomAmbience {
    pub fn new(sample_rate: u32) -> Self {
        let mut r = Self {
            sample_rate: 0,
            predelay: DelayLine::new(),
            diffusers: std::array::from_fn(Diffuser::new),
            fdn: std::array::from_fn(|_| DelayLine::new()),
            fdn_len: [1; CH],
            fdn_gain: [0.0; CH],
            damp_state: [0.0; CH],
            damp_coef: 0.3,
            predelay_len: 1,
            tuned_for: None,
            dc_in: [0.0; 2],
            dc_out: [0.0; 2],
            was_active: false,
        };
        r.configure(sample_rate);
        r
    }

    pub fn configure(&mut self, sample_rate: u32) {
        let sr = sample_rate.clamp(8_000, 192_000);
        if self.sample_rate == sr && !self.predelay.buf.is_empty() {
            return;
        }
        self.sample_rate = sr;
        let samples = |ms: f32| (ms * sr as f32 / 1000.0).ceil() as usize + 4;
        self.predelay.allocate(samples(MAX_PREDELAY_MS));
        for d in &mut self.diffusers {
            for line in &mut d.lines {
                line.allocate(samples(MAX_DIFFUSION_MS / 2.0));
            }
        }
        for (line, base) in self.fdn.iter_mut().zip(FDN_MS) {
            line.allocate(samples(base));
        }
        self.tuned_for = None;
        self.reset();
    }

    pub fn reset(&mut self) {
        self.predelay.clear();
        for d in &mut self.diffusers {
            for line in &mut d.lines {
                line.clear();
            }
        }
        for line in &mut self.fdn {
            line.clear();
        }
        self.damp_state = [0.0; CH];
        self.dc_in = [0.0; 2];
        self.dc_out = [0.0; 2];
    }

    /// Room size `0..1` → pre-delay, diffusion spread, line lengths and decay time.
    fn tune(&mut self, size: f32, damp: f32) {
        let key = [size.to_bits(), damp.to_bits()];
        if self.tuned_for == Some(key) {
            return;
        }
        self.tuned_for = Some(key);
        let sr = self.sample_rate as f32;
        let samples = |ms: f32| ((ms * sr / 1000.0).round() as usize).max(1);

        self.predelay_len = samples(2.0 + 48.0 * size.powf(1.3));
        // Total diffusion spread, halved stage by stage (long first, short last).
        let spread = 18.0 + 70.0 * size;
        for (stage, d) in self.diffusers.iter_mut().enumerate() {
            let range = (spread / (1u32 << (3 - stage.min(3))) as f32).min(MAX_DIFFUSION_MS / 2.0 - 1.0);
            for c in 0..CH {
                // One delay per slice of the range, jittered: even, non-repeating echo density.
                let lo = range * c as f32 / CH as f32;
                let hi = range * (c + 1) as f32 / CH as f32;
                d.lens[c] = samples(lo + (hi - lo) * hash01(stage, c));
            }
        }
        let scale = 0.35 + 0.65 * size;
        let rt60 = 0.25 + 4.5 * size * size; // ~0.4 s small room … ~4.7 s cathedral
        for c in 0..CH {
            let len_ms = FDN_MS[c] * scale;
            self.fdn_len[c] = samples(len_ms);
            // Each trip around a line spends len/RT60 of the 60 dB decay budget.
            self.fdn_gain[c] = 10f32.powf(-3.0 * (len_ms / 1000.0) / rt60);
        }
        // One-pole low-pass in the loop: more damping = darker, shorter treble tail.
        self.damp_coef = (0.05 + damp * 0.6).clamp(0.02, 0.8);
    }

    pub fn process_in_place(&mut self, stereo: &mut [f32], enabled: bool, params: &[f32; 5]) {
        if !enabled {
            if self.was_active {
                self.reset();
                self.was_active = false;
            }
            return;
        }
        self.was_active = true;
        let size = (params[0].clamp(0.0, 1.1) / 1.1).clamp(0.02, 1.0);
        let width = params[1].clamp(0.0, 1.0);
        let wet = params[2].clamp(0.0, 1.0) * 0.55;
        let dry = (params[3].clamp(0.0, 1.0) * 1.65).clamp(0.0, 1.0);
        let damp = params[4].clamp(0.0, 1.0);
        self.tune(size, damp);

        let a = self.damp_coef;
        let householder = 2.0 / CH as f32;
        for frame in stereo.chunks_exact_mut(2) {
            let in_l = frame[0];
            let in_r = frame[1];
            let pre = self.predelay.tick(0.5 * (in_l + in_r), self.predelay_len);
            // Spread the pre-delayed input over 8 channels, keeping a little of the stereo image.
            let side = 0.25 * (in_l - in_r);
            let mut x = [0.0f32; CH];
            for (c, v) in x.iter_mut().enumerate() {
                *v = pre + if c % 2 == 0 { side } else { -side };
            }
            for d in &mut self.diffusers {
                d.process(&mut x);
            }

            // Feedback network: read, damp, mix (Householder), write back with decay.
            let mut y = [0.0f32; CH];
            for c in 0..CH {
                let out = self.fdn[c].read(self.fdn_len[c]);
                self.damp_state[c] += (out - self.damp_state[c]) * (1.0 - a);
                y[c] = self.damp_state[c];
            }
            let sum = y.iter().sum::<f32>() * householder;
            for c in 0..CH {
                self.fdn[c].write(x[c] + (y[c] - sum) * self.fdn_gain[c]);
            }

            let (mut wl, mut wr) = (0.0f32, 0.0f32);
            for c in 0..CH {
                if c % 2 == 0 {
                    wl += y[c];
                } else {
                    wr += y[c];
                }
            }
            wl *= 0.5;
            wr *= 0.5;
            // DC blocker on the tail.
            let l = wl - self.dc_in[0] + 0.995 * self.dc_out[0];
            self.dc_in[0] = wl;
            self.dc_out[0] = l;
            let r = wr - self.dc_in[1] + 0.995 * self.dc_out[1];
            self.dc_in[1] = wr;
            self.dc_out[1] = r;

            let mid = 0.5 * (l + r);
            let sw = 0.5 * (l - r) * width;
            frame[0] = in_l * dry + (mid + sw) * wet;
            frame[1] = in_r * dry + (mid - sw) * wet;
        }
    }
}

/// Ready-made rooms for «Ambiente», as the five `spatializer` values
/// `[size (0..1.1), width, wet, dry, damp]`. «Intensidad» is `wet`.
pub const ROOM_PRESETS: [(&str, [f32; 5]); 7] = [
    ("Habitación", [0.22, 0.7, 0.45, 0.62, 0.55]),
    ("Club", [0.38, 0.85, 0.5, 0.62, 0.45]),
    ("Escenario", [0.55, 0.95, 0.55, 0.62, 0.35]),
    ("Cine", [0.6, 1.0, 0.5, 0.62, 0.6]),
    ("Sala de conciertos", [0.78, 1.0, 0.55, 0.62, 0.45]),
    ("Estadio", [0.95, 1.0, 0.6, 0.62, 0.65]),
    ("Catedral", [1.1, 1.0, 0.62, 0.62, 0.3]),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn impulse_response(params: [f32; 5], seconds: usize) -> Vec<f32> {
        let sr = 48_000usize;
        let mut room = StudioRoomAmbience::new(sr as u32);
        let mut buf = vec![0.0f32; sr * 2 * seconds];
        buf[0] = 1.0;
        buf[1] = 1.0;
        for block in buf.chunks_mut(1024) {
            room.process_in_place(block, true, &params);
        }
        buf
    }

    fn energy(buf: &[f32], from: f32, to: f32) -> f32 {
        let sr = 48_000.0;
        let a = (from * sr) as usize * 2;
        let b = (to * sr) as usize * 2;
        buf[a..b].iter().map(|v| v * v).sum()
    }

    /// Reverb level relative to the dry signal for steady noise, in dB (printed by the
    /// calibration test below).
    fn wet_to_dry_db(params: [f32; 5]) -> f32 {
        let sr = 48_000usize;
        let mut room = StudioRoomAmbience::new(sr as u32);
        let mut seed = 1u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5
        };
        let n = sr * 6;
        let input: Vec<f32> = (0..n * 2).map(|_| noise()).collect();
        let mut wet_only = input.clone();
        let mut p = params;
        p[3] = 0.0; // no dry: measure the reverb alone
        for block in wet_only.chunks_mut(1024) {
            room.process_in_place(block, true, &p);
        }
        let tail = |v: &[f32]| v[v.len() / 2..].iter().map(|x| x * x).sum::<f32>();
        let dry_gain = (params[3] * 1.65).min(1.0);
        10.0 * (tail(&wet_only) / (tail(&input) * dry_gain * dry_gain)).log10()
    }

    #[test]
    fn reverb_sits_well_below_the_music() {
        for (name, params) in ROOM_PRESETS {
            let db = wet_to_dry_db(params);
            println!("{name}: reverb {db:.1} dB vs dry");
            assert!((-24.0..=-8.0).contains(&db), "{name}: reverb at {db:.1} dB vs dry");
        }
        // Settings saved before the presets existed (old defaults) must not drown the music.
        let old_default = wet_to_dry_db([0.85, 1.0, 0.4, 0.5, 0.5]);
        println!("old default: {old_default:.1} dB");
        assert!(old_default <= -9.0, "old default at {old_default:.1} dB");
    }

    #[test]
    fn bigger_rooms_ring_longer() {
        let room = impulse_response(ROOM_PRESETS[0].1, 3);
        let stadium = impulse_response(ROOM_PRESETS[5].1, 3);
        let (room_late, stadium_late) = (energy(&room, 1.0, 2.0), energy(&stadium, 1.0, 2.0));
        assert!(stadium_late > room_late * 10.0, "stadium {stadium_late} vs room {room_late}");
    }

    #[test]
    fn every_preset_decays_and_stays_finite() {
        for (name, params) in ROOM_PRESETS {
            let ir = impulse_response(params, 12);
            assert!(ir.iter().all(|v| v.is_finite()), "{name} produced NaN/inf");
            let tail = ir[ir.len() - 9_600..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(tail < 1e-3, "{name} tail still at {tail} after 12 s");
        }
    }
}
