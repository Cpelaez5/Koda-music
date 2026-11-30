//! Koda's logo: a rounded tile in the accent colour (lighter at the top left, deeper at the bottom
//! right) with a white "K-note", a music note whose stem and flag are the letter K. Drawn in code,
//! so the window and tray icons can follow the accent, cover colour included. The same shapes are
//! in ui/icons/koda.svg and koda-glyph.svg (256-unit grid).

use slint::{Rgba8Pixel, SharedPixelBuffer};

const GRID: f32 = 256.0;
const TILE_RADIUS: f32 = 58.0;
/// Stem: a capsule from (113, 71) to (113, 163), radius 13.
const STEM: ((f32, f32), (f32, f32)) = ((113.0, 71.0), (113.0, 163.0));
/// Note head: centre, radii, rotation in degrees.
const HEAD: (f32, f32, f32, f32, f32) = (84.0, 178.0, 34.0, 26.0, -24.0);
/// The K's arms; the upper one is also the note's flag.
const ARMS: [((f32, f32), (f32, f32)); 2] = [((122.0, 136.0), (184.0, 70.0)), ((134.0, 126.0), (188.0, 188.0))];
const STROKE: f32 = 13.0;

/// The tile's two gradient stops for an accent colour.
pub fn tile_colors((r, g, b): (u8, u8, u8)) -> ((u8, u8, u8), (u8, u8, u8)) {
    let (h, s, l) = to_hsl(r, g, b);
    let top = from_hsl((h - 0.03).rem_euclid(1.0), (s * 1.05).min(1.0), (l + 0.14).min(0.72));
    let bottom = from_hsl(h, (s * 1.1).min(1.0), (l - 0.14).max(0.22));
    (top, bottom)
}

/// The logo as an RGBA image of `size` × `size` pixels.
pub fn icon(accent: (u8, u8, u8), size: u32) -> SharedPixelBuffer<Rgba8Pixel> {
    let (top, bottom) = tile_colors(accent);
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(size, size);
    let unit = GRID / size as f32; // grid units per pixel
    for (i, pixel) in buffer.make_mut_slice().iter_mut().enumerate() {
        let (px, py) = ((i as u32 % size) as f32 + 0.5, (i as u32 / size) as f32 + 0.5);
        let p = (px * unit, py * unit);
        // Signed distances in grid units, turned into pixel coverage (analytic anti-aliasing).
        let coverage = |distance: f32| (0.5 - distance / unit).clamp(0.0, 1.0);
        let tile = coverage(rounded_square(p));
        let glyph = coverage(glyph(p));
        let t = ((px + py) / (2.0 * size as f32)).clamp(0.0, 1.0);
        let mix = |a: u8, b: u8| a as f32 + (b as f32 - a as f32) * t;
        let base = [mix(top.0, bottom.0), mix(top.1, bottom.1), mix(top.2, bottom.2)];
        let [r, g, b] = base.map(|c| (c + (255.0 - c) * glyph).round() as u8);
        *pixel = Rgba8Pixel { r, g, b, a: (tile * 255.0).round() as u8 };
    }
    buffer
}

fn rounded_square((x, y): (f32, f32)) -> f32 {
    let half = GRID / 2.0 - TILE_RADIUS;
    let (qx, qy) = ((x - GRID / 2.0).abs() - half, (y - GRID / 2.0).abs() - half);
    let outside = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
    outside + qx.max(qy).min(0.0) - TILE_RADIUS
}

fn glyph(p: (f32, f32)) -> f32 {
    let stem = capsule(p, STEM.0, STEM.1, STROKE);
    let arms = ARMS.iter().map(|&(a, b)| capsule(p, a, b, STROKE)).fold(f32::MAX, f32::min);
    stem.min(arms).min(ellipse(p))
}

fn capsule((x, y): (f32, f32), (ax, ay): (f32, f32), (bx, by): (f32, f32), radius: f32) -> f32 {
    let (pax, pay, bax, bay) = (x - ax, y - ay, bx - ax, by - ay);
    let h = ((pax * bax + pay * bay) / (bax * bax + bay * bay)).clamp(0.0, 1.0);
    ((pax - bax * h).powi(2) + (pay - bay * h).powi(2)).sqrt() - radius
}

/// Approximate signed distance to the rotated note head (exact enough for anti-aliasing).
fn ellipse((x, y): (f32, f32)) -> f32 {
    let (cx, cy, rx, ry, degrees) = HEAD;
    let (sin, cos) = (-degrees).to_radians().sin_cos();
    let (dx, dy) = (x - cx, y - cy);
    let (u, v) = (dx * cos - dy * sin, dx * sin + dy * cos);
    let k = ((u / rx).powi(2) + (v / ry).powi(2)).sqrt();
    let gradient = ((u / (rx * rx)).powi(2) + (v / (ry * ry)).powi(2)).sqrt();
    if gradient == 0.0 { -rx.min(ry) } else { k * (k - 1.0) / gradient }
}

fn to_hsl(r: u8, g: u8, b: u8) -> (f32, f32, f32) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let l = (max + min) / 2.0;
    if max == min {
        return (0.0, 0.0, l);
    }
    let d = max - min;
    let s = if l > 0.5 { d / (2.0 - max - min) } else { d / (max + min) };
    let h = if max == r {
        (g - b) / d + if g < b { 6.0 } else { 0.0 }
    } else if max == g {
        (b - r) / d + 2.0
    } else {
        (r - g) / d + 4.0
    } / 6.0;
    (h, s, l)
}

fn from_hsl(h: f32, s: f32, l: f32) -> (u8, u8, u8) {
    let channel = |n: f32| {
        let k = (n + h * 12.0) % 12.0;
        let a = s * l.min(1.0 - l);
        ((l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)) * 255.0).round() as u8
    };
    (channel(0.0), channel(8.0), channel(4.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsl_round_trip() {
        for rgb in [(0x2d, 0xd4, 0xbf), (0xe7, 0x48, 0x56), (0xff, 0xb9, 0x00), (10, 10, 10)] {
            let (h, s, l) = to_hsl(rgb.0, rgb.1, rgb.2);
            let back = from_hsl(h, s, l);
            assert!((back.0 as i32 - rgb.0 as i32).abs() <= 1 && (back.1 as i32 - rgb.1 as i32).abs() <= 1 && (back.2 as i32 - rgb.2 as i32).abs() <= 1, "{rgb:?} -> {back:?}");
        }
    }

    #[test]
    fn icon_has_a_transparent_corner_and_a_white_stem() {
        let icon = icon((0x2d, 0xd4, 0xbf), 64);
        let pixels = icon.as_slice();
        assert_eq!(pixels[0].a, 0, "rounded corner is transparent");
        let stem = pixels[(32 * 64 + 28) as usize]; // (113/4, 128/4)
        assert!(stem.r > 240 && stem.g > 240 && stem.b > 240 && stem.a == 255, "{stem:?}");
    }
}
