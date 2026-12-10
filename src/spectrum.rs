//! Unified internal audio spectrum, waveform oscilloscope, and stereo VU analyser.
//!
//! Fed directly from Koda DeepSound's hardware output callback (`push_pcm_interleaved`) on both
//! Windows and Android:
//! - Hears **only** Koda's music (never Windows notifications or browser tabs).
//! - Needs **zero** `RECORD_AUDIO` microphone permission and **zero** `android.media.audiofx.Visualizer`
//!   session on Android (preserving Android's low-latency `FastMixer` float path).
//! - Runs **zero** FFT math (`0.00 %` CPU) whenever `ACTIVE_CLIENTS == 0` (minimized, screen off,
//!   or no spectrum/visualizer visible).

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;

#[cfg(any(feature = "visualizer", target_os = "android"))]
use realfft::{RealFftPlanner, RealToComplex};

/// Bands from low to high frequency.
pub const BANDS: usize = 36;
#[cfg(any(feature = "visualizer", target_os = "android"))]
const FFT: usize = 2048;
/// A new analysis every this many frames (~21 ms at 48 kHz).
#[cfg(any(feature = "visualizer", target_os = "android"))]
const HOP: usize = 1024;
#[cfg(any(feature = "visualizer", target_os = "android"))]
const LOW_HZ: f32 = 40.0;
#[cfg(any(feature = "visualizer", target_os = "android"))]
const HIGH_HZ: f32 = 16_000.0;
/// Level 0 and 1 of a band, in dB relative to a full-scale sine.
#[cfg(any(feature = "visualizer", target_os = "android"))]
const FLOOR_DB: f32 = -64.0;
#[cfg(any(feature = "visualizer", target_os = "android"))]
const CEILING_DB: f32 = -8.0;

/// Points of the waveform handed to the oscilloscope (every other sample: ~11 ms at 48 kHz).
pub const WAVE: usize = 256;
/// Level 0 of the VU meter, in dB below full scale.
#[cfg(any(feature = "visualizer", target_os = "android"))]
const VU_FLOOR_DB: f32 = -48.0;

/// Number of live `Spectrum` handles currently displayed on screen. When `0`, the audio callback
/// skips pushing samples immediately (`0.00 %` CPU).
static ACTIVE_CLIENTS: AtomicUsize = AtomicUsize::new(0);

/// One analysis: bands for the spectrum, a waveform for the scope, each channel's level for the
/// VU meter. Plain arrays: copying it costs nothing and allocates nothing.
#[derive(Clone, Copy)]
pub struct Snapshot {
    pub levels: [f32; BANDS],
    /// -1..1, starting on a rising zero crossing so the scope stands still on steady tones.
    pub wave: [f32; WAVE],
    /// Left and right RMS, 0..1 over the last 48 dB.
    pub vu: [f32; 2],
}

impl Snapshot {
    pub const SILENT: Snapshot = Snapshot {
        levels: [0.0; BANDS],
        wave: [0.0; WAVE],
        vu: [0.0; 2],
    };
}

#[cfg(any(feature = "visualizer", target_os = "android"))]
#[derive(Clone, Copy)]
struct Shared {
    snapshot: Snapshot,
    updated: Option<Instant>,
}

#[cfg(any(feature = "visualizer", target_os = "android"))]
struct GlobalTap {
    analyser: Mutex<Analyser>,
    shared: Mutex<Shared>,
}

#[cfg(any(feature = "visualizer", target_os = "android"))]
static TAP: OnceLock<GlobalTap> = OnceLock::new();

#[cfg(any(feature = "visualizer", target_os = "android"))]
fn global_tap() -> &'static GlobalTap {
    TAP.get_or_init(|| GlobalTap {
        analyser: Mutex::new(Analyser::new(48_000.0)),
        shared: Mutex::new(Shared {
            snapshot: Snapshot::SILENT,
            updated: None,
        }),
    })
}

