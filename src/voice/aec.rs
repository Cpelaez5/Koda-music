//! Echo canceller for the voice assistant: removes what the speakers play (captured from the
//! system's own output) from what the microphone hears, and leaves the voice alone.
//!
//! A multidelay block frequency-domain adaptive filter (MDF, after J.-M. Valin's design in
//! Speex): the room's echo path is modelled by `PARTS` blocks of FFT taps (16 × 256 samples
//! at 16 kHz ≈ 256 ms, room for the reflections and for the lag between the two streams).
//! There is no non-linear suppression: what the filter cannot model stays, but the voice is
//! never eaten, which is what a recogniser needs.
//!
//! Talking over the music (double talk) is the classic way to wreck such a filter; the step
//! size per frequency follows Valin's "optimal step": proportional to how much of the error
//! is still echo (|Ŷ|² / |E|²), so a voice on top of the music slows learning down by itself.

use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};

/// Samples per block (16 ms at 16 kHz).
pub const BLOCK: usize = 256;
const FFT: usize = 2 * BLOCK;
const BINS: usize = BLOCK + 1;
const PARTS: usize = 16;

pub struct EchoCanceller {
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    /// The last two blocks of what the speakers played.
    far: Vec<f32>,
    /// Spectra of the far end, newest first.
    x: Vec<Vec<Complex32>>,
    /// The echo path, per partition.
    w: Vec<Vec<Complex32>>,
    /// Smoothed far-end power per bin (all partitions).
    power: Vec<f32>,
    /// Smoothed |E|² and |Ŷ|² per bin, for the step size.
    err_power: Vec<f32>,
    echo_power: Vec<f32>,
    /// Leak estimate: how much of the error is still echo (Valin's η).
    leak: f32,
    pey: f32,
    pyy: f32,
    /// Has the filter learned the room yet (until then a fixed step).
    adapted: bool,
    blocks: u64,
    constrain_next: usize,
    // Scratch.
    time: Vec<f32>,
    spectrum: Vec<Complex32>,
    scratch_f: Vec<Complex32>,
    scratch_i: Vec<Complex32>,
    /// Running echo return loss enhancement (dB), for the panel / tests.
    pub erle: f32,
    near_energy: f32,
    out_energy: f32,
    /// Blocks in a row where the output came out louder than the microphone.
    worse: u32,
}

impl EchoCanceller {
    pub fn new() -> Self {
        let mut planner = RealFftPlanner::<f32>::new();
        let forward = planner.plan_fft_forward(FFT);
        let inverse = planner.plan_fft_inverse(FFT);
        let scratch_f = forward.make_scratch_vec();
        let scratch_i = inverse.make_scratch_vec();
        Self {
            forward,
            inverse,
            far: vec![0.0; FFT],
            x: vec![vec![Complex32::default(); BINS]; PARTS],
            w: vec![vec![Complex32::default(); BINS]; PARTS],
            power: vec![0.0; BINS],
            err_power: vec![0.0; BINS],
            echo_power: vec![0.0; BINS],
            leak: 0.0,
            pey: 0.0,
            pyy: 0.0,
            adapted: false,
            blocks: 0,
            constrain_next: 0,
            time: vec![0.0; FFT],
            spectrum: vec![Complex32::default(); BINS],
            scratch_f,
            scratch_i,
            erle: 0.0,
            near_energy: 0.0,
            out_energy: 0.0,
            worse: 0,
        }
    }

    fn fft(&mut self) {
        let _ = self.forward.process_with_scratch(&mut self.time, &mut self.spectrum, &mut self.scratch_f);
    }

    fn ifft(&mut self) {
        // realfft wants the DC and Nyquist bins purely real.
        self.spectrum[0].im = 0.0;
        self.spectrum[BINS - 1].im = 0.0;
        let _ = self.inverse.process_with_scratch(&mut self.spectrum, &mut self.time, &mut self.scratch_i);
        let scale = 1.0 / FFT as f32;
        for v in &mut self.time {
            *v *= scale;
        }
    }

