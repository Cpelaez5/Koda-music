//! What people in a room show each other besides the queue: their picture and their reactions.
//! Everything received was written by someone else, so only a small JPEG and a number from a short
//! list get through.

use std::io::Cursor;
use std::path::{Path, PathBuf};

use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine as _;
use image::codecs::jpeg::JpegEncoder;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbaImage};
use serde::{Deserialize, Serialize};

/// How many reactions there are (`ui/icons/react`).
pub const KINDS: u8 = 6;
/// The picture kept on this device, and the one the others get.
const KEPT: u32 = 512;
const SENT: u32 = 96;
const MAX_SENT: usize = 24 * 1024;

/// Said to everyone in the room, not only to whoever leads. Older versions ignore it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Say {
    /// A small JPEG in base64; empty when the picture was taken away.
    Face(String),
    /// Which one, and the second of the song it was for.
    React { kind: u8, at: f64 },
}

impl Say {
    pub fn received(text: &[u8]) -> Option<Self> {
        match serde_json::from_slice(text).ok()? {
            Self::React { kind, at } if kind >= KINDS || !at.is_finite() || at < 0.0 => None,
            Self::Face(face) if face.len() > MAX_SENT * 4 / 3 + 4 => None,
            other => Some(other),
        }
    }
}

pub fn own_file() -> PathBuf {
    crate::paths::config().join("profile.jpg")
}

/// Leaves the chosen picture square, small, upright and without its hidden data (place, date,
/// camera): only its pixels are kept.
pub fn keep(chosen: &Path, to: &Path) -> Result<(), String> {
    let unreadable = |_| "No se pudo leer esa imagen. Prueba con una JPG o PNG".to_string();
    let mut reader = ImageReader::open(chosen).map_err(|e| e.to_string())?.with_guessed_format().map_err(|e| e.to_string())?;
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height) = (Some(12_000), Some(12_000));
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(unreadable)?;
    let turn = decoder.orientation().ok();
    let mut picture = DynamicImage::from_decoder(decoder).map_err(unreadable)?;
    if let Some(turn) = turn {
        picture.apply_orientation(turn);
    }
    let side = picture.width().min(picture.height());
    let square = picture.crop_imm((picture.width() - side) / 2, (picture.height() - side) / 2, side, side);
    let bytes = jpeg(&small(&square, KEPT.min(side)), 88)?;
    std::fs::write(to, bytes).map_err(|e| e.to_string())
}

fn small(picture: &DynamicImage, side: u32) -> DynamicImage {
    picture.resize_exact(side, side, image::imageops::FilterType::Triangle)
}

fn jpeg(picture: &DynamicImage, quality: u8) -> Result<Vec<u8>, String> {
    // What was transparent goes over a plain grey instead of black.
    let mut flat = RgbaImage::from_pixel(picture.width(), picture.height(), image::Rgba([38, 38, 44, 255]));
    image::imageops::overlay(&mut flat, &picture.to_rgba8(), 0, 0);
    let mut out = Vec::new();
    DynamicImage::ImageRgba8(flat).to_rgb8().write_with_encoder(JpegEncoder::new_with_quality(&mut out, quality)).map_err(|e| e.to_string())?;
    Ok(out)
}

/// This person's picture as the others get it (empty: none).
pub fn own_face(file: &Path) -> String {
    let read = || -> Option<String> {
        let picture = image::open(file).ok()?;
        let bytes = jpeg(&small(&picture, SENT), 80).ok()?;
        (bytes.len() <= MAX_SENT).then(|| B64.encode(bytes))
    };
    read().unwrap_or_default()
}

/// A picture that arrived. Never opened as anything but a small JPEG.
pub fn read_face(face: &str) -> Option<RgbaImage> {
    let bytes = B64.decode(face).ok().filter(|b| b.len() <= MAX_SENT)?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), ImageFormat::Jpeg);
    let mut limits = Limits::default();
    (limits.max_image_width, limits.max_image_height, limits.max_alloc) = (Some(256), Some(256), Some(1 << 20));
    reader.limits(limits);
    Some(reader.decode().ok()?.to_rgba8())
}

/// How many reactions one person may still send: a burst of six, then three a second.
#[derive(Clone, Copy, Debug)]
pub struct Pace {
    left: f64,
    at: f64,
}

impl Default for Pace {
    fn default() -> Self {
        Self { left: 6.0, at: 0.0 }
    }
}

impl Pace {
    pub fn may(&mut self, now: f64) -> bool {
        self.left = (self.left + (now - self.at).max(0.0) * 3.0).min(6.0);
        self.at = now;
        let may = self.left >= 1.0;
        if may {
            self.left -= 1.0;
        }
        may
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_known_reactions_get_through() {
        let say = Say::React { kind: 2, at: 31.5 };
        assert_eq!(Say::received(&serde_json::to_vec(&say).unwrap()), Some(say));
        assert_eq!(Say::received(br#"{"React":{"kind":6,"at":1.0}}"#), None);
        assert_eq!(Say::received(br#"{"React":{"kind":1,"at":-1.0}}"#), None);
        assert_eq!(Say::received(br#"{"Name":"x"}"#), None);
        let huge = serde_json::to_vec(&Say::Face("A".repeat(40_000))).unwrap();
        assert_eq!(Say::received(&huge), None);
    }

    #[test]
    fn a_picture_ends_square_small_and_readable_by_the_others() {
        let dir = std::env::temp_dir().join(format!("koda-face-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let (chosen, kept) = (dir.join("in.png"), dir.join("out.jpg"));
        RgbaImage::from_fn(900, 600, |x, _| image::Rgba([(x % 256) as u8, 90, 200, 255])).save(&chosen).unwrap();
        keep(&chosen, &kept).unwrap();
        let own = image::open(&kept).unwrap();
        assert_eq!((own.width(), own.height()), (512, 512));
        let face = own_face(&kept);
        assert!(!face.is_empty());
        assert!(Say::received(&serde_json::to_vec(&Say::Face(face.clone())).unwrap()).is_some());
        assert_eq!(read_face(&face).unwrap().dimensions(), (96, 96));
        std::fs::write(&chosen, b"not a picture").unwrap();
        assert!(keep(&chosen, &kept).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn what_is_not_a_small_jpeg_is_not_opened() {
        let mut png = Vec::new();
        RgbaImage::new(8, 8).write_to(&mut Cursor::new(&mut png), ImageFormat::Png).unwrap();
        assert!(read_face(&B64.encode(png)).is_none());
        let large = jpeg(&DynamicImage::new_rgb8(600, 600), 40).unwrap();
        assert!(read_face(&B64.encode(large)).is_none());
        assert!(read_face("%%%").is_none());
        assert!(own_face(Path::new("/nowhere/profile.jpg")).is_empty());
    }

    #[test]
    fn a_burst_and_then_three_a_second() {
        let mut pace = Pace::default();
        assert_eq!((0..20).filter(|_| pace.may(100.0)).count(), 6);
        assert_eq!((0..20).filter(|_| pace.may(101.0)).count(), 3);
    }
}
