//! Semitone pitch shifter and polyphase Kaiser-windowed sinc resampler.
//!
//! - `PitchShifter`: Signalsmith Stretch (phase vocoder with formant compensation), see below.
//! - `SincResampler`: an 8-tap × 512-phase Kaiser-windowed (`β = 7.5`) polyphase sinc interpolator
//!   (`16 KB` static table, `> 85 dB` alias attenuation, no allocations) that converts the
//!   source rate to the output rate without VLC's Android "ugly" resampler images.

use std::f64::consts::PI;
use std::sync::OnceLock;

const PHASES: usize = 512;
const TAPS: usize = 8;
const HALF_TAPS: isize = (TAPS / 2) as isize;

struct SincTable {
    /// `[phase][tap]` normalized so every phase sums to exact `1.0` (zero DC ripple).
    phases: [[f32; TAPS]; PHASES + 1],
}

/// Modified Bessel function of the first kind `I_0(x)` for the Kaiser window.
fn bessel_i0(x: f64) -> f64 {
    let mut sum = 1.0;
    let mut term = 1.0;
    let half_x_sq = (x * 0.5) * (x * 0.5);
    for k in 1..24 {
        term *= half_x_sq / ((k * k) as f64);
        sum += term;
        if term < 1e-14 * sum {
            break;
        }
    }
    sum
}

fn sinc_table() -> &'static SincTable {
    static TABLE: OnceLock<Box<SincTable>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let beta = 7.5_f64;
        let cutoff = 0.46_f64; // leaves crisp 20 kHz passband at 44.1/48 kHz while suppressing Nyquist images
        let inv_i0_beta = 1.0 / bessel_i0(beta);
        let half = (TAPS as f64) * 0.5;
        let mut phases = [[0.0f32; TAPS]; PHASES + 1];

        for p in 0..=PHASES {
            let frac = (p as f64) / (PHASES as f64);
            let mut raw = [0.0f64; TAPS];
            let mut sum = 0.0f64;
            for t in 0..TAPS {
                // Tap offsets: -3, -2, -1, 0, +1, +2, +3, +4 relative to `floor(pos)`.
                let rel = (t as isize - (HALF_TAPS - 1)) as f64 - frac;
                let norm = (rel / half).clamp(-1.0, 1.0);
                let window = bessel_i0(beta * (1.0 - norm * norm).max(0.0).sqrt()) * inv_i0_beta;
                let x = 2.0 * cutoff * rel;
                let sinc = if x.abs() < 1e-11 { 1.0 } else { (PI * x).sin() / (PI * x) };
                let val = 2.0 * cutoff * sinc * window;
                raw[t] = val;
                sum += val;
            }
            let inv_sum = if sum.abs() > 1e-12 { 1.0 / sum } else { 1.0 };
            for t in 0..TAPS {
                phases[p][t] = (raw[t] * inv_sum) as f32;
            }
        }
        Box::new(SincTable { phases })
    })
}

/// Evaluates an 8-tap Kaiser-windowed sinc interpolation at fractional frame `pos` inside a
/// power-of-two stereo ring buffer (`mask = ring_frames - 1`).
#[inline(always)]
fn sample_ring_sinc(ring_l: &[f32], ring_r: &[f32], mask: usize, pos: f64, table: &SincTable) -> (f32, f32) {
    let base = pos.floor();
    let frac = (pos - base).clamp(0.0, 1.0);
    let idx0 = (base as isize) - (HALF_TAPS - 1);
    let scaled = frac * (PHASES as f64);
    let phase = (scaled as usize).min(PHASES - 1);
    let sub = (scaled - phase as f64) as f32;
    let w0 = &table.phases[phase];
    let w1 = &table.phases[phase + 1];

    let mut acc_l = 0.0f32;
    let mut acc_r = 0.0f32;
    for t in 0..TAPS {
        let w = w0[t] + (w1[t] - w0[t]) * sub;
        let slot = ((idx0 + t as isize) as usize) & mask;
        acc_l += ring_l[slot] * w;
        acc_r += ring_r[slot] * w;
    }
    (acc_l, acc_r)
}

/// Semitone pitch shifter (`-12.0 … +12.0`) built on Signalsmith Stretch, a phase-vocoder with
/// formant compensation (MIT, compiled from `third_party/signalsmith` by `build.rs`).
///
/// It replaces a WSOLA shifter whose ~24 ms grain splices were audible as a faint flutter on
/// sustained, polyphonic music. Turning it on or off crossfades between the dry and processed
/// signal so the engine's latency (~150 ms) never shows up as a click or a gap; changing the
/// amount while it runs is continuous. Off, it costs nothing.
pub struct PitchShifter {
    engine: *mut std::ffi::c_void,
    sample_rate: u32,
    input: Vec<f32>,
    output: Vec<f32>,
    /// Frames fed since (re)activation; the processed signal is only used once it is real audio.
    primed: usize,
    latency: usize,
    /// 0.0 = dry … 1.0 = processed.
    mix: f32,
    running: bool,
    applied: Option<(f32, bool)>,
}

