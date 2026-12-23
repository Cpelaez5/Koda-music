//! What a stretch of sound is, asked of Shazam. The sound never leaves the device: only a
//! fingerprint does, the strongest points of its spectrum, from which it can't be played back.
//!
//! Shazam publishes neither the format nor the address. Both are known thanks to SongRec
//! (marin-m and contributors, GPL-3.0, https://github.com/marin-m/SongRec); this is Koda's own
//! implementation of what that project documented.

use std::sync::OnceLock;
use std::time::Duration;

use base64::Engine as _;
use realfft::RealFftPlanner;
use ring::rand::{SecureRandom, SystemRandom};
use serde_json::{json, Value};

/// Samples per second the fingerprint is made from.
pub const RATE: usize = 16_000;
const SIZE: usize = 2048;
const HOP: usize = 128;
const BINS: usize = SIZE / 2 + 1;
/// Frames needed after a point to know it stands out.
const AHEAD: usize = 45;

struct Point {
    frame: u32,
    loudness: u16,
    /// In 64ths of a bin.
    pitch: u16,
}

/// The points that stand out, in four bands of pitch.
fn points(samples: &[f32]) -> [Vec<Point>; 4] {
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(SIZE);
    let window: Vec<f32> = (1..=SIZE).map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / (SIZE + 1) as f32).cos()).collect();
    let (mut input, mut output) = (fft.make_input_vec(), fft.make_output_vec());
    let frames = samples.len() / HOP;
    // How strong each pitch is in each frame. Before the first sample there was silence.
    let mut power = vec![0.0f32; frames * BINS];
    for (frame, row) in power.chunks_exact_mut(BINS).enumerate() {
        let end = (frame + 1) * HOP;
        for (i, slot) in input.iter_mut().enumerate() {
            let sample = (end + i).checked_sub(SIZE).map_or(0.0, |at| samples[at]);
            *slot = (sample * 32768.0).clamp(-32768.0, 32767.0).trunc() * window[i];
        }
        if fft.process(&mut input, &mut output).is_err() {
            return Default::default();
        }
        for (slot, c) in row.iter_mut().zip(&output) {
            *slot = (c.norm_sqr() / 131_072.0).max(1e-10);
        }
    }
    // The strongest thing around each point: two pitches up, and some frames later.
    let mut wide = power.clone();
    for row in wide.chunks_exact_mut(BINS) {
        for bin in 0..BINS - 2 {
            row[bin] = row[bin].max(row[bin + 1]).max(row[bin + 2]);
        }
    }
    let near = wide.clone();
    for frame in 0..frames {
        for later in [1, 3, 6] {
            if frame + later < frames {
                for bin in 0..BINS {
                    let there = near[(frame + later) * BINS + bin];
                    let here = &mut wide[frame * BINS + bin];
                    *here = here.max(there);
                }
            }
        }
    }
    let at = |frame: isize, bin: usize| if frame < 0 { 0.0 } else { wide[frame as usize * BINS + bin] };
    let loudness = |power: f32| power.ln().max(1.0 / 64.0) * 1477.3 + 6144.0;
    let mut bands: [Vec<Point>; 4] = Default::default();
    for frame in 0..frames.saturating_sub(AHEAD) {
        let row = &power[frame * BINS..][..BINS];
        let here = frame as isize;
        for bin in 10..BINS - 10 {
            let value = row[bin];
            if value < 1.0 / 64.0 || value < at(here - 3, bin - 1) {
                continue;
            }
            // Louder than the pitches around it…
            let around = [-10isize, -7, -4, -3, 1, 2, 5, 8];
            if around.iter().any(|by| value <= at(here - 3, bin.saturating_add_signed(*by))) {
                continue;
            }
            // …and than the same pitch before and after.
            let times = [-45isize, -38, -31, -24, -17, -10, -7, 1, 4, 11, 18, 25, 32, 39];
            if times.iter().any(|by| value <= at(here + by, bin - 1)) {
                continue;
            }
            // Where the top falls between two pitches.
            let (low, top, high) = (loudness(row[bin - 1]), loudness(value), loudness(row[bin + 1]));
            let bend = 2.0 * top - low - high;
            if bend <= 0.0 {
                continue;
            }
            let pitch = (bin as i32 * 64 + ((high - low) * 32.0 / bend) as i32) as u16;
            let band = match (pitch as f32 * (RATE as f32 / 2.0 / 1024.0 / 64.0)) as i32 {
                250..=519 => 0,
                520..=1449 => 1,
                1450..=3499 => 2,
                3500..=5500 => 3,
                _ => continue,
            };
            bands[band].push(Point { frame: frame as u32, loudness: top as u16, pitch });
        }
    }
    bands
}

fn crc32(bytes: &[u8]) -> u32 {
    !bytes.iter().fold(!0u32, |crc, byte| (0..8).fold(crc ^ *byte as u32, |c, _| if c & 1 == 1 { (c >> 1) ^ 0xEDB8_8320 } else { c >> 1 }))
}