/// Non-blocking PCM tap called from the real-time audio output thread.
/// Does nothing in `< 1 ns` when no spectrum/visualizer is on screen.
#[inline]
pub fn push_pcm_interleaved(samples: &[f32], channels: usize, sample_rate: u32) {
    #[cfg(any(feature = "visualizer", target_os = "android"))]
    {
        if ACTIVE_CLIENTS.load(Ordering::Relaxed) == 0 || samples.is_empty() || channels == 0 {
            return;
        }
        let tap = global_tap();
        // `try_lock`: never block the real-time hardware audio callback.
        if let Ok(mut analyser) = tap.analyser.try_lock() {
            analyser.ensure_rate(sample_rate.max(8_000) as f32);
            analyser.push(samples.iter().copied(), channels, &tap.shared);
        }
    }
    #[cfg(not(any(feature = "visualizer", target_os = "android")))]
    {
        let _ = (samples, channels, sample_rate);
    }
}

pub struct Spectrum {
    active: bool,
}

impl Spectrum {
    pub fn start() -> Result<Self, String> {
        #[cfg(any(feature = "visualizer", target_os = "android"))]
        {
            let _ = global_tap();
            ACTIVE_CLIENTS.fetch_add(1, Ordering::AcqRel);
            Ok(Self { active: true })
        }
        #[cfg(not(any(feature = "visualizer", target_os = "android")))]
        {
            let _ = ACTIVE_CLIENTS.load(Ordering::Relaxed);
            Err("Espectro no disponible".into())
        }
    }

    #[allow(dead_code)]
    pub fn levels(&self) -> [f32; BANDS] {
        self.snapshot().levels
    }

    pub fn snapshot(&self) -> Snapshot {
        #[cfg(any(feature = "visualizer", target_os = "android"))]
        {
            if !self.active {
                return Snapshot::SILENT;
            }
            let tap = global_tap();
            let shared = *tap.shared.lock().unwrap_or_else(|e| e.into_inner());
            match shared.updated {
                Some(at) if at.elapsed().as_millis() < 180 => shared.snapshot,
                _ => Snapshot::SILENT,
            }
        }
        #[cfg(not(any(feature = "visualizer", target_os = "android")))]
        {
            let _ = self.active;
            Snapshot::SILENT
        }
    }
}

impl Drop for Spectrum {
    fn drop(&mut self) {
        if self.active {
            let prev = ACTIVE_CLIENTS.fetch_sub(1, Ordering::AcqRel);
            if prev <= 1 {
                #[cfg(any(feature = "visualizer", target_os = "android"))]
                if let Some(tap) = TAP.get() {
                    if let Ok(mut sh) = tap.shared.try_lock() {
                        *sh = Shared {
                            snapshot: Snapshot::SILENT,
                            updated: None,
                        };
                    }
                }
            }
        }
    }
}

#[cfg(any(feature = "visualizer", target_os = "android"))]
struct Analyser {
    fft: Arc<dyn RealToComplex<f32>>,
    sample_rate: f32,
    size: usize,
    window: Vec<f32>,
    ring: Vec<f32>,
    write: usize,
    since_last: usize,
    input: Vec<f32>,
    output: Vec<realfft::num_complex::Complex<f32>>,
    /// FFT bin range of each band, and the tilt (dB) that evens out music's falling highs.
    bands: Vec<(usize, usize, f32)>,
    /// Sum of squares per channel (left, right) since the last analysis, and how many frames.
    squares: [f32; 2],
    frames: usize,
}

#[cfg(any(feature = "visualizer", target_os = "android"))]
impl Analyser {
    fn new(sample_rate: f32) -> Self {
        Self::with_size(sample_rate, FFT)
    }

    fn compute_bands(sample_rate: f32, size: usize) -> Vec<(usize, usize, f32)> {
        let bin_hz = sample_rate / size as f32;
        let ratio = (HIGH_HZ / LOW_HZ).powf(1.0 / BANDS as f32);
        (0..BANDS)
            .map(|b| {
                let (low, high) = (LOW_HZ * ratio.powi(b as i32), LOW_HZ * ratio.powi(b as i32 + 1));
                let first = ((low / bin_hz).floor() as usize).max(1);
                let last = ((high / bin_hz).ceil() as usize).max(first + 1).min(size / 2);
                let centre = (low * high).sqrt();
                (first, last, (2.5 * (centre / 1000.0).log2()).clamp(-2.0, 10.0))
            })
            .collect()
    }