// The engine is owned by one `DspChain`, which lives on one audio thread at a time.
unsafe impl Send for PitchShifter {}

extern "C" {
    fn koda_stretch_create(channels: i32, sample_rate: f32) -> *mut std::ffi::c_void;
    fn koda_stretch_destroy(handle: *mut std::ffi::c_void);
    fn koda_stretch_reset(handle: *mut std::ffi::c_void);
    fn koda_stretch_latency(handle: *mut std::ffi::c_void) -> i32;
    fn koda_stretch_set_semitones(handle: *mut std::ffi::c_void, semitones: f32, tonality_limit: f32, keep_formants: i32);
    fn koda_stretch_process(handle: *mut std::ffi::c_void, input: *mut f32, output: *mut f32, frames: i32);
}

/// Dry ↔ processed crossfade length.
const FADE_SECONDS: f32 = 0.04;

impl PitchShifter {
    pub fn new(sample_rate: u32) -> Self {
        let mut s = Self {
            engine: std::ptr::null_mut(),
            sample_rate: 0,
            input: Vec::with_capacity(8192),
            output: Vec::with_capacity(8192),
            primed: 0,
            latency: 0,
            mix: 0.0,
            running: false,
            applied: None,
        };
        s.configure(sample_rate);
        s
    }

    pub fn configure(&mut self, sample_rate: u32) {
        let sr = sample_rate.clamp(8_000, 192_000);
        if self.sample_rate == sr && !self.engine.is_null() {
            return;
        }
        self.sample_rate = sr;
        unsafe {
            if !self.engine.is_null() {
                koda_stretch_destroy(self.engine);
            }
            self.engine = koda_stretch_create(2, sr as f32);
            self.latency = koda_stretch_latency(self.engine).max(0) as usize;
        }
        self.applied = None;
        self.reset();
    }

    /// Frames the processed signal lags the dry one while it is audible (0 when off).
    pub fn latency_frames(&self) -> usize {
        if self.running && self.mix > 0.0 { self.latency } else { 0 }
    }

    pub fn reset(&mut self) {
        if !self.engine.is_null() {
            unsafe { koda_stretch_reset(self.engine) };
        }
        self.primed = 0;
        self.mix = 0.0;
        self.running = false;
    }

    /// Processes stereo interleaved samples in place (output length always equals input length).
    pub fn process_in_place(&mut self, stereo: &mut [f32], enabled: bool, semitones: f32) {
        let wanted = enabled && semitones.abs() >= 0.02;
        if !wanted && !self.running {
            return;
        }
        if self.engine.is_null() || stereo.len() < 2 {
            return;
        }
        if wanted && !self.running {
            // Start from a clean engine; the dry signal plays while it fills.
            unsafe { koda_stretch_reset(self.engine) };
            self.primed = 0;
            self.mix = 0.0;
            self.running = true;
        }
        // Keep shifting by the last amount while fading out, so the tail stays in tune.
        let target = semitones.clamp(-12.0, 12.0);
        if wanted && self.applied != Some((target, true)) {
            // Above ~8 kHz the engine favours smoothness over tonal precision: less metallic
            // shimmer on cymbals and sibilants, as Signalsmith recommends for pitch shifting.
            let limit = 8_000.0 / self.sample_rate as f32;
            unsafe { koda_stretch_set_semitones(self.engine, target, limit, 0) };
            self.applied = Some((target, true));
        }

        let frames = stereo.len() / 2;
        let samples = frames * 2;
        self.input.clear();
        self.input.extend_from_slice(&stereo[..samples]);
        self.output.resize(samples, 0.0);
        unsafe {
            koda_stretch_process(self.engine, self.input.as_mut_ptr(), self.output.as_mut_ptr(), frames as i32);
        }

        let step = 1.0 / (FADE_SECONDS * self.sample_rate as f32).max(1.0);
        for (i, frame) in stereo[..samples].chunks_exact_mut(2).enumerate() {
            self.primed = self.primed.saturating_add(1);
            // Only real processed audio may be faded in (the engine outputs silence while it fills).
            let ready = self.primed > self.latency;
            let goal = if wanted && ready { 1.0 } else { 0.0 };
            if self.mix < goal {
                self.mix = (self.mix + step).min(1.0);
            } else if self.mix > goal {
                self.mix = (self.mix - step).max(0.0);
            }
            if self.mix > 0.0 {
                // Equal-power crossfade: no dip in loudness halfway through.
                let wet = (self.mix * std::f32::consts::FRAC_PI_2).sin();
                let dry = (self.mix * std::f32::consts::FRAC_PI_2).cos();
                frame[0] = frame[0] * dry + self.output[i * 2] * wet;
                frame[1] = frame[1] * dry + self.output[i * 2 + 1] * wet;
            }
        }
        if !wanted && self.mix <= 0.0 {
            self.running = false;
            self.applied = None;
        }
    }
}

