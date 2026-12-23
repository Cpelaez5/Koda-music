//! Native low-latency Float32 hardware audio output for Koda DeepSound:
//! - Windows / Desktop: `cpal` (WASAPI Float32, with output device selection & native Bit-Perfect rate when supported).
//! - Android (`minSdk >= 26`): `AAudio` (`libaaudio.so` loaded dynamically, `AAUDIO_FORMAT_PCM_FLOAT`,
//!   `AAUDIO_SESSION_ID_NONE` FastMixer direct path, automatic route recovery on Bluetooth/headphone plug).
//!
//! Decoded dry PCM enters a lock-free SPSC ring buffer from libVLC's `amem` callbacks; `DspChain`
//! runs right inside the low-latency hardware output callback (`< 10 ms` response to EQ/Semitones/Volume)
//! and taps processed audio directly into `crate::spectrum` only while a visualizer is visible.

use std::cell::UnsafeCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::dsp::pitch::SincResampler;
use crate::dsp::DspChain;
use crate::spectrum;
use crate::vlc::Effects;

/// How far ahead of the speaker VLC may decode. Enough to ride out a busy moment, short enough
/// that VLC's clock (lyrics, progress) stays close to what is heard; `buffered_seconds`
/// corrects the rest.
const BUFFER_SECONDS: f32 = 0.5;

/// Power-of-two stereo sample capacity (`262_144` `f32` samples = `131_072` stereo frames ≈ `2.73 s` @ 48 kHz).
const RING_SAMPLES: usize = 262_144;
const RING_MASK: usize = RING_SAMPLES - 1;

struct PcmRing {
    buf: Box<[UnsafeCell<f32>]>,
    read: AtomicUsize,
    write: AtomicUsize,
}

// Safety: Single-producer (`amem` play_cb) / single-consumer (hardware audio callback), synchronized
// via Acquire/Release atomic `read` and `write` cursors; `flush` signals via `flush_requested` so
// the consumer resets `read = write` without data races.
unsafe impl Send for PcmRing {}
unsafe impl Sync for PcmRing {}

impl PcmRing {
    fn new() -> Self {
        let mut v = Vec::with_capacity(RING_SAMPLES);
        for _ in 0..RING_SAMPLES {
            v.push(UnsafeCell::new(0.0f32));
        }
        Self {
            buf: v.into_boxed_slice(),
            read: AtomicUsize::new(0),
            write: AtomicUsize::new(0),
        }
    }

    #[inline]
    fn available_samples(&self) -> usize {
        let w = self.write.load(Ordering::Acquire);
        let r = self.read.load(Ordering::Acquire);
        w.wrapping_sub(r)
    }

    #[inline]
    fn free_samples(&self) -> usize {
        RING_SAMPLES.saturating_sub(2).saturating_sub(self.available_samples())
    }

    fn push_samples(&self, samples: &[f32]) -> usize {
        let free = self.free_samples() & !1;
        let n = samples.len().min(free) & !1;
        if n == 0 {
            return 0;
        }
        let w = self.write.load(Ordering::Relaxed);
        for (i, &s) in samples[..n].iter().enumerate() {
            unsafe {
                *self.buf[(w.wrapping_add(i)) & RING_MASK].get() = s;
            }
        }
        self.write.store(w.wrapping_add(n), Ordering::Release);
        n
    }

    fn pop_samples(&self, out: &mut [f32]) -> usize {
        let avail = self.available_samples() & !1;
        let want = out.len() & !1;
        let n = want.min(avail);
        let r = self.read.load(Ordering::Relaxed);
        for i in 0..n {
            out[i] = unsafe { *self.buf[(r.wrapping_add(i)) & RING_MASK].get() };
        }
        if n > 0 {
            self.read.store(r.wrapping_add(n), Ordering::Release);
        }
        if n < out.len() {
            out[n..].fill(0.0);
        }
        n
    }

    /// Drops what was queued before `mark` (a `write` cursor) and keeps what came after.
    fn skip_to(&self, mark: usize) {
        let r = self.read.load(Ordering::Acquire);
        if mark.wrapping_sub(r) <= RING_SAMPLES {
            self.read.store(mark, Ordering::Release);
        }
    }
}

/// Tests listen to what comes out (left channel), with the seconds heard before each piece.
#[cfg(test)]
pub static TAP: Mutex<Vec<(f64, u32, Vec<f32>)>> = Mutex::new(Vec::new());

#[cfg(test)]
fn tap(played_ns: u64, rate: u32, samples: &[f32]) {
    let left = samples.iter().step_by(2).copied().collect();
    TAP.lock().unwrap().push((played_ns as f64 / 1e9, rate, left));
}

/// Where the song is, from the audio that really came out of the speaker. VLC refreshes its own
/// clock only now and then (it lags up to a second, then jumps back into place), which made the
/// synced lyrics step back and forth; here it only corrects a lasting difference.
pub struct HeardClock {
    /// The song's position when nothing had been heard yet.
    base: f64,
    rate: f64,
    /// The speed changed, but until this much was heard the sound is still at the old one.
    turning: Option<(f64, f64)>,
    /// Just asked to jump there: counts from the last flush.
    jump: Option<(f64, u32)>,
    /// How far VLC's clock was from this one in the last readings.
    gaps: std::collections::VecDeque<f64>,
}

impl HeardClock {
    /// Readings (one every 100 ms) in which VLC's clock is surely fresh at least once.
    const WINDOW: usize = 30;
    /// Readings after a jump during which VLC may still flush its own audio.
    const SETTLING: u32 = 10;

    pub fn new() -> Self {
        Self { base: 0.0, rate: 1.0, turning: None, jump: None, gaps: std::collections::VecDeque::new() }
    }

    pub fn jumped(&mut self, to: f64) {
        self.turning = None;
        self.jump = Some((to, 0));
        self.gaps.clear();
    }