    fn with_size(sample_rate: f32, size: usize) -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(size);
        let window = (0..size)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / size as f32).cos())
            .collect();
        let bands = Self::compute_bands(sample_rate, size);
        let input = fft.make_input_vec();
        let output = fft.make_output_vec();
        Self {
            fft,
            sample_rate,
            size,
            window,
            ring: vec![0.0; size],
            write: 0,
            since_last: 0,
            input,
            output,
            bands,
            squares: [0.0; 2],
            frames: 0,
        }
    }

    fn ensure_rate(&mut self, sample_rate: f32) {
        if (self.sample_rate - sample_rate).abs() > 1.0 {
            self.sample_rate = sample_rate;
            self.bands = Self::compute_bands(sample_rate, self.size);
        }
    }

    fn push(&mut self, samples: impl Iterator<Item = f32>, channels: usize, shared: &Mutex<Shared>) {
        let (mut sum, mut count) = (0.0, 0);
        for sample in samples {
            if count < 2 {
                self.squares[count] += sample * sample;
            }
            sum += sample;
            count += 1;
            if count < channels {
                continue;
            }
            if channels == 1 {
                self.squares[1] += sample * sample;
            }
            self.frames += 1;
            self.ring[self.write] = sum / channels as f32;
            self.write = (self.write + 1) % self.size;
            (sum, count) = (0.0, 0);
            self.since_last += 1;
            if self.since_last >= HOP {
                self.since_last = 0;
                let snapshot = Snapshot {
                    levels: self.analyse(),
                    wave: self.wave(),
                    vu: self.vu(),
                };
                if let Ok(mut shared) = shared.try_lock() {
                    *shared = Shared {
                        snapshot,
                        updated: Some(Instant::now()),
                    };
                }
            }
        }
    }

    /// The newest stretch of sound, every other sample, from a rising zero crossing when there
    /// is one (a scope that starts anywhere would jitter on every frame).
    fn wave(&self) -> [f32; WAVE] {
        let span = 2 * WAVE;
        let size = self.size;
        let at = |back: usize| self.ring[(self.write + size - back) % size];
        let mut start = span;
        for back in (span + 1..span + span / 2).rev() {
            if at(back) < 0.0 && at(back - 1) >= 0.0 {
                start = back - 1;
                break;
            }
        }
        let mut wave = [0.0; WAVE];
        for (i, point) in wave.iter_mut().enumerate() {
            *point = at(start - 2 * i).clamp(-1.0, 1.0);
        }
        wave
    }

    /// Each channel's RMS since the last analysis, as 0..1 over the last 48 dB.
    fn vu(&mut self) -> [f32; 2] {
        let frames = self.frames.max(1) as f32;
        let level = |square: f32| {
            let db = 20.0 * ((square / frames).sqrt() * std::f32::consts::SQRT_2).max(1e-9).log10();
            ((db - VU_FLOOR_DB) / -VU_FLOOR_DB).clamp(0.0, 1.0)
        };
        let vu = [level(self.squares[0]), level(self.squares[1])];
        self.squares = [0.0; 2];
        self.frames = 0;
        vu
    }

    fn analyse(&mut self) -> [f32; BANDS] {
        for i in 0..self.size {
            self.input[i] = self.ring[(self.write + i) % self.size] * self.window[i];
        }
        if self.fft.process(&mut self.input, &mut self.output).is_err() {
            return [0.0; BANDS];
        }
        let reference = self.size as f32 / 4.0;
        let mut levels = [0.0; BANDS];
        for (level, &(first, last, tilt)) in levels.iter_mut().zip(&self.bands) {
            let peak = self.output[first..last].iter().map(|c| c.norm()).fold(0.0f32, f32::max);
            let db = 20.0 * (peak / reference).max(1e-9).log10() + tilt;
            *level = ((db - FLOOR_DB) / (CEILING_DB - FLOOR_DB)).clamp(0.0, 1.0);
        }
        levels
    }
}

/// Eases displayed levels toward the analysed ones: quick to rise, slow to fall, so the bars
/// move like a meter instead of flickering. Call once per frame.
pub fn ease(displayed: &mut [f32; BANDS], target: &[f32; BANDS]) {
    for (shown, &goal) in displayed.iter_mut().zip(target) {
        *shown = if goal > *shown {
            *shown + (goal - *shown) * 0.6
        } else {
            (*shown * 0.9).max(goal)
        };
    }
}

