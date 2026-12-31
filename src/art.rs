//! Cover art: embedded picture first, then a cover image next to the file. Thumbnails are cached
//! on disk as PNG, so after the first run a library's covers load in a few milliseconds each.

use std::path::{Path, PathBuf};

use image::imageops::FilterType;
use lofty::file::TaggedFileExt;
use lofty::picture::PictureType;
use slint::{Rgba8Pixel, SharedPixelBuffer};

pub const SIZE: u32 = 200;

const FOLDER_COVERS: &[&str] = &["cover", "folder", "front", "album", "albumart", "albumartsmall"];

pub fn cache_root() -> PathBuf {
    crate::paths::cache().join("art")
}

fn cache_file(key: &str) -> PathBuf {
    // FNV-1a: stable across runs, unlike `DefaultHasher`.
    let hash = key.bytes().fold(0xcbf29ce484222325u64, |h, b| (h ^ b as u64).wrapping_mul(0x100000001b3));
    cache_root().join(format!("{hash:016x}.png"))
}

/// Leaves a picture that is already here as the one of `key`.
pub fn keep(key: &str, picture: &image::RgbaImage) {
    let _ = std::fs::create_dir_all(cache_root());
    let _ = image::imageops::resize(picture, SIZE, SIZE, image::imageops::FilterType::Triangle).save(cache_file(key));
}

/// The cached thumbnail file of `key`, once it has been made.
pub fn cached_file(key: &str) -> Option<PathBuf> {
    Some(cache_file(key)).filter(|path| path.is_file())
}

fn embedded(path: &Path) -> Option<Vec<u8>> {
    let file = lofty::read_from_path(path).ok()?;
    let pictures: Vec<_> = file.tags().iter().flat_map(|tag| tag.pictures()).collect();
    pictures
        .iter()
        .find(|p| p.pic_type() == PictureType::CoverFront)
        .or_else(|| pictures.first())
        .map(|p| p.data().to_vec())
}

fn beside(path: &Path) -> Option<Vec<u8>> {
    let dir = path.parent()?;
    std::fs::read_dir(dir).ok()?.filter_map(Result::ok).find_map(|entry| {
        let path = entry.path();
        let stem = path.file_stem()?.to_str()?.to_lowercase();
        let ext = path.extension()?.to_str()?.to_lowercase();
        (FOLDER_COVERS.iter().any(|c| stem.starts_with(c)) && matches!(ext.as_str(), "jpg" | "jpeg" | "png" | "webp"))
            .then(|| std::fs::read(&path).ok())
            .flatten()
    })
}

#[derive(Clone, Debug)]
pub enum ArtSource {
    Song(PathBuf),
    Url(String),
}

fn fetch(url: &str) -> Option<Vec<u8>> {
    ureq::get(url).call().ok()?.body_mut().read_to_vec().ok()
}

/// Square thumbnail, or `None` when there is no artwork anywhere.
pub fn load(key: &str, source: &ArtSource) -> Option<SharedPixelBuffer<Rgba8Pixel>> {
    let cached = cache_file(key);
    let rgba = match image::open(&cached) {
        Ok(img) => img.to_rgba8(),
        Err(_) => {
            let bytes = match source {
                ArtSource::Song(song) => embedded(song).or_else(|| beside(song))?,
                ArtSource::Url(url) => fetch(url)?,
            };
            // "w:" keys are featured cards: a wide 16:9 picture rather than a square thumbnail.
            let (width, height) = if key.starts_with("w:") { (640, 360) } else { (SIZE, SIZE) };
            let img = image::load_from_memory(&bytes).ok()?.resize_to_fill(width, height, FilterType::Triangle).to_rgba8();
            if let Some(dir) = cached.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = img.save(&cached);
            img
        }
    };
    Some(SharedPixelBuffer::clone_from_slice(rgba.as_raw(), rgba.width(), rgba.height()))
}