    /// `queued`: seconds of audio already made at the old speed, here and inside VLC.
    pub fn set_rate(&mut self, rate: f64, heard: f64, queued: f64) {
        if rate == self.rate {
            return;
        }
        let at = if heard > 0.0 { heard + queued } else { 0.0 };
        self.turning = (at > 0.0).then_some((at, self.rate));
        self.base += at * (self.rate - rate);
        self.rate = rate;
        self.gaps.clear();
    }

    /// `heard` and `flushed`: seconds of audio (see `heard_seconds`); `reported`: VLC's position.
    pub fn at(&mut self, heard: f64, flushed: f64, reported: f64) -> f64 {
        if let Some((to, readings)) = self.jump {
            self.base = to - flushed * self.rate;
            self.jump = (readings < Self::SETTLING).then_some((to, readings + 1));
            return (self.base + heard * self.rate).max(to);
        }
        let mut here = self.base + heard * self.rate;
        if let Some((at, before)) = self.turning {
            if heard < at {
                here += (at - heard) * (self.rate - before);
            } else {
                self.turning = None;
            }
        }
        if self.gaps.len() == Self::WINDOW {
            self.gaps.pop_front();
        }
        self.gaps.push_back(reported - here);
        // VLC only ever lags: the freshest reading of the window is the good one.
        let gap = self.gaps.iter().copied().fold(f64::MIN, f64::max);
        if self.gaps.len() == Self::WINDOW && !(-1.6..0.35).contains(&gap) {
            self.base += gap;
            self.gaps.clear();
            return (here + gap).max(0.0);
        }
        here.max(0.0)
    }
}

pub struct SharedAudioState {
    ring: PcmRing,
    pub paused: AtomicBool,
    pub stopped: AtomicBool,
    pub setup_ready: AtomicBool,
    pub flush_epoch: AtomicUsize,
    /// End of the audio the last flush throws away. VLC sends the new position's audio at once,
    /// often before the speaker gets to the flush: emptying the queue then ate up to half a second
    /// of it, and the lyrics stayed behind from there on.
    flush_mark: AtomicUsize,
    pub volume_bits: AtomicU32,
    pub bit_perfect: AtomicBool,
    pub source_rate: AtomicU32,
    pub output_rate: AtomicU32,
    pub effects: Mutex<Effects>,
    pub effects_gen: AtomicU64,
    /// Delay added by the DSP chain right now (pitch shifter), in output frames.
    pub dsp_latency_frames: AtomicUsize,
    /// Song audio handed to the speaker so far, in nanoseconds (silence doesn't count).
    played_ns: AtomicU64,
    /// `played_ns` at the last flush: what comes after it is the new position.
    flushed_at_ns: AtomicU64,
    pub device_name: Mutex<Option<String>>,
    /// Input conversion scratch + SRC resampler owned solely by VLC's single `amem` producer thread.
    producer_scratch: Mutex<ProducerState>,
}

struct ProducerState {
    resampler: SincResampler,
    f32_in: Vec<f32>,
    resampled: Vec<f32>,
    last_in_rate: u32,
    last_out_rate: u32,
    seen_flush_epoch: usize,
}

impl SharedAudioState {
    pub fn new(initial_effects: Effects, volume: f32, bit_perfect: bool, device: Option<String>) -> Arc<Self> {
        Arc::new(Self {
            ring: PcmRing::new(),
            paused: AtomicBool::new(false),
            stopped: AtomicBool::new(false),
            setup_ready: AtomicBool::new(false),
            flush_epoch: AtomicUsize::new(0),
            flush_mark: AtomicUsize::new(0),
            volume_bits: AtomicU32::new(volume.clamp(0.0, 2.0).to_bits()),
            bit_perfect: AtomicBool::new(bit_perfect),
            source_rate: AtomicU32::new(48_000),
            output_rate: AtomicU32::new(48_000),
            effects: Mutex::new(initial_effects),
            effects_gen: AtomicU64::new(1),
            dsp_latency_frames: AtomicUsize::new(0),
            played_ns: AtomicU64::new(0),
            flushed_at_ns: AtomicU64::new(0),
            device_name: Mutex::new(device),
            producer_scratch: Mutex::new(ProducerState {
                resampler: SincResampler::new(),
                f32_in: Vec::with_capacity(8192),
                resampled: Vec::with_capacity(8192),
                last_in_rate: 0,
                last_out_rate: 0,
                seen_flush_epoch: 0,
            }),
        })
    }

    pub fn set_effects(&self, fx: Effects) {
        if let Ok(mut guard) = self.effects.lock() {
            *guard = fx;
            self.effects_gen.fetch_add(1, Ordering::Release);
        }
    }

    /// Called by libVLC's `amem` `play` callback with stereo `S16N` PCM frames.
    pub fn push_s16_stereo(&self, pcm_i16: &[i16]) {
        if self.stopped.load(Ordering::Relaxed) || pcm_i16.is_empty() {
            return;
        }
        let epoch_at_entry = self.flush_epoch.load(Ordering::Acquire);
        let in_rate = self.source_rate.load(Ordering::Relaxed).max(8_000);
        let out_rate = self.output_rate.load(Ordering::Relaxed).max(8_000);

        let Ok(mut prod) = self.producer_scratch.lock() else { return };
        let cur_epoch = self.flush_epoch.load(Ordering::Acquire);
        if prod.seen_flush_epoch != cur_epoch {
            prod.resampler.reset();
            prod.seen_flush_epoch = cur_epoch;
        }
        if cur_epoch != epoch_at_entry {
            return;
        }
        if prod.last_in_rate != in_rate || prod.last_out_rate != out_rate {
            prod.resampler.reset();
            prod.last_in_rate = in_rate;
            prod.last_out_rate = out_rate;
        }
        let ProducerState {
            resampler,
            f32_in,
            resampled,
            ..
        } = &mut *prod;

        f32_in.clear();
        f32_in.reserve(pcm_i16.len());
        const INV_32768: f32 = 1.0 / 32768.0;
        for &s in pcm_i16 {
            f32_in.push((s as f32) * INV_32768);
        }

        let to_push: &[f32] = if in_rate == out_rate {
            f32_in.as_slice()
        } else {
            resampler.process(f32_in, in_rate, out_rate, resampled);
            resampled.as_slice()
        };

        // Backpressure: VLC waits while `BUFFER_SECONDS` are already queued, so its clock stays
        // close to what is heard (and no sample is ever dropped).
        let cap = (((out_rate as f32 * BUFFER_SECONDS) as usize) * 2).clamp(4096, RING_SAMPLES - 2);
        let mut offset = 0;
        let deadline = Instant::now() + Duration::from_millis(800);
        while offset < to_push.len() && !self.stopped.load(Ordering::Relaxed) {
            if self.flush_epoch.load(Ordering::Acquire) != cur_epoch {
                prod.resampler.reset();
                prod.seen_flush_epoch = self.flush_epoch.load(Ordering::Acquire);
                return;
            }
            let room = cap.saturating_sub(self.ring.available_samples()) & !1;
            let end = (offset + room).min(to_push.len());
            let pushed = if room == 0 { 0 } else { self.ring.push_samples(&to_push[offset..end]) };
            offset += pushed;
            if offset < to_push.len() {
                if Instant::now() >= deadline {
                    break;
                }
                std::thread::sleep(Duration::from_millis(4));
            }
        }
    }