    /// One block: `far` is what the speakers played, `near` what the microphone heard (same
    /// moment); `out` gets the microphone without the echo.
    pub fn process(&mut self, far: &[f32], near: &[f32], out: &mut [f32]) {
        debug_assert!(far.len() == BLOCK && near.len() == BLOCK && out.len() == BLOCK);
        self.blocks += 1;

        // The far end's newest spectrum (overlap-save: the previous block and this one).
        self.far.copy_within(BLOCK.., 0);
        self.far[BLOCK..].copy_from_slice(far);
        self.time.copy_from_slice(&self.far);
        self.fft();
        self.x.rotate_right(1);
        self.x[0].copy_from_slice(&self.spectrum);

        // The echo estimate.
        for k in 0..BINS {
            let mut y = Complex32::default();
            for p in 0..PARTS {
                y += self.w[p][k] * self.x[p][k];
            }
            self.spectrum[k] = y;
        }
        let echo_spectrum = self.spectrum.clone();
        self.ifft();
        let mut echo_energy = 0.0;
        let mut err_energy = 0.0;
        let mut near_energy = 0.0;
        for i in 0..BLOCK {
            let y = self.time[BLOCK + i];
            let e = near[i] - y;
            out[i] = e;
            echo_energy += y * y;
            err_energy += e * e;
            near_energy += near[i] * near[i];
        }

        // The error spectrum (zero-padded in front, as overlap-save wants).
        self.time[..BLOCK].fill(0.0);
        self.time[BLOCK..].copy_from_slice(out);
        self.fft();
        let err_spectrum = self.spectrum.clone();

        // Far-end power per bin, smoothed.
        let mut far_energy = 0.0;
        for k in 0..BINS {
            let mut p = 0.0;
            for part in &self.x {
                p += part[k].norm_sqr();
            }
            self.power[k] = 0.9 * self.power[k] + 0.1 * p;
            far_energy += self.x[0][k].norm_sqr();
            self.err_power[k] = 0.9 * self.err_power[k] + 0.1 * err_spectrum[k].norm_sqr();
            self.echo_power[k] = 0.9 * self.echo_power[k] + 0.1 * echo_spectrum[k].norm_sqr();
        }

        // Leak: the correlation of the error's and the estimate's fluctuations (Valin). When the
        // echo is well modelled it is high; with a voice on top the error has a life of its own.
        let (mut ey, mut yy) = (0.0f32, 0.0f32);
        for k in 0..BINS {
            let e = err_spectrum[k].norm_sqr() - self.err_power[k];
            let y = echo_spectrum[k].norm_sqr() - self.echo_power[k];
            ey += e * y;
            yy += y * y;
        }
        let alpha = 0.05 * (far_energy / (far_energy + 1e-3)).min(1.0);
        self.pey = (1.0 - alpha) * self.pey + alpha * ey;
        self.pyy = (1.0 - alpha) * self.pyy + alpha * yy;
        if self.pyy < 1.0 {
            self.pyy = 1.0;
        }
        if self.pey < 0.0005 * self.pyy {
            self.pey = 0.0005 * self.pyy;
        }
        if self.pey > self.pyy {
            self.pey = self.pyy;
        }
        self.leak = (self.pey / self.pyy).clamp(0.0, 1.0);

        // Learned enough of the room once the echo estimate explains a good part of the signal.
        if !self.adapted && self.blocks > 60 && echo_energy > 0.25 * near_energy && err_energy < 0.5 * near_energy {
            self.adapted = true;
        }

        // Adapt (only while the speakers play something).
        if far_energy > 1e-6 {
            for k in 0..BINS {
                let step = if self.adapted {
                    // Valin's optimal step: the share of the error that is still echo.
                    (self.leak * self.echo_power[k] / (self.err_power[k] + 1e-9)).min(0.5)
                } else {
                    0.25
                };
                let mu = step / (self.power[k] + 1e-6);
                let g = err_spectrum[k] * mu;
                for p in 0..PARTS {
                    let x = self.x[p][k];
                    self.w[p][k] += x.conj() * g;
                }
            }
            // Keep one partition a proper linear (not circular) filter each block.
            let p = self.constrain_next;
            self.constrain_next = (p + 1) % PARTS;
            self.spectrum.copy_from_slice(&self.w[p]);
            self.ifft();
            self.time[BLOCK..].fill(0.0);
            self.fft();
            self.w[p].copy_from_slice(&self.spectrum);
        }

        // Never worse than no canceller: a block that came out louder than it went in (the filter
        // went wrong, or the two streams slipped) passes the microphone through instead, and a
        // filter that keeps doing it starts over.
        if err_energy > 1.2 * near_energy && near_energy > 1e-7 {
            out.copy_from_slice(near);
            self.worse += 1;
            if self.worse > 20 {
                self.reset();
            }
        } else {
            self.worse = self.worse.saturating_sub(1);
        }
        let out_energy: f32 = out.iter().map(|v| v * v).sum();
        self.near_energy = 0.98 * self.near_energy + 0.02 * near_energy;
        self.out_energy = 0.98 * self.out_energy + 0.02 * out_energy;
        self.erle = 10.0 * (self.near_energy / self.out_energy.max(1e-12)).log10();
    }

    /// Forgets the room (it is learned again).
    pub fn reset(&mut self) {
        for part in self.w.iter_mut() {
            part.fill(Complex32::default());
        }
        self.adapted = false;
        self.blocks = 0;
        self.worse = 0;
        self.pey = 0.0;
        self.pyy = 0.0;
        self.leak = 0.0;
    }
}