/// Big Picture artwork: the cover at full size (up to 1000 px) and a backdrop made from it.
pub struct LargeArt {
    pub cover: SharedPixelBuffer<Rgba8Pixel>,
    pub backdrop: SharedPixelBuffer<Rgba8Pixel>,
}

/// YouTube Music thumbnails carry their size in the URL (`=w120-h120-...`): ask for a big one.
fn large_url(url: &str) -> String {
    match url.rfind('=') {
        Some(at) if url.contains("googleusercontent.com") && url[at + 1..].starts_with('w') => {
            format!("{}=w1000-h1000-l90-rj", &url[..at])
        }
        _ => url.to_string(),
    }
}

/// Decodes the full-size cover (on a worker thread: big JPEGs take tens of milliseconds) and
/// makes the backdrop: shrunk to a few dozen pixels and blurred, so stretched across the screen
/// it is a soft wash of the cover's colours (the UI toolkit has no blur of its own).
pub fn load_large(source: &ArtSource) -> Option<LargeArt> {
    let bytes = match source {
        ArtSource::Song(song) => embedded(song).or_else(|| beside(song))?,
        ArtSource::Url(url) if !url.is_empty() => fetch(&large_url(url)).or_else(|| fetch(url))?,
        ArtSource::Url(_) => return None,
    };
    large_from_bytes(&bytes)
}

/// A song file's cover as a square JPEG of `side` px (the remote control sends it to the phone).
pub fn cover_jpeg(song: &Path, side: u32) -> Option<Vec<u8>> {
    let bytes = embedded(song).or_else(|| beside(song))?;
    let image = image::load_from_memory(&bytes).ok()?.resize_to_fill(side, side, FilterType::Lanczos3).to_rgb8();
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 85).encode_image(&image).ok()?;
    Some(out)
}

/// Big Picture artwork from encoded image bytes (see `load_large`).
pub fn large_from_bytes(bytes: &[u8]) -> Option<LargeArt> {
    let image = image::load_from_memory(bytes).ok()?;
    let side = image.width().min(image.height()).clamp(1, 1000);
    let cover = image.resize_to_fill(side, side, FilterType::Lanczos3).to_rgba8();
    let wash = image.resize_to_fill(40, 40, FilterType::Triangle);
    let wash = image::imageops::blur(&wash, 3.0);
    let backdrop = image::imageops::resize(&wash, 320, 320, FilterType::CatmullRom);
    let to_buffer = |img: &image::RgbaImage| SharedPixelBuffer::clone_from_slice(img.as_raw(), img.width(), img.height());
    Some(LargeArt { cover: to_buffer(&cover), backdrop: to_buffer(&backdrop) })
}

/// The most present vivid colour of a cover (RGBA bytes), tuned to read well as an accent on a
/// dark background. `None` for covers with no real colour (black and white, greys).
/// Up to three distinct colours of a cover, most present first, for the visualizer scenes: hues
/// at least 45° apart, each made bright enough to glow on black. Empty for a grey cover.
pub fn palette(rgba: &[u8]) -> Vec<[f32; 3]> {
    const BINS: usize = 24;
    let mut bins = [(0f32, 0f32, 0f32, 0f32); BINS];
    let mut samples = 0f32;
    for px in rgba.chunks_exact(4).step_by(3) {
        let (r, g, b) = (px[0] as f32 / 255.0, px[1] as f32 / 255.0, px[2] as f32 / 255.0);
        let max = r.max(g).max(b);
        let chroma = max - r.min(g).min(b);
        let saturation = if max > 0.0 { chroma / max } else { 0.0 };
        samples += 1.0;
        if saturation < 0.25 || max < 0.18 {
            continue;
        }
        let bin = ((hue_of(r, g, b, max, chroma) / 360.0 * BINS as f32) as usize).min(BINS - 1);
        let weight = saturation * max;
        let entry = &mut bins[bin];
        entry.0 += weight;
        entry.1 += r * weight;
        entry.2 += g * weight;
        entry.3 += b * weight;
    }
    let mut order: Vec<usize> = (0..BINS).filter(|&i| bins[i].0 > samples * 0.01).collect();
    order.sort_by(|&a, &b| bins[b].0.total_cmp(&bins[a].0));
    let mut chosen: Vec<usize> = Vec::new();
    for bin in order {
        let apart = chosen.iter().all(|&c| {
            let d = (bin as i32 - c as i32).rem_euclid(BINS as i32);
            d.min(BINS as i32 - d) >= 3
        });
        if apart {
            chosen.push(bin);
        }
        if chosen.len() == 3 {
            break;
        }
    }
    chosen
        .into_iter()
        .map(|bin| {
            let (w, r, g, b) = bins[bin];
            let (r, g, b) = (r / w, g / w, b / w);
            // Lift to a glowing brightness, keep the hue and most of the saturation.
            let max = r.max(g).max(b).max(1e-3);
            let lift = 0.95 / max;
            [(r * lift).min(1.0), (g * lift).min(1.0), (b * lift).min(1.0)]
        })
        .collect()
}