    /// Audio decoded by VLC but not heard yet (queued here plus the DSP delay), in seconds.
    /// VLC's clock runs this far ahead of the speaker.
    pub fn buffered_seconds(&self) -> f64 {
        let rate = self.output_rate.load(Ordering::Relaxed).max(8_000) as f64;
        let queued = (self.ring.available_samples() / 2) as f64;
        let dsp = self.dsp_latency_frames.load(Ordering::Relaxed) as f64;
        (queued + dsp) / rate
    }

    /// Song audio heard so far, and up to the last flush, in seconds.
    pub fn heard_seconds(&self) -> (f64, f64) {
        let rate = self.output_rate.load(Ordering::Relaxed).max(8_000) as f64;
        let dsp = self.dsp_latency_frames.load(Ordering::Relaxed) as f64 / rate;
        let played = self.played_ns.load(Ordering::Acquire) as f64 / 1e9;
        (played - dsp, self.flushed_at_ns.load(Ordering::Acquire) as f64 / 1e9)
    }

    pub fn request_flush(&self) {
        self.flushed_at_ns.store(self.played_ns.load(Ordering::Acquire), Ordering::Release);
        self.flush_mark.store(self.ring.write.load(Ordering::Acquire), Ordering::Release);
        let next = self.flush_epoch.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
        if let Ok(mut prod) = self.producer_scratch.try_lock() {
            prod.resampler.reset();
            prod.seen_flush_epoch = next;
        }
    }

    pub fn drain_wait(&self) {
        let epoch = self.flush_epoch.load(Ordering::Acquire);
        let deadline = Instant::now() + Duration::from_millis(2400);
        while !self.stopped.load(Ordering::Relaxed)
            && !self.paused.load(Ordering::Relaxed)
            && self.flush_epoch.load(Ordering::Acquire) == epoch
            && self.ring.available_samples() > 0
            && Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}

/// Real-time consumer processor owned exclusively by the hardware output callback thread.
struct CallbackConsumer {
    shared: Arc<SharedAudioState>,
    dsp: DspChain,
    effects: Effects,
    seen_effects_gen: u64,
    seen_flush_epoch: usize,
    pause_gain: f32,
    #[allow(dead_code)]
    scratch: Vec<f32>,
}

impl CallbackConsumer {
    fn new(shared: Arc<SharedAudioState>, out_rate: u32) -> Self {
        let seen_gen = shared.effects_gen.load(Ordering::Acquire);
        let fx = shared
            .effects
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default();
        let seen_flush = shared.flush_epoch.load(Ordering::Acquire);
        let start_gain = if shared.paused.load(Ordering::Relaxed) { 0.0 } else { 1.0 };
        Self {
            shared,
            dsp: DspChain::new(out_rate),
            effects: fx,
            seen_effects_gen: seen_gen,
            seen_flush_epoch: seen_flush,
            pause_gain: start_gain,
            scratch: Vec::with_capacity(8192),
        }
    }

    #[inline]
    fn render_stereo_f32(&mut self, out: &mut [f32], out_rate: u32) {
        self.dsp.set_sample_rate(out_rate);

        let cur_flush = self.shared.flush_epoch.load(Ordering::Acquire);
        if cur_flush != self.seen_flush_epoch {
            self.seen_flush_epoch = cur_flush;
            self.shared.ring.skip_to(self.shared.flush_mark.load(Ordering::Acquire));
            self.dsp.reset();
        }

        let cur_gen = self.shared.effects_gen.load(Ordering::Acquire);
        if cur_gen != self.seen_effects_gen {
            if let Ok(guard) = self.shared.effects.try_lock() {
                self.effects = guard.clone();
                self.seen_effects_gen = cur_gen;
            }
        }

        if self.shared.stopped.load(Ordering::Relaxed) {
            self.pause_gain = 0.0;
            out.fill(0.0);
            return;
        }

        let is_paused = self.shared.paused.load(Ordering::Relaxed);
        if is_paused && self.pause_gain <= 0.0001 {
            self.pause_gain = 0.0;
            out.fill(0.0);
            return;
        }

        let popped = self.shared.ring.pop_samples(out);
        if popped == 0 {
            if is_paused {
                self.pause_gain = 0.0;
            }
            return;
        }
        #[cfg(test)]
        tap(self.shared.played_ns.load(Ordering::Acquire), out_rate, &out[..popped]);
        self.shared.played_ns.fetch_add((popped / 2) as u64 * 1_000_000_000 / out_rate.max(1) as u64, Ordering::AcqRel);

        let vol = f32::from_bits(self.shared.volume_bits.load(Ordering::Relaxed));
        let bit_perfect = self.shared.bit_perfect.load(Ordering::Relaxed);
        self.dsp.process_interleaved(out, &self.effects, vol, bit_perfect);
        self.shared.dsp_latency_frames.store(self.dsp.latency_frames(), Ordering::Relaxed);

        // Clickless ~4 ms linear pause/resume micro-ramp prevents mid-waveform step discontinuities.
        let target_gate = if is_paused { 0.0f32 } else { 1.0f32 };
        if (self.pause_gain - target_gate).abs() > 1e-4 {
            let step = 1.0 / ((out_rate as f32 * 0.004).max(32.0));
            for frame in out.chunks_exact_mut(2) {
                if self.pause_gain < target_gate {
                    self.pause_gain = (self.pause_gain + step).min(1.0);
                } else {
                    self.pause_gain = (self.pause_gain - step).max(0.0);
                }
                frame[0] *= self.pause_gain;
                frame[1] *= self.pause_gain;
            }
        }

        // Lock-free internal spectrum tap: zero work unless a visualizer/spectrum is actively visible!
        if vol > 0.001 && !is_paused {
            spectrum::push_pcm_interleaved(out, 2, out_rate);
        }
    }
}

// =============================================================================================
// Platform Hardware Output Streams
// =============================================================================================

#[cfg(not(target_os = "android"))]
mod platform_out {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};