/// What the Órbita scene moves with, worked out once per frame from the eased bands.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Pulse {
    pub bass: f32,
    pub energy: f32,
    pub kick: f32,
    pub phase: f32,
}

/// Bass-hit detection: a hit is the low end jumping clearly above its recent average.
#[derive(Default)]
pub struct Beat {
    average: f32,
    pulse: Pulse,
}

impl Beat {
    pub fn step(&mut self, levels: &[f32; BANDS]) -> Pulse {
        let mean = |range: std::ops::Range<usize>| {
            levels[range.clone()].iter().sum::<f32>() / range.len() as f32
        };
        let bass = mean(0..5);
        let energy = mean(0..BANDS);
        let rising = bass - self.average;
        self.average = self.average * 0.94 + bass * 0.06;
        let mut kick = self.pulse.kick * 0.9;
        if rising > 0.1 && kick < 0.35 {
            kick = 1.0;
        }
        let phase = (self.pulse.phase + 0.016 * (0.12 + 1.3 * energy)) % 3600.0;
        self.pulse = Pulse { bass, energy, kick, phase };
        self.pulse
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(feature = "visualizer", target_os = "android"))]
    #[test]
    fn a_tone_lights_its_band() {
        let mut analyser = Analyser::new(48_000.0);
        let shared = Mutex::new(Shared {
            snapshot: Snapshot::SILENT,
            updated: None,
        });
        let tone = (0..FFT * 2).flat_map(|i| {
            let s = 0.5 * (std::f32::consts::TAU * 1000.0 * i as f32 / 48_000.0).sin();
            [s, s]
        });
        analyser.push(tone, 2, &shared);
        let snapshot = shared.lock().unwrap().snapshot;
        let levels = snapshot.levels;
        assert!(
            (snapshot.vu[0] - 0.875).abs() < 0.03 && (snapshot.vu[1] - snapshot.vu[0]).abs() < 0.01,
            "vu {:?}",
            snapshot.vu
        );
        assert!(
            snapshot.wave[0].abs() < 0.07 && snapshot.wave[1] > snapshot.wave[0],
            "wave starts {:?}",
            &snapshot.wave[..3]
        );
        assert!(snapshot.wave.iter().fold(0.0f32, |m, v| m.max(*v)) > 0.45);
        let loudest = levels.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).unwrap().0;
        let ratio = (HIGH_HZ / LOW_HZ).powf(1.0 / BANDS as f32);
        let band_low = LOW_HZ * ratio.powi(loudest as i32);
        assert!(
            band_low <= 1000.0 && 1000.0 <= band_low * ratio * 1.01,
            "band {loudest} starts at {band_low} Hz"
        );
        assert!(levels[loudest] > 0.8, "a half-scale tone is loud: {}", levels[loudest]);
        assert!(levels[0] < 0.2, "the lowest band stays quiet: {}", levels[0]);
    }

    #[test]
    fn a_bass_hit_kicks_and_fades() {
        let mut beat = Beat::default();
        let quiet = [0.1; BANDS];
        for _ in 0..60 {
            beat.step(&quiet);
        }
        assert!(beat.step(&quiet).kick < 0.05, "no kick on a steady level");
        let mut hit = quiet;
        hit[..5].copy_from_slice(&[0.9; 5]);
        let first = beat.step(&hit);
        assert!(first.kick > 0.99, "a jump in the bass is a kick");
        let later = (0..20).fold(first, |_, _| beat.step(&quiet));
        assert!(later.kick < 0.2, "and it fades");
        assert!(later.phase > first.phase, "the scene keeps turning");
    }

    #[test]
    fn easing_rises_fast_and_falls_slowly() {
        let mut shown = [0.0; BANDS];
        let mut target = [0.0; BANDS];
        target[0] = 1.0;
        ease(&mut shown, &target);
        assert!(shown[0] > 0.5);
        let peak = shown[0];
        ease(&mut shown, &[0.0; BANDS]);
        assert!(shown[0] < peak && shown[0] > peak * 0.8);
    }
}