pub fn vibrant_color(rgba: &[u8]) -> Option<(u8, u8, u8)> {
    const BINS: usize = 24;
    let mut bins = [(0f32, 0f32, 0f32, 0f32); BINS];
    let mut samples = 0f32;
    for px in rgba.chunks_exact(4).step_by(3) {
        let (r, g, b) = (px[0] as f32 / 255.0, px[1] as f32 / 255.0, px[2] as f32 / 255.0);
        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let chroma = max - min;
        let saturation = if max > 0.0 { chroma / max } else { 0.0 };
        samples += 1.0;
        if saturation < 0.28 || max < 0.22 || max > 0.98 {
            continue;
        }
        let bin = ((hue_of(r, g, b, max, chroma) / 360.0 * BINS as f32) as usize).min(BINS - 1);
        let weight = saturation * max;
        let entry = &mut bins[bin];
        entry.0 += weight;
        entry.1 += r * weight;
        entry.2 += g * weight;
        entry.3 += b * weight;
    }
    let (weight, r, g, b) = bins.into_iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
    // A few coloured pixels on a grey cover are not its colour.
    if weight < samples * 0.03 {
        return None;
    }
    let (r, g, b) = (r / weight, g / weight, b / weight);

    // To HSL, clamped so the accent is never muddy or blinding on the dark background.
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = (max + min) / 2.0;
    let delta = max - min;
    let saturation = if delta == 0.0 { 0.0 } else { delta / (1.0 - (2.0 * lightness - 1.0).abs()) };
    let hue = hue_of(r, g, b, max, delta);
    let (s, l) = (saturation.clamp(0.5, 0.88), lightness.clamp(0.58, 0.72));
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r1, g1, b1) = match hue as u32 {
        0..=59 => (c, x, 0.0),
        60..=119 => (x, c, 0.0),
        120..=179 => (0.0, c, x),
        180..=239 => (0.0, x, c),
        240..=299 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to_byte = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    Some((to_byte(r1), to_byte(g1), to_byte(b1)))
}

fn hue_of(r: f32, g: f32, b: f32, max: f32, chroma: f32) -> f32 {
    if chroma == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / chroma).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / chroma + 2.0)
    } else {
        60.0 * ((r - g) / chroma + 4.0)
    }
}

/// Any accent made readable on the dark UI: lightness kept between 0.55 and 0.78, so a very
/// dark pick (or #000000) still shows. Greys stay grey.
pub fn readable((r, g, b): (u8, u8, u8)) -> (u8, u8, u8) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let lightness = (max + min) / 2.0;
    let delta = max - min;
    let saturation = if delta == 0.0 { 0.0 } else { delta / (1.0 - (2.0 * lightness - 1.0).abs()) };
    let hue = hue_of(r, g, b, max, delta);
    let l = lightness.clamp(0.55, 0.78);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * saturation;
    let x = c * (1.0 - ((hue / 60.0).rem_euclid(2.0) - 1.0).abs());
    let m = l - c / 2.0;
    let (r1, g1, b1) = match hue as u32 {
        0..=59 => (c, x, 0.0),
        60..=119 => (x, c, 0.0),
        120..=179 => (0.0, c, x),
        180..=239 => (0.0, x, c),
        240..=299 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let to_byte = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (to_byte(r1), to_byte(g1), to_byte(b1))
}