    pub struct PlatformSink {
        _stream: cpal::Stream,
        pub actual_rate: u32,
    }

    // `cpal::Stream` on Windows WASAPI wraps thread handles/channels and is safe to drop on worker threads;
    // wrapping in a dedicated owner keeps `Player` Send across engine prepare/discard threads.
    unsafe impl Send for PlatformSink {}

    pub fn enumerate_output_devices() -> Vec<(String, String)> {
        let host = cpal::default_host();
        let Ok(devices) = host.output_devices() else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for dev in devices {
            if let Ok(desc) = dev.description() {
                let name = desc.name().trim().to_string();
                if !name.is_empty() && !out.iter().any(|(id, _)| id == &name) {
                    out.push((name.clone(), name));
                }
            }
        }
        out
    }

    /// The device the system plays through right now.
    pub fn default_output_name() -> Option<String> {
        let name = cpal::default_host().default_output_device()?.description().ok()?.name().trim().to_string();
        (!name.is_empty()).then_some(name)
    }

    pub fn open_sink(shared: Arc<SharedAudioState>, desired_rate: u32) -> Result<PlatformSink, String> {
        let host = cpal::default_host();
        let wanted_name = shared.device_name.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
        let device = if !wanted_name.is_empty() {
            host.output_devices()
                .ok()
                .and_then(|mut it| {
                    it.find(|d| {
                        d.description()
                            .ok()
                            .is_some_and(|desc| desc.name().trim() == wanted_name.as_str())
                    })
                })
                .or_else(|| host.default_output_device())
        } else {
            host.default_output_device()
        }
        .ok_or_else(|| "No se encontró dispositivo de salida de audio".to_string())?;

        let default_cfg = device.default_output_config().map_err(|e| e.to_string())?;
        let bit_perfect = shared.bit_perfect.load(Ordering::Relaxed);

        // In Bit-Perfect mode, attempt to open the endpoint directly at the file's native sample rate
        // if supported by the audio driver; otherwise use the device's native rate + Kaiser-sinc SRC.
        let chosen_cfg = if bit_perfect && desired_rate >= 8_000 {
            device
                .supported_output_configs()
                .ok()
                .and_then(|configs| {
                    configs
                        .filter(|c| {
                            c.channels() == 2
                                && c.min_sample_rate() <= desired_rate
                                && desired_rate <= c.max_sample_rate()
                        })
                        .find_map(|c| {
                            (c.sample_format() == cpal::SampleFormat::F32)
                                .then(|| c.with_sample_rate(desired_rate))
                        })
                })
                .unwrap_or_else(|| default_cfg.clone())
        } else {
            default_cfg
        };

        let out_rate = chosen_cfg.sample_rate();
        let channels = chosen_cfg.channels().max(1) as usize;
        shared.output_rate.store(out_rate, Ordering::Release);

        let mut consumer = CallbackConsumer::new(shared, out_rate);
        let stream_cfg: cpal::StreamConfig = chosen_cfg.config();
        let err_fn = |_| {};

        let stream = match chosen_cfg.sample_format() {
            cpal::SampleFormat::F32 => device.build_output_stream(
                stream_cfg,
                move |data: &mut [f32], _| {
                    if channels == 2 {
                        consumer.render_stereo_f32(data, out_rate);
                    } else {
                        let frames = data.len() / channels;
                        consumer.scratch.resize(frames * 2, 0.0);
                        let tmp = std::mem::take(&mut consumer.scratch);
                        let mut stereo = tmp;
                        consumer.render_stereo_f32(&mut stereo, out_rate);
                        for f in 0..frames {
                            let l = stereo[f * 2];
                            let r = stereo[f * 2 + 1];
                            if channels == 1 {
                                data[f] = 0.5 * (l + r);
                            } else {
                                data[f * channels] = l;
                                data[f * channels + 1] = r;
                                for c in 2..channels {
                                    data[f * channels + c] = 0.0;
                                }
                            }
                        }
                        consumer.scratch = stereo;
                    }
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I16 => device.build_output_stream(
                stream_cfg,
                move |data: &mut [i16], _| {
                    let frames = data.len() / channels;
                    let mut stereo = std::mem::take(&mut consumer.scratch);
                    stereo.resize(frames * 2, 0.0);
                    consumer.render_stereo_f32(&mut stereo, out_rate);
                    for f in 0..frames {
                        let l = (stereo[f * 2].clamp(-1.0, 1.0) * 32767.0) as i16;
                        let r = (stereo[f * 2 + 1].clamp(-1.0, 1.0) * 32767.0) as i16;
                        if channels == 1 {
                            data[f] = ((l as i32 + r as i32) / 2) as i16;
                        } else {
                            data[f * channels] = l;
                            data[f * channels + 1] = r;
                            for c in 2..channels {
                                data[f * channels + c] = 0;
                            }
                        }
                    }
                    consumer.scratch = stereo;
                },
                err_fn,
                None,
            ),
            cpal::SampleFormat::I32 => device.build_output_stream(
                stream_cfg,
                move |data: &mut [i32], _| {
                    let frames = data.len() / channels;
                    let mut stereo = std::mem::take(&mut consumer.scratch);
                    stereo.resize(frames * 2, 0.0);
                    consumer.render_stereo_f32(&mut stereo, out_rate);
                    for f in 0..frames {
                        let l = (stereo[f * 2].clamp(-1.0, 1.0) * 2_147_483_520.0) as i32;
                        let r = (stereo[f * 2 + 1].clamp(-1.0, 1.0) * 2_147_483_520.0) as i32;
                        if channels == 1 {
                            data[f] = (l / 2) + (r / 2);
                        } else {
                            data[f * channels] = l;
                            data[f * channels + 1] = r;
                            for c in 2..channels {
                                data[f * channels + c] = 0;
                            }
                        }
                    }
                    consumer.scratch = stereo;
                },
                err_fn,
                None,
            ),
            other => return Err(format!("Formato de salida no soportado: {other:?}")),
        }
        .map_err(|e| format!("No se pudo abrir flujo de audio: {e}"))?;

        stream.play().map_err(|e| format!("No se pudo iniciar salida de audio: {e}"))?;
        Ok(PlatformSink {
            _stream: stream,
            actual_rate: out_rate,
        })
    }
}

#[cfg(target_os = "android")]
mod platform_out {
    use super::*;
    use std::ffi::c_void;
    use std::sync::OnceLock;

    use libloading::Library;

    const AAUDIO_OK: i32 = 0;
    const AAUDIO_DIRECTION_OUTPUT: i32 = 0;
    const AAUDIO_FORMAT_PCM_I16: i32 = 1;
    const AAUDIO_FORMAT_PCM_FLOAT: i32 = 2;
    const AAUDIO_SHARING_MODE_EXCLUSIVE: i32 = 0;
    const AAUDIO_SHARING_MODE_SHARED: i32 = 1;
    const AAUDIO_PERFORMANCE_MODE_NONE: i32 = 10;
    const AAUDIO_PERFORMANCE_MODE_POWER_SAVING: i32 = 11;
    const AAUDIO_USAGE_MEDIA: i32 = 1;
    const AAUDIO_CONTENT_TYPE_MUSIC: i32 = 2;
    const AAUDIO_SESSION_ID_NONE: i32 = -1;
    const AAUDIO_CALLBACK_RESULT_CONTINUE: i32 = 0;
    const AAUDIO_CALLBACK_RESULT_STOP: i32 = 1;

    type AAudioBuilder = *mut c_void;
    type AAudioStream = *mut c_void;
    type DataCb = unsafe extern "C" fn(AAudioStream, *mut c_void, *mut c_void, i32) -> i32;
    type ErrorCb = unsafe extern "C" fn(AAudioStream, *mut c_void, i32);

    #[allow(non_snake_case)]
    struct AAudioApi {
        _lib: Library,
        create_builder: unsafe extern "C" fn(*mut AAudioBuilder) -> i32,
        delete_builder: unsafe extern "C" fn(AAudioBuilder) -> i32,
        set_direction: unsafe extern "C" fn(AAudioBuilder, i32),
        set_sample_rate: unsafe extern "C" fn(AAudioBuilder, i32),
        set_channel_count: unsafe extern "C" fn(AAudioBuilder, i32),
        set_format: unsafe extern "C" fn(AAudioBuilder, i32),
        set_sharing_mode: unsafe extern "C" fn(AAudioBuilder, i32),
        set_performance_mode: unsafe extern "C" fn(AAudioBuilder, i32),
        set_usage: Option<unsafe extern "C" fn(AAudioBuilder, i32)>,
        set_content_type: Option<unsafe extern "C" fn(AAudioBuilder, i32)>,
        set_session_id: Option<unsafe extern "C" fn(AAudioBuilder, i32)>,
        set_data_callback: unsafe extern "C" fn(AAudioBuilder, DataCb, *mut c_void),
        set_error_callback: unsafe extern "C" fn(AAudioBuilder, ErrorCb, *mut c_void),
        open_stream: unsafe extern "C" fn(AAudioBuilder, *mut AAudioStream) -> i32,
        request_start: unsafe extern "C" fn(AAudioStream) -> i32,
        request_stop: unsafe extern "C" fn(AAudioStream) -> i32,
        close_stream: unsafe extern "C" fn(AAudioStream) -> i32,
        get_sample_rate: unsafe extern "C" fn(AAudioStream) -> i32,
        get_format: unsafe extern "C" fn(AAudioStream) -> i32,
    }

    unsafe impl Send for AAudioApi {}
    unsafe impl Sync for AAudioApi {}

    static AAUDIO: OnceLock<Result<AAudioApi, String>> = OnceLock::new();

    fn api() -> Result<&'static AAudioApi, String> {
        AAUDIO
            .get_or_init(|| unsafe {
                let lib = Library::new("libaaudio.so").map_err(|e| format!("libaaudio.so: {e}"))?;
                macro_rules! sym {
                    ($name:literal) => {
                        *lib.get($name).map_err(|e| format!("{}: {e}", String::from_utf8_lossy($name)))?
                    };
                }
                macro_rules! opt_sym {
                    ($name:literal) => {
                        lib.get($name).ok().map(|s| *s)
                    };
                }
                Ok(AAudioApi {
                    create_builder: sym!(b"AAudio_createStreamBuilder\0"),
                    delete_builder: sym!(b"AAudioStreamBuilder_delete\0"),
                    set_direction: sym!(b"AAudioStreamBuilder_setDirection\0"),
                    set_sample_rate: sym!(b"AAudioStreamBuilder_setSampleRate\0"),
                    set_channel_count: sym!(b"AAudioStreamBuilder_setChannelCount\0"),
                    set_format: sym!(b"AAudioStreamBuilder_setFormat\0"),
                    set_sharing_mode: sym!(b"AAudioStreamBuilder_setSharingMode\0"),
                    set_performance_mode: sym!(b"AAudioStreamBuilder_setPerformanceMode\0"),
                    set_usage: opt_sym!(b"AAudioStreamBuilder_setUsage\0"),
                    set_content_type: opt_sym!(b"AAudioStreamBuilder_setContentType\0"),
                    set_session_id: opt_sym!(b"AAudioStreamBuilder_setSessionId\0"),
                    set_data_callback: sym!(b"AAudioStreamBuilder_setDataCallback\0"),
                    set_error_callback: sym!(b"AAudioStreamBuilder_setErrorCallback\0"),
                    open_stream: sym!(b"AAudioStreamBuilder_openStream\0"),
                    request_start: sym!(b"AAudioStream_requestStart\0"),
                    request_stop: sym!(b"AAudioStream_requestStop\0"),
                    close_stream: sym!(b"AAudioStream_close\0"),
                    get_sample_rate: sym!(b"AAudioStream_getSampleRate\0"),
                    get_format: sym!(b"AAudioStream_getFormat\0"),
                    _lib: lib,
                })
            })
            .as_ref()
            .map_err(Clone::clone)
    }

    struct AndroidCallbackCtx {
        consumer: CallbackConsumer,
        format: AtomicU32,
        rate: AtomicU32,
        disconnected: AtomicBool,
        /// When the data callback last ran (`now_ms`): a stream Android stopped asking for audio
        /// without reporting an error (an exclusive DAC stream another app took) is reopened.
        last_callback_ms: AtomicU64,
    }

    /// Milliseconds on a monotonic clock, cheap enough for the audio callback.
    fn now_ms() -> u64 {
        static START: OnceLock<std::time::Instant> = OnceLock::new();
        START.get_or_init(std::time::Instant::now).elapsed().as_millis() as u64
    }

    /// A running stream gets a callback every few milliseconds; this long without one is stuck.
    const STALL_MS: u64 = 900;

    unsafe extern "C" fn on_aaudio_data(
        _stream: AAudioStream,
        user_data: *mut c_void,
        audio_data: *mut c_void,
        num_frames: i32,
    ) -> i32 {
        if user_data.is_null() || audio_data.is_null() || num_frames <= 0 {
            return AAUDIO_CALLBACK_RESULT_CONTINUE;
        }
        let ctx = &mut *(user_data as *mut AndroidCallbackCtx);
        ctx.last_callback_ms.store(now_ms(), Ordering::Relaxed);
        if ctx.disconnected.load(Ordering::Relaxed)
            || ctx.consumer.shared.stopped.load(Ordering::Relaxed)
        {
            return AAUDIO_CALLBACK_RESULT_STOP;
        }
        let frames = num_frames as usize;
        let out_rate = ctx.rate.load(Ordering::Relaxed).max(8_000);
        let fmt = ctx.format.load(Ordering::Relaxed) as i32;

        if fmt == AAUDIO_FORMAT_PCM_FLOAT {
            let out = std::slice::from_raw_parts_mut(audio_data as *mut f32, frames * 2);
            ctx.consumer.render_stereo_f32(out, out_rate);
        } else {
            let out_i16 = std::slice::from_raw_parts_mut(audio_data as *mut i16, frames * 2);
            let mut stereo = std::mem::take(&mut ctx.consumer.scratch);
            stereo.resize(frames * 2, 0.0);
            ctx.consumer.render_stereo_f32(&mut stereo, out_rate);
            for (dst, &src) in out_i16.iter_mut().zip(stereo.iter()) {
                *dst = (src.clamp(-1.0, 1.0) * 32767.0) as i16;
            }
            ctx.consumer.scratch = stereo;
        }
        AAUDIO_CALLBACK_RESULT_CONTINUE
    }

    unsafe extern "C" fn on_aaudio_error(
        _stream: AAudioStream,
        user_data: *mut c_void,
        _error: i32,
    ) {
        if user_data.is_null() {
            return;
        }
        let ctx = &*(user_data as *const AndroidCallbackCtx);
        // Mark disconnected so the watchdog reopens seamlessly on the newly routed endpoint
        // (e.g. Bluetooth earbuds connected/disconnected). Per AAudio spec, never close on callback thread.
        ctx.disconnected.store(true, Ordering::Release);
    }

    pub struct PlatformSink {
        stop_watchdog: Arc<AtomicBool>,
        watchdog: Option<std::thread::JoinHandle<()>>,
        pub actual_rate: u32,
    }

    unsafe fn open_raw_aaudio_stream(
        a: &AAudioApi,
        ctx_ptr: *mut AndroidCallbackCtx,
        desired_rate: u32,
        bit_perfect: bool,
    ) -> Result<(AAudioStream, u32, i32), String> {
        let try_open = |rate: i32, fmt: i32, exclusive: bool| -> Option<AAudioStream> {
            let mut builder: AAudioBuilder = std::ptr::null_mut();
            if (a.create_builder)(&mut builder) != AAUDIO_OK || builder.is_null() {
                return None;
            }
            (a.set_direction)(builder, AAUDIO_DIRECTION_OUTPUT);
            (a.set_channel_count)(builder, 2);
            (a.set_format)(builder, fmt);
            if rate > 0 {
                (a.set_sample_rate)(builder, rate);
            }
            (a.set_sharing_mode)(
                builder,
                if exclusive { AAUDIO_SHARING_MODE_EXCLUSIVE } else { AAUDIO_SHARING_MODE_SHARED },
            );
            (a.set_performance_mode)(
                builder,
                if bit_perfect {
                    AAUDIO_PERFORMANCE_MODE_NONE
                } else {
                    AAUDIO_PERFORMANCE_MODE_POWER_SAVING
                },
            );
            if let Some(set_usage) = a.set_usage {
                set_usage(builder, AAUDIO_USAGE_MEDIA);
            }
            if let Some(set_ct) = a.set_content_type {
                set_ct(builder, AAUDIO_CONTENT_TYPE_MUSIC);
            }
            if let Some(set_sid) = a.set_session_id {
                // Force `AAUDIO_SESSION_ID_NONE`: bypasses AudioFlinger legacy Java AudioEffects /
                // OEM DRC pumping and keeps Android's clean FastMixer float path!
                set_sid(builder, AAUDIO_SESSION_ID_NONE);
            }
            (a.set_data_callback)(builder, on_aaudio_data, ctx_ptr as *mut c_void);
            (a.set_error_callback)(builder, on_aaudio_error, ctx_ptr as *mut c_void);

            let mut stream: AAudioStream = std::ptr::null_mut();
            let rc = (a.open_stream)(builder, &mut stream);
            (a.delete_builder)(builder);
            if rc == AAUDIO_OK && !stream.is_null() {
                Some(stream)
            } else {
                None
            }
        };

        let req_rate = desired_rate.clamp(8_000, 192_000) as i32;
        // Opens and starts one configuration; a stream that opens but won't start (the DAC busy
        // with another app in exclusive mode) is closed and the next one is tried.
        let start = |stream: AAudioStream| -> Option<(AAudioStream, u32, i32)> {
            let actual_rate = (a.get_sample_rate)(stream).max(8_000) as u32;
            let actual_fmt = (a.get_format)(stream);
            (*ctx_ptr).rate.store(actual_rate, Ordering::Release);
            (*ctx_ptr).format.store(actual_fmt as u32, Ordering::Release);
            (*ctx_ptr).disconnected.store(false, Ordering::Release);
            (*ctx_ptr).last_callback_ms.store(now_ms(), Ordering::Release);
            if (a.request_start)(stream) == AAUDIO_OK {
                Some((stream, actual_rate, actual_fmt))
            } else {
                (a.close_stream)(stream);
                None
            }
        };
        let attempts: [(i32, i32, bool); 4] = [
            (req_rate, AAUDIO_FORMAT_PCM_FLOAT, true),
            (req_rate, AAUDIO_FORMAT_PCM_FLOAT, false),
            (0, AAUDIO_FORMAT_PCM_FLOAT, false),
            (0, AAUDIO_FORMAT_PCM_I16, false),
        ];
        for (rate, fmt, exclusive) in attempts {
            if exclusive && !bit_perfect {
                continue;
            }
            if let Some(started) = try_open(rate, fmt, exclusive).and_then(|s| start(s)) {
                return Ok(started);
            }
        }
        (*ctx_ptr).disconnected.store(true, Ordering::Release);
        Err("AAudio no pudo abrir la salida de audio".to_string())
    }

    pub fn enumerate_output_devices() -> Vec<(String, String)> {
        Vec::new()
    }

    pub fn open_sink(shared: Arc<SharedAudioState>, desired_rate: u32) -> Result<PlatformSink, String> {
        let a = api()?;
        let bit_perfect = shared.bit_perfect.load(Ordering::Relaxed);
        let mut boxed_ctx = Box::new(AndroidCallbackCtx {
            consumer: CallbackConsumer::new(shared.clone(), desired_rate.max(48_000)),
            format: AtomicU32::new(AAUDIO_FORMAT_PCM_FLOAT as u32),
            rate: AtomicU32::new(desired_rate.max(48_000)),
            disconnected: AtomicBool::new(false),
            last_callback_ms: AtomicU64::new(now_ms()),
        });
        let ctx_ptr: *mut AndroidCallbackCtx = &mut *boxed_ctx;

        let (initial_stream, actual_rate, _) =
            unsafe { open_raw_aaudio_stream(a, ctx_ptr, desired_rate, bit_perfect)? };
        shared.output_rate.store(actual_rate, Ordering::Release);

        let stop_watchdog = Arc::new(AtomicBool::new(false));
        let stop_flag = stop_watchdog.clone();
        let raw_ctx_addr = Box::into_raw(boxed_ctx) as usize;
        let initial_stream_addr = initial_stream as usize;

        // Lightweight route-recovery & lifecycle owner thread (sleeps calmly, zero busy polling,
        // automatically reopens AAudio stream if Bluetooth or wired headphones connect/disconnect).
        let watchdog = std::thread::Builder::new()
            .name("koda-aaudio".into())
            .spawn(move || unsafe {
                let ctx_ptr = raw_ctx_addr as *mut AndroidCallbackCtx;
                let mut current_stream = initial_stream_addr as AAudioStream;

                while !stop_flag.load(Ordering::Acquire) && !shared.stopped.load(Ordering::Acquire) {
                    // Android stopped asking for audio without an error: treat it as a disconnect.
                    if !current_stream.is_null()
                        && now_ms().saturating_sub((*ctx_ptr).last_callback_ms.load(Ordering::Acquire)) > STALL_MS
                    {
                        (*ctx_ptr).disconnected.store(true, Ordering::Release);
                    }
                    if (*ctx_ptr).disconnected.load(Ordering::Acquire) {
                        if !current_stream.is_null() {
                            let _ = (a.request_stop)(current_stream);
                            let _ = (a.close_stream)(current_stream);
                            current_stream = std::ptr::null_mut();
                        }
                        std::thread::sleep(Duration::from_millis(60));
                        if stop_flag.load(Ordering::Acquire) || shared.stopped.load(Ordering::Acquire) {
                            break;
                        }
                        let bp = shared.bit_perfect.load(Ordering::Relaxed);
                        let want_sr = shared.source_rate.load(Ordering::Relaxed).max(44_100);
                        if let Ok((new_stream, new_rate, _)) =
                            open_raw_aaudio_stream(a, ctx_ptr, want_sr, bp)
                        {
                            shared.output_rate.store(new_rate, Ordering::Release);
                            current_stream = new_stream;
                        } else {
                            std::thread::sleep(Duration::from_millis(200));
                        }
                    } else {
                        std::thread::sleep(Duration::from_millis(45));
                    }
                }

                if !current_stream.is_null() {
                    let _ = (a.request_stop)(current_stream);
                    let _ = (a.close_stream)(current_stream);
                }
                drop(Box::from_raw(ctx_ptr));
            })
            .map_err(|e| format!("Hilo AAudio: {e}"))?;

        Ok(PlatformSink {
            stop_watchdog,
            watchdog: Some(watchdog),
            actual_rate,
        })
    }

    impl Drop for PlatformSink {
        fn drop(&mut self) {
            self.stop_watchdog.store(true, Ordering::Release);
            if let Some(handle) = self.watchdog.take() {
                let _ = handle.join();
            }
        }
    }
}

pub use platform_out::enumerate_output_devices;
#[cfg(feature = "desktop")]
pub use platform_out::default_output_name;

/// Active audio pipeline bound to one `vlc::Player` deck.
pub struct DeckAudioBridge {
    pub shared: Arc<SharedAudioState>,
    sink: Mutex<Option<platform_out::PlatformSink>>,
}

impl DeckAudioBridge {
    pub fn new(effects: Effects, volume: f32, bit_perfect: bool, device: Option<String>) -> Box<Self> {
        Box::new(Self {
            shared: SharedAudioState::new(effects, volume, bit_perfect, device),
            sink: Mutex::new(None),
        })
    }

