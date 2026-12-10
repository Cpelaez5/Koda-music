//! 1.5 ms Lookahead True-Peak Brickwall Limiter (`-1.0 dBTP` / `-0.5 dBFS` ceiling).
//!
//! Uses a pre-allocated circular stereo lookahead delay line + 4-point Catmull-Rom inter-sample
//! peak estimation so reconstructed analog waveforms on Android AudioTrack / AAudio and Windows DACs
//! never clip, even under extreme `+20 dB` EQ + Sub-Bass combinations.

const MAX_LOOKAHEAD: usize = 512;
/// `-0.8 dBTP` ceiling (`0.9120`), leaving generous inter-sample reconstruction margin below `1.0`.
pub const CEILING_LINEAR: f32 = 0.91201084;

pub struct TruePeakLimiter {
    buf_l: [f32; MAX_LOOKAHEAD],
    buf_r: [f32; MAX_LOOKAHEAD],
    req_gain: [f32; MAX_LOOKAHEAD],
    hist_l: [f32; 4],
    hist_r: [f32; 4],
    cursor: usize,
    lookahead: usize,
    current_gain: f32,
    attack_step: f32,
    release_fast: f32,
    release_slow: f32,
    slow_env: f32,
    /// Peak gain reduction observed in the latest block (`0.0` = untouched, negative dB when limiting).
    pub last_gr_db: f32,
    sample_rate: u32,
}

impl TruePeakLimiter {
    pub fn new(sample_rate: u32) -> Self {
        let mut l = Self {
            buf_l: [0.0; MAX_LOOKAHEAD],
            buf_r: [0.0; MAX_LOOKAHEAD],
            req_gain: [1.0; MAX_LOOKAHEAD],
            hist_l: [0.0; 4],
            hist_r: [0.0; 4],
            cursor: 0,
            lookahead: 72,
            current_gain: 1.0,
            attack_step: 0.02,
            release_fast: 0.999,
            release_slow: 0.9998,
            slow_env: 1.0,
            last_gr_db: 0.0,
            sample_rate: 0,
        };
        l.configure(sample_rate);
        l
    }

    pub fn configure(&mut self, sample_rate: u32) {
        let sr = sample_rate.clamp(8_000, 192_000);
        if self.sample_rate == sr {
            return;
        }
        self.sample_rate = sr;
        let srf = sr as f32;
        self.lookahead = ((0.0015 * srf).round() as usize).clamp(16, MAX_LOOKAHEAD - 4);
        self.attack_step = 1.0 / (self.lookahead as f32);
        self.release_fast = (-1.0 / (0.045 * srf)).exp();
        self.release_slow = (-1.0 / (0.220 * srf)).exp();
        self.reset();
    }

    pub fn reset(&mut self) {
        self.buf_l = [0.0; MAX_LOOKAHEAD];
        self.buf_r = [0.0; MAX_LOOKAHEAD];
        self.req_gain = [1.0; MAX_LOOKAHEAD];
        self.hist_l = [0.0; 4];
        self.hist_r = [0.0; 4];
        self.cursor = 0;
        self.current_gain = 1.0;
        self.slow_env = 1.0;
        self.last_gr_db = 0.0;
    }

    #[inline(always)]
    fn estimate_true_peak(h: &mut [f32; 4], x: f32) -> f32 {
        h[0] = h[1];
        h[1] = h[2];
        h[2] = h[3];
        h[3] = x;
        // Sample peak + 2x midpoint cubic Catmull-Rom inter-sample peak estimate.
        let mid = (-h[0] + 9.0 * (h[1] + h[2]) - h[3]) * 0.0625;
        h[2].abs().max(x.abs()).max(mid.abs())
    }

    pub fn process_in_place(&mut self, stereo: &mut [f32]) {
        let len = self.lookahead;
        let mut min_gain_seen = 1.0f32;

        for frame in stereo.chunks_exact_mut(2) {
            let in_l = if frame[0].is_finite() { frame[0] } else { 0.0 };
            let in_r = if frame[1].is_finite() { frame[1] } else { 0.0 };

            let tp_l = Self::estimate_true_peak(&mut self.hist_l, in_l);
            let tp_r = Self::estimate_true_peak(&mut self.hist_r, in_r);
            let peak = tp_l.max(tp_r);
            let needed = if peak > CEILING_LINEAR {
                CEILING_LINEAR / peak
            } else {
                1.0
            };

            let idx = self.cursor;
            let delayed_l = self.buf_l[idx];
            let delayed_r = self.buf_r[idx];
            let exiting_needed = self.req_gain[idx];
            self.buf_l[idx] = in_l;
            self.buf_r[idx] = in_r;
            self.req_gain[idx] = needed;
            self.cursor = if idx + 1 >= len { 0 } else { idx + 1 };

            // Find the minimum required gain across the lookahead horizon so `current_gain`
            // reaches `horizon_min` linearly across `lookahead` samples right as the peak exits.
            let mut horizon_min = needed.min(exiting_needed);
            if horizon_min < 1.0 || self.current_gain < 0.9999 {
                for g in &self.req_gain[..len] {
                    if *g < horizon_min {
                        horizon_min = *g;
                    }
                }
            }

            if horizon_min < self.current_gain {
                let linear_slope = ((1.0 - horizon_min) * self.attack_step).max(self.attack_step * 0.25);
                self.current_gain = (self.current_gain - linear_slope)
                    .max(horizon_min)
                    .min(exiting_needed);
                self.slow_env = self.slow_env.min(self.current_gain);
            } else {
                // Dual-stage adaptive release prevents bass-wave distortion pumping.
                self.slow_env = 1.0 - (1.0 - self.slow_env) * self.release_slow;
                let fast = 1.0 - (1.0 - self.current_gain) * self.release_fast;
                self.current_gain = fast
                    .min(self.slow_env.max(horizon_min))
                    .min(exiting_needed)
                    .min(1.0);
            }

            min_gain_seen = min_gain_seen.min(self.current_gain);
            // Final safety clamp guarantees zero overflow even on unprimed step discontinuities.
            frame[0] = (delayed_l * self.current_gain).clamp(-CEILING_LINEAR, CEILING_LINEAR);
            frame[1] = (delayed_r * self.current_gain).clamp(-CEILING_LINEAR, CEILING_LINEAR);
        }

        self.last_gr_db = if min_gain_seen < 0.999 {
            20.0 * min_gain_seen.max(1e-4).log10()
        } else {
            0.0
        };
    }
}