/// The fingerprint of 16 kHz mono sound, as Shazam reads it. `None` when nothing stands out.
fn fingerprint(samples: &[f32]) -> Option<Vec<u8>> {
    let bands = points(samples);
    if bands.iter().all(Vec::is_empty) {
        return None;
    }
    let mut body: Vec<u8> = Vec::new();
    for (band, points) in bands.iter().enumerate().filter(|(_, points)| !points.is_empty()) {
        let mut packed: Vec<u8> = Vec::new();
        let mut last = 0;
        for point in points {
            if point.frame - last >= 255 {
                packed.push(255);
                packed.extend(point.frame.to_le_bytes());
                last = point.frame;
            }
            packed.push((point.frame - last) as u8);
            packed.extend(point.loudness.to_le_bytes());
            packed.extend(point.pitch.to_le_bytes());
            last = point.frame;
        }
        body.extend((0x6003_0040 + band as u32).to_le_bytes());
        body.extend((packed.len() as u32).to_le_bytes());
        packed.resize(packed.len().next_multiple_of(4), 0);
        body.extend(packed);
    }
    let size = body.len() as u32 + 8;
    let length = samples.len() as u32 + (RATE as f32 * 0.24) as u32;
    // From the size on: that is what the checksum covers.
    let words = [size, 0x9411_9c00, 0, 0, 0, 3 << 27, 0, 0, length, (15 << 19) + 0x4_0000, 0x4000_0000, size];
    let covered: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).chain(body).collect();
    let mut all = 0xcafe_2580u32.to_le_bytes().to_vec();
    all.extend(crc32(&covered).to_le_bytes());
    all.extend(covered);
    Some(all)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    pub title: String,
    pub artist: String,
    pub cover: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Trouble {
    Offline,
    /// Asked too often.
    Busy,
    NoAnswer,
}

fn uuid() -> String {
    let mut b = [0u8; 16];
    let _ = SystemRandom::new().fill(&mut b);
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let hex: String = b.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// `Ok(None)` when Shazam knows no song like it. New random ids each time, and no place: nothing
/// ties one question to the next.
pub fn identify(samples: &[f32]) -> Result<Option<Heard>, Trouble> {
    static AGENT: OnceLock<ureq::Agent> = OnceLock::new();
    let Some(print) = fingerprint(samples) else { return Ok(None) };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
    let question = json!({
        "geolocation": { "altitude": 0, "latitude": 0, "longitude": 0 },
        "signature": {
            "samplems": samples.len() * 1000 / RATE,
            "timestamp": now,
            "uri": format!("data:audio/vnd.shazam.sig;base64,{}", base64::engine::general_purpose::STANDARD.encode(print)),
        },
        "timestamp": now,
        "timezone": "Etc/UTC",
    });
    let agent = AGENT.get_or_init(|| ureq::config::Config::builder().timeout_global(Some(Duration::from_secs(8))).build().into());
    let url = format!(
        "https://amp.shazam.com/discovery/v5/es/ES/android/-/tag/{}/{}?sync=true&webv3=true&sampling=true&connected=&shazamapiversion=v3&sharehub=true&video=v3",
        uuid().to_uppercase(),
        uuid()
    );
    let answer = agent
        .post(&url)
        .header("User-Agent", "Koda")
        .header("Content-Type", "application/json")
        .header("Content-Language", "es_ES")
        .send(question.to_string())
        .map_err(|e| match e {
            ureq::Error::StatusCode(429) => Trouble::Busy,
            ureq::Error::StatusCode(_) => Trouble::NoAnswer,
            _ => Trouble::Offline,
        })?
        .body_mut()
        .read_to_string()
        .map_err(|_| Trouble::Offline)?;
    Ok(read(&serde_json::from_str(&answer).map_err(|_| Trouble::NoAnswer)?))
}

fn read(answer: &Value) -> Option<Heard> {
    let track = &answer["track"];
    let text = |v: &Value| v.as_str().map(|s| s.chars().take(300).collect::<String>());
    Some(Heard {
        title: text(&track["title"])?,
        artist: text(&track["subtitle"]).unwrap_or_default(),
        cover: track["images"]["coverart"].as_str().filter(|url| url.starts_with("https://")).map(Into::into),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fingerprint_is_well_formed() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
        let tone: Vec<f32> = (0..3 * RATE)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                if (t * 4.0) as u32 % 2 == 0 { 0.5 * (std::f32::consts::TAU * 1000.0 * t).sin() } else { 0.0 }
            })
            .collect();
        let bands = points(&tone);
        assert!(!bands[1].is_empty());
        assert!(bands[1].iter().any(|p| (p.pitch as i32 - 128 * 64).abs() < 32), "1 kHz es la banda 128");
        let print = fingerprint(&tone).unwrap();
        let word = |at: usize| u32::from_le_bytes(print[at..at + 4].try_into().unwrap());
        assert_eq!(word(8) as usize, print.len() - 48);
        assert_eq!(word(52), word(8));
        assert_eq!(word(4), crc32(&print[8..]));
        assert!(fingerprint(&vec![0.0; RATE]).is_none());
        assert!(fingerprint(&[]).is_none());
    }

    #[test]
    fn reads_the_song_or_nothing() {
        let found = read(&json!({"track": {"title": "1901", "subtitle": "Phoenix", "images": {"coverart": "https://x/y.jpg"}}})).unwrap();
        assert_eq!((found.title.as_str(), found.artist.as_str(), found.cover.is_some()), ("1901", "Phoenix", true));
        assert!(read(&json!({"matches": [], "retryms": 6000})).is_none());
    }

    /// `KODA_HEAR`: a folder of raw 16 kHz mono f32 files. Prints what Shazam makes of each.
    #[test]
    #[ignore]
    fn names_real_songs() {
        for file in std::fs::read_dir(std::env::var("KODA_HEAR").unwrap()).unwrap().flatten() {
            let samples: Vec<f32> = std::fs::read(file.path()).unwrap().chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect();
            for seconds in [3, 5, 8, 12] {
                let begun = std::time::Instant::now();
                let answer = identify(&samples[..(seconds * RATE).min(samples.len())]);
                println!("{:?} {seconds}s: {:?} ({} ms)", file.file_name(), answer.as_ref().map(|a| a.as_ref().map(|h| format!("{} - {}", h.title, h.artist))), begun.elapsed().as_millis());
                if !matches!(answer, Ok(None)) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(500));
            }
        }
    }
}