    pub fn on_setup(&self, source_rate: u32) -> bool {
        self.shared.stopped.store(false, Ordering::Release);
        self.shared.source_rate.store(source_rate, Ordering::Release);
        self.shared.setup_ready.store(true, Ordering::Release);
        // Lazy sink allocation for preloaded Standby decks (`start_paused == true`): avoids
        // running two concurrent hardware audio callbacks and lets Bit-Perfect Exclusive mode
        // hand over cleanly when the active track finishes!
        if self.shared.paused.load(Ordering::Acquire) {
            let tentative = if self.shared.bit_perfect.load(Ordering::Relaxed) {
                source_rate
            } else {
                48_000
            };
            self.shared.output_rate.store(tentative, Ordering::Release);
            return true;
        }
        self.reopen_sink(source_rate)
    }

    pub fn ensure_sink_open(&self) {
        if !self.shared.setup_ready.load(Ordering::Acquire) || self.shared.stopped.load(Ordering::Acquire) {
            return;
        }
        let needs_open = self.sink.lock().map(|g| g.is_none()).unwrap_or(false);
        if needs_open {
            let sr = self.shared.source_rate.load(Ordering::Acquire).max(44_100);
            let _ = self.reopen_sink(sr);
        }
    }

    pub fn reopen_if_active(&self) {
        if !self.shared.setup_ready.load(Ordering::Acquire) || self.shared.stopped.load(Ordering::Acquire) {
            return;
        }
        if self.shared.paused.load(Ordering::Acquire) {
            self.close_sink();
            return;
        }
        let sr = self.shared.source_rate.load(Ordering::Acquire).max(44_100);
        let _ = self.reopen_sink(sr);
    }