#[cfg(test)]
mod cover_jpeg_tests {
    #[test]
    fn a_folder_cover_becomes_a_square_jpeg() {
        let dir = std::env::temp_dir().join(format!("koda-cover-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        image::RgbImage::from_pixel(900, 600, image::Rgb([200, 40, 40])).save(dir.join("cover.png")).unwrap();
        let song = dir.join("song.mp3");
        std::fs::write(&song, b"not really audio").unwrap();
        let jpeg = super::cover_jpeg(&song, 640).expect("cover found");
        let img = image::load_from_memory(&jpeg).unwrap();
        assert_eq!((img.width(), img.height()), (640, 640));
        assert!(jpeg.len() < 200_000, "small enough for the remote control: {}", jpeg.len());
        assert!(super::cover_jpeg(&dir.join("missing.mp3"), 640).is_some(), "the folder cover counts");
        std::fs::remove_dir_all(&dir).ok();
        let lonely = std::env::temp_dir().join(format!("koda-cover-none-{}", std::process::id()));
        std::fs::create_dir_all(&lonely).unwrap();
        assert!(super::cover_jpeg(&lonely.join("song.mp3"), 640).is_none());
        std::fs::remove_dir_all(&lonely).ok();
    }
}

#[cfg(test)]
mod palette_tests {
    use super::palette;

    #[test]
    fn a_cover_gives_its_main_hues() {
        // Half red, a quarter blue, a quarter grey.
        let mut rgba = Vec::new();
        for i in 0..400 {
            let px = if i < 200 { [200, 30, 30, 255] } else if i < 300 { [30, 40, 200, 255] } else { [120, 120, 120, 255] };
            rgba.extend_from_slice(&px);
        }
        let colours = palette(&rgba);
        assert_eq!(colours.len(), 2, "red and blue; grey is not a colour");
        assert!(colours[0][0] > 0.9 && colours[0][2] < 0.3, "red first: {:?}", colours[0]);
        assert!(colours[1][2] > 0.9, "then blue: {:?}", colours[1]);
        assert!(palette(&[128; 400]).is_empty(), "a grey cover has none");
    }
}

#[cfg(test)]
mod tests {
    use super::{readable, vibrant_color};

    #[test]
    fn black_and_dark_picks_become_visible() {
        let (r, g, b) = readable((0, 0, 0));
        assert!(r >= 130 && r == g && g == b, "black becomes a visible grey");
        let (r, _, _) = readable((0x4c, 0x4a, 0x48));
        assert!(r >= 130, "dark Windows grey is lifted");
        assert_eq!(readable((0x2d, 0xd4, 0xbf)).1 > 150, true, "already readable colours stay bright");
    }

    fn solid(r: u8, g: u8, b: u8) -> Vec<u8> {
        std::iter::repeat([r, g, b, 255]).take(400).flatten().collect()
    }

    #[test]
    fn picks_the_cover_colour_and_skips_greys() {
        let (r, g, b) = vibrant_color(&solid(200, 30, 40)).expect("red cover");
        assert!(r > g && r > b, "a red cover gives a red accent");
        assert!(vibrant_color(&solid(128, 128, 128)).is_none(), "grey has no accent");
        assert!(vibrant_color(&solid(10, 10, 10)).is_none(), "black has no accent");
    }

    #[test]
    fn dark_covers_are_lifted_to_a_readable_accent() {
        let (r, g, b) = vibrant_color(&solid(20, 30, 90)).expect("navy cover");
        let lightness = (r.max(g).max(b) as f32 + r.min(g).min(b) as f32) / 2.0 / 255.0;
        assert!(lightness >= 0.57, "lifted for a dark background");
    }
}