impl Drop for PitchShifter {
    fn drop(&mut self) {
        if !self.engine.is_null() {
            unsafe { koda_stretch_destroy(self.engine) };
            self.engine = std::ptr::null_mut();
        }
    }
}

/// High-precision stateful stereo sample-rate converter (e.g. `44.1 / 96 / 192 kHz -> 48 kHz`)
/// using the shared 8-tap Kaiser-windowed sinc polyphase table plus an integrated 4th-order
/// Butterworth anti-aliasing low-pass when downsampling (`in_rate > out_rate`).
pub struct SincResampler {
    hist_l: [f32; 16],
    hist_r: [f32; 16],
    hist_write: usize,
    primed: usize,
    /// Fractional read offset (`0.0 <= phase < 1.0` relative to latest playable center sample).
    frac_pos: f64,
    aa_lp1: super::biquad::StereoBiquad,
    aa_lp2: super::biquad::StereoBiquad,
    aa_rates: (u32, u32),
}

impl Default for SincResampler {
    fn default() -> Self {
        Self::new()
    }
}

impl SincResampler {
    pub fn new() -> Self {
        Self {
            hist_l: [0.0; 16],
            hist_r: [0.0; 16],
            hist_write: 0,
            primed: 0,
            frac_pos: 0.0,
            aa_lp1: super::biquad::StereoBiquad::default(),
            aa_lp2: super::biquad::StereoBiquad::default(),
            aa_rates: (0, 0),
        }
    }

    pub fn reset(&mut self) {
        self.hist_l = [0.0; 16];
        self.hist_r = [0.0; 16];
        self.hist_write = 0;
        self.primed = 0;
        self.frac_pos = 0.0;
        self.aa_lp1.reset();
        self.aa_lp2.reset();
    }

    /// Converts interleaved stereo `input` at `in_rate` into `out` at `out_rate` (clearing `out` first).
    pub fn process(&mut self, input: &[f32], in_rate: u32, out_rate: u32, out: &mut Vec<f32>) {
        out.clear();
        if input.is_empty() {
            return;
        }
        if in_rate == out_rate || in_rate == 0 || out_rate == 0 {
            out.extend_from_slice(input);
            return;
        }
        let downsampling = in_rate > out_rate;
        if downsampling && self.aa_rates != (in_rate, out_rate) {
            let cutoff = (out_rate as f64 * 0.45).min(in_rate as f64 * 0.45);
            // Cascaded 4th-order Butterworth (`Q1 = 0.5412`, `Q2 = 1.3066`) eliminates ultrasonic folding.
            self.aa_lp1.coeffs = super::biquad::BiquadCoeffs::design(
                super::biquad::FilterKind::LowPass,
                in_rate as f64,
                cutoff,
                0.0,
                0.5411961,
            );
            self.aa_lp2.coeffs = super::biquad::BiquadCoeffs::design(
                super::biquad::FilterKind::LowPass,
                in_rate as f64,
                cutoff,
                0.0,
                1.3065630,
            );
            self.aa_lp1.reset();
            self.aa_lp2.reset();
            self.aa_rates = (in_rate, out_rate);
        }

        let step = (in_rate as f64) / (out_rate as f64);
        let table = sinc_table();
        let in_frames = input.len() / 2;
        out.reserve(((in_frames as f64 / step).ceil() as usize + 4) * 2);

        for f in 0..in_frames {
            let (mut sl, mut sr) = (input[f * 2], input[f * 2 + 1]);
            if downsampling {
                let (l1, r1) = self.aa_lp1.process_frame(sl as f64, sr as f64);
                let (l2, r2) = self.aa_lp2.process_frame(l1, r1);
                sl = l2 as f32;
                sr = r2 as f32;
            }
            let w = self.hist_write & 15;
            self.hist_l[w] = sl;
            self.hist_r[w] = sr;
            // Wrap modulo 16 so `f64` fractional precision never degrades over multi-day sessions.
            self.hist_write = (self.hist_write + 1) & 15;
            self.primed = (self.primed + 1).min(16);

            if self.primed < TAPS {
                continue;
            }
            // Center sample sits 4 taps behind `hist_write`; `+ 16` keeps `(center - 1) - 3 >= 6.0 > 0`.
            let center = (self.hist_write + 16 - 5) as f64;
            while self.frac_pos <= 1.0 {
                let pos = (center - 1.0) + self.frac_pos;
                let (l, r) = sample_ring_sinc(&self.hist_l, &self.hist_r, 15, pos, table);
                out.push(l);
                out.push(r);
                self.frac_pos += step;
            }
            self.frac_pos -= 1.0;
        }
    }
}