    fn reopen_sink(&self, source_rate: u32) -> bool {
        let Ok(mut slot) = self.sink.lock() else { return false };
        *slot = None;
        match platform_out::open_sink(self.shared.clone(), source_rate) {
            Ok(sink) => {
                self.shared.output_rate.store(sink.actual_rate, Ordering::Release);
                *slot = Some(sink);
                true
            }
            Err(err) => {
                eprintln!("[koda-audio] fallo abriendo salida nativa: {err}");
                self.shared.stopped.store(true, Ordering::Release);
                false
            }
        }
    }

    pub fn close_sink(&self) {
        if let Ok(mut slot) = self.sink.lock() {
            *slot = None;
        }
    }

    pub fn on_cleanup(&self) {
        self.shared.setup_ready.store(false, Ordering::Release);
        self.shared.request_flush();
        self.close_sink();
    }

    pub fn shutdown(&self) {
        self.shared.stopped.store(true, Ordering::Release);
        self.shared.setup_ready.store(false, Ordering::Release);
        self.shared.request_flush();
        self.close_sink();
    }
}

impl Drop for DeckAudioBridge {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_clock_ignores_vlcs_late_readings() {
        let mut clock = HeardClock::new();
        for tick in 0..200 {
            let heard = tick as f64 * 0.1;
            // VLC refreshes once a second and says the same in between.
            let here = clock.at(heard, 0.0, heard.floor());
            assert!((here - heard).abs() < 1e-9, "{here} at {heard}");
        }
    }

    #[test]
    fn the_clock_follows_jumps_and_speed() {
        let mut clock = HeardClock::new();
        clock.at(5.0, 0.0, 5.0);
        clock.jumped(60.0);
        assert_eq!(clock.at(5.0, 5.0, 5.0), 60.0);
        assert!((clock.at(6.0, 5.0, 60.2) - 61.0).abs() < 1e-9);
        for tick in 0..20 {
            clock.at(6.0 + tick as f64 * 0.1, 5.0, 61.0);
        }
        // Half a second more at the old speed, then double.
        clock.set_rate(2.0, 8.0, 0.5);
        assert!((clock.at(8.2, 5.0, 63.0) - 63.2).abs() < 1e-9);
        assert!((clock.at(9.5, 5.0, 64.0) - 65.5).abs() < 1e-9);
    }

    #[test]
    fn a_flush_keeps_the_audio_that_came_after_it() {
        let shared = SharedAudioState::new(Effects::default(), 1.0, true, None);
        let mut speaker = CallbackConsumer::new(shared.clone(), 48_000);
        shared.push_s16_stereo(&[1000; 960]);
        shared.request_flush();
        shared.push_s16_stereo(&[8000; 480]);
        let mut out = vec![0.0; 960];
        assert_eq!(shared.ring.available_samples(), 1440);
        speaker.render_stereo_f32(&mut out, 48_000);
        assert_eq!(shared.played_ns.load(Ordering::Acquire), 5_000_000, "only the new 5 ms");
        assert_eq!(shared.ring.available_samples(), 0);
    }

    #[test]
    fn a_lasting_difference_is_corrected() {
        let mut clock = HeardClock::new();
        let mut here = 0.0;
        for tick in 0..60 {
            let heard = tick as f64 * 0.1;
            here = clock.at(heard, 0.0, heard + 3.0);
        }
        assert!((here - 8.9).abs() < 1e-6, "{here}");
    }
}
