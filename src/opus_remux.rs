//! WebM (Matroska) Opus → Ogg Opus, without re-encoding: the packets are copied as they are.
//!
//! YouTube serves Opus inside WebM. Android's MediaStore files `.webm` as video and refuses it in
//! the music collection, and tag editors can't write covers into it either; Ogg Opus (`.opus`)
//! is what music apps expect. On Windows ffmpeg does this copy; on Android there is no ffmpeg,
//! so this small remuxer does it (RFC 7845 for the Ogg side).

use std::path::Path;

const ID_SEGMENT: u32 = 0x1853_8067;
const ID_CLUSTER: u32 = 0x1F43_B675;
const ID_TRACKS: u32 = 0x1654_AE6B;
const ID_TRACK_ENTRY: u32 = 0xAE;
const ID_TRACK_NUMBER: u32 = 0xD7;
const ID_CODEC_ID: u32 = 0x86;
const ID_CODEC_PRIVATE: u32 = 0x63A2;
const ID_CODEC_DELAY: u32 = 0x56AA;
const ID_SIMPLE_BLOCK: u32 = 0xA3;
const ID_BLOCK_GROUP: u32 = 0xA0;
const ID_BLOCK: u32 = 0xA1;
const ID_DISCARD_PADDING: u32 = 0x75A2;

/// Remuxes the WebM file at `src` into an Ogg Opus file at `dst`.
pub fn remux_file(src: &Path, dst: &Path) -> Result<(), String> {
    let input = std::fs::read(src).map_err(|e| e.to_string())?;
    let output = webm_to_ogg(&input)?;
    std::fs::write(dst, output).map_err(|e| e.to_string())
}

pub fn webm_to_ogg(input: &[u8]) -> Result<Vec<u8>, String> {
    let parsed = parse_webm(input)?;
    if parsed.packets.is_empty() {
        return Err("El archivo WebM no tiene audio Opus".into());
    }
    let head = match parsed.opus_head {
        Some(head) if head.len() >= 19 && head.starts_with(b"OpusHead") => head,
        _ => default_opus_head(parsed.codec_delay_ns),
    };
    let end_trim = (parsed.discard_ns.max(0) as u64) * 48_000 / 1_000_000_000;
    Ok(write_ogg(&head, &parsed.packets, end_trim))
}

// ---------------------------------------------------------------------------------------------
// WebM side
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
struct Parsed {
    opus_track: Option<u64>,
    opus_head: Option<Vec<u8>>,
    codec_delay_ns: u64,
    packets: Vec<Vec<u8>>,
    /// Silence the encoder padded the last packet with (Matroska `DiscardPadding`), in ns.
    discard_ns: i64,
}

/// An element ID keeps its length marker; returns (id, bytes used).
fn read_id(data: &[u8], pos: usize) -> Option<(u32, usize)> {
    let first = *data.get(pos)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 4 || pos + len > data.len() {
        return None;
    }
    let id = data[pos..pos + len].iter().fold(0u32, |acc, &b| (acc << 8) | b as u32);
    Some((id, len))
}

/// A size or number: the length marker is removed. `None` value = "unknown size" (all ones).
fn read_vint(data: &[u8], pos: usize) -> Option<(Option<u64>, usize)> {
    let first = *data.get(pos)?;
    let len = first.leading_zeros() as usize + 1;
    if len > 8 || pos + len > data.len() {
        return None;
    }
    let mut value = (first as u64) & (0xFF >> len);
    let mut all_ones = value == (0xFF >> len) as u64;
    for &b in &data[pos + 1..pos + len] {
        value = (value << 8) | b as u64;
        all_ones &= b == 0xFF;
    }
    Some((if all_ones { None } else { Some(value) }, len))
}

fn read_uint(bytes: &[u8]) -> u64 {
    bytes.iter().take(8).fold(0u64, |acc, &b| (acc << 8) | b as u64)
}

fn parse_webm(data: &[u8]) -> Result<Parsed, String> {
    let mut parsed = Parsed::default();
    walk(data, 0, data.len(), &mut parsed)?;
    Ok(parsed)
}

/// Walks the elements in `start..end`. Masters that matter are entered; a master of unknown
/// size (live-style files) is entered "flat": its children simply follow in this same loop.
fn walk(data: &[u8], start: usize, end: usize, parsed: &mut Parsed) -> Result<(), String> {
    let mut pos = start;
    while pos < end {
        let Some((id, id_len)) = read_id(data, pos) else { break };
        let Some((size, size_len)) = read_vint(data, pos + id_len) else { break };
        let body = pos + id_len + size_len;
        let body_end = match size {
            Some(size) => body.saturating_add(size as usize).min(end),
            None => end,
        };
        match id {
            ID_SEGMENT | ID_CLUSTER | ID_BLOCK_GROUP => {
                if size.is_none() {
                    pos = body;
                    continue;
                }
                walk(data, body, body_end, parsed)?;
            }
            ID_TRACKS => walk_tracks(data, body, body_end, parsed),
            ID_SIMPLE_BLOCK | ID_BLOCK => read_block(&data[body..body_end], parsed)?,
            ID_DISCARD_PADDING => {
                let bytes = &data[body..body_end];
                // Signed big-endian integer of 1–8 bytes.
                let value = bytes.iter().fold(if bytes.first().is_some_and(|b| b & 0x80 != 0) { -1i64 } else { 0 }, |acc, &b| (acc << 8) | b as i64);
                parsed.discard_ns = parsed.discard_ns.saturating_add(value.max(0));
            }
            _ => {}
        }
        if size.is_none() {
            break;
        }
        pos = body_end;
    }
    Ok(())
}

fn walk_tracks(data: &[u8], start: usize, end: usize, parsed: &mut Parsed) {
    let mut pos = start;
    while pos < end {
        let Some((id, id_len)) = read_id(data, pos) else { return };
        let Some((Some(size), size_len)) = read_vint(data, pos + id_len) else { return };
        let body = pos + id_len + size_len;
        let body_end = body.saturating_add(size as usize).min(end);
        if id == ID_TRACK_ENTRY {
            let (mut number, mut codec, mut private, mut delay) = (None, String::new(), None, 0u64);
            let mut p = body;
            while p < body_end {
                let Some((cid, cid_len)) = read_id(data, p) else { break };
                let Some((Some(csize), csize_len)) = read_vint(data, p + cid_len) else { break };
                let cbody = p + cid_len + csize_len;
                let cend = cbody.saturating_add(csize as usize).min(body_end);
                let bytes = &data[cbody..cend];
                match cid {
                    ID_TRACK_NUMBER => number = Some(read_uint(bytes)),
                    ID_CODEC_ID => codec = String::from_utf8_lossy(bytes).trim_end_matches('\0').to_string(),
                    ID_CODEC_PRIVATE => private = Some(bytes.to_vec()),
                    ID_CODEC_DELAY => delay = read_uint(bytes),
                    _ => {}
                }
                p = cend;
            }
            if codec == "A_OPUS" && parsed.opus_track.is_none() {
                parsed.opus_track = number;
                parsed.opus_head = private;
                parsed.codec_delay_ns = delay;
            }
        }
        pos = body_end;
    }
}

/// A (Simple)Block: track number, 16-bit timecode, flags, then one or more laced frames.
fn read_block(block: &[u8], parsed: &mut Parsed) -> Result<(), String> {
    let Some((Some(track), track_len)) = read_vint(block, 0) else { return Ok(()) };
    if parsed.opus_track != Some(track) || block.len() < track_len + 3 {
        return Ok(());
    }
    let flags = block[track_len + 2];
    let frames = &block[track_len + 3..];
    match (flags >> 1) & 0x3 {
        0 => parsed.packets.push(frames.to_vec()),
        lacing => {
            let count = *frames.first().ok_or("Bloque vacío")? as usize + 1;
            let mut sizes = Vec::with_capacity(count);
            let mut pos = 1;
            match lacing {
                // Xiph: each size as a run of 255s plus a final byte.
                1 => {
                    for _ in 0..count - 1 {
                        let mut size = 0usize;
                        loop {
                            let b = *frames.get(pos).ok_or("Lacing Xiph incompleto")?;
                            pos += 1;
                            size += b as usize;
                            if b != 255 {
                                break;
                            }
                        }
                        sizes.push(size);
                    }
                }
                // Fixed: every frame the same size.
                2 => {
                    let each = (frames.len() - 1) / count;
                    sizes = vec![each; count - 1];
                }
                // EBML: first size, then signed differences.
                _ => {
                    let (first, len) = read_vint(frames, pos).ok_or("Lacing EBML incompleto")?;
                    let mut size = first.ok_or("Lacing EBML inválido")? as i64;
                    pos += len;
                    sizes.push(size as usize);
                    for _ in 1..count - 1 {
                        let (raw, len) = read_vint(frames, pos).ok_or("Lacing EBML incompleto")?;
                        let raw = raw.ok_or("Lacing EBML inválido")? as i64;
                        let bias = (1i64 << (7 * len - 1)) - 1;
                        size += raw - bias;
                        pos += len;
                        sizes.push(size.max(0) as usize);
                    }
                }
            }
            for size in sizes {
                let packet = frames.get(pos..pos + size).ok_or("Frame fuera del bloque")?;
                parsed.packets.push(packet.to_vec());
                pos += size;
            }
            parsed.packets.push(frames.get(pos..).unwrap_or_default().to_vec());
        }
    }
    Ok(())
}

/// Stereo, 48 kHz, pre-skip from the track's CodecDelay (VLC and browsers default to 312).
fn default_opus_head(codec_delay_ns: u64) -> Vec<u8> {
    let pre_skip = if codec_delay_ns > 0 { (codec_delay_ns * 48_000 / 1_000_000_000) as u16 } else { 312 };
    let mut head = b"OpusHead".to_vec();
    head.push(1);
    head.push(2);
    head.extend_from_slice(&pre_skip.to_le_bytes());
    head.extend_from_slice(&48_000u32.to_le_bytes());
    head.extend_from_slice(&0i16.to_le_bytes());
    head.push(0);
    head
}

// ---------------------------------------------------------------------------------------------
// Ogg side
// ---------------------------------------------------------------------------------------------

/// Samples (at 48 kHz) one Opus packet decodes to, from its TOC byte (RFC 6716 §3.1).
fn packet_samples(packet: &[u8]) -> u64 {
    let Some(&toc) = packet.first() else { return 0 };
    let config = toc >> 3;
    // Frame length in units of 2.5 ms (120 samples at 48 kHz).
    let units: u64 = match config {
        0..=11 => [4, 8, 16, 24][(config % 4) as usize],
        12..=15 => [4, 8][(config % 2) as usize],
        _ => [1, 2, 4, 8][(config % 4) as usize],
    };
    let frames = match toc & 0x3 {
        0 => 1,
        1 | 2 => 2,
        _ => packet.get(1).map_or(0, |b| (b & 0x3F) as u64),
    };
    units * 120 * frames
}

fn crc_table() -> [u32; 256] {
    let mut table = [0u32; 256];
    for (i, slot) in table.iter_mut().enumerate() {
        let mut r = (i as u32) << 24;
        for _ in 0..8 {
            r = if r & 0x8000_0000 != 0 { (r << 1) ^ 0x04C1_1DB7 } else { r << 1 };
        }
        *slot = r;
    }
    table
}

struct OggWriter {
    out: Vec<u8>,
    serial: u32,
    sequence: u32,
    crc: [u32; 256],
}

impl OggWriter {
    fn page(&mut self, packets: &[&[u8]], granule: u64, header_type: u8) {
        let mut lacing = Vec::new();
        for packet in packets {
            lacing.extend(std::iter::repeat_n(255u8, packet.len() / 255));
            lacing.push((packet.len() % 255) as u8);
        }
        let start = self.out.len();
        self.out.extend_from_slice(b"OggS");
        self.out.push(0);
        self.out.push(header_type);
        self.out.extend_from_slice(&granule.to_le_bytes());
        self.out.extend_from_slice(&self.serial.to_le_bytes());
        self.out.extend_from_slice(&self.sequence.to_le_bytes());
        self.out.extend_from_slice(&[0; 4]);
        self.out.push(lacing.len() as u8);
        self.out.extend_from_slice(&lacing);
        for packet in packets {
            self.out.extend_from_slice(packet);
        }
        let crc = self.out[start..].iter().fold(0u32, |crc, &b| (crc << 8) ^ self.crc[((crc >> 24) as u8 ^ b) as usize]);
        self.out[start + 22..start + 26].copy_from_slice(&crc.to_le_bytes());
        self.sequence += 1;
    }
}

fn lacing_len(packet: &[u8]) -> usize {
    packet.len() / 255 + 1
}

/// `end_trim`: samples to drop from the end, said the Ogg way (a smaller final granule).
fn write_ogg(head: &[u8], packets: &[Vec<u8>], end_trim: u64) -> Vec<u8> {
    // Any fixed serial works for a single-stream file; derive one from the content.
    let serial = packets.iter().take(8).flatten().fold(0x4B6F_6461u32, |acc, &b| acc.rotate_left(5) ^ b as u32);
    let mut ogg = OggWriter { out: Vec::with_capacity(packets.iter().map(Vec::len).sum::<usize>() + 4096), serial, sequence: 0, crc: crc_table() };

    ogg.page(&[head], 0, 0x02);
    let vendor = b"Koda";
    let mut tags = b"OpusTags".to_vec();
    tags.extend_from_slice(&(vendor.len() as u32).to_le_bytes());
    tags.extend_from_slice(vendor);
    tags.extend_from_slice(&0u32.to_le_bytes());
    ogg.page(&[&tags], 0, 0x00);

    let mut granule = 0u64;
    let mut page: Vec<&[u8]> = Vec::new();
    let mut segments = 0usize;
    for (index, packet) in packets.iter().enumerate() {
        // Each page holds at most 255 lacing values; packets never span pages here (an Opus
        // packet is far below 255 × 255 bytes).
        if segments + lacing_len(packet) > 255 {
            ogg.page(&page, granule, 0x00);
            page.clear();
            segments = 0;
        }
        page.push(packet);
        segments += lacing_len(packet);
        granule += packet_samples(packet);
        if index + 1 == packets.len() {
            ogg.page(&page, granule.saturating_sub(end_trim), 0x04);
        }
    }
    ogg.out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn element(id: &[u8], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        // 8-byte size, the form muxers often use.
        out.push(0x01);
        out.extend_from_slice(&(body.len() as u64).to_be_bytes()[1..]);
        out.extend_from_slice(body);
        out
    }

    fn simple_block(track: u8, payload: &[u8]) -> Vec<u8> {
        let mut body = vec![0x80 | track, 0, 0, 0x80];
        body.extend_from_slice(payload);
        element(&[0xA3], &body)
    }

    /// A tiny WebM: EBML header, a Segment with an Opus track and two clusters (the second
    /// of unknown size, like a live recording).
    fn sample_webm() -> (Vec<u8>, Vec<Vec<u8>>) {
        let head = default_opus_head(6_500_000);
        let mut entry = element(&[0xD7], &[1]);
        entry.extend(element(&[0x86], b"A_OPUS"));
        entry.extend(element(&[0x63, 0xA2], &head));
        let tracks = element(&[0x16, 0x54, 0xAE, 0x6B], &element(&[0xAE], &entry));
        // 20 ms CELT stereo packets (config 31, code 0): 960 samples each.
        let packets: Vec<Vec<u8>> = (0..300u32).map(|i| { let mut p = vec![0xFC]; p.extend(std::iter::repeat_n((i % 251) as u8, 40 + (i as usize % 300))); p }).collect();
        let mut cluster1 = element(&[0xE7], &[0]);
        for p in &packets[..150] {
            cluster1.extend(simple_block(1, p));
        }
        let mut segment = tracks;
        segment.extend(element(&[0x1F, 0x43, 0xB6, 0x75], &cluster1));
        // Unknown-size cluster.
        segment.extend_from_slice(&[0x1F, 0x43, 0xB6, 0x75, 0xFF]);
        segment.extend(element(&[0xE7], &[1]));
        for p in &packets[150..] {
            segment.extend(simple_block(1, p));
        }
        let mut file = element(&[0x1A, 0x45, 0xDF, 0xA3], &element(&[0x42, 0x82], b"webm"));
        file.extend(element(&[0x18, 0x53, 0x80, 0x67], &segment));
        (file, packets)
    }

    /// Reads an Ogg stream back: checks every CRC and returns the packets and last granule.
    fn read_ogg(data: &[u8]) -> (Vec<Vec<u8>>, u64) {
        let table = crc_table();
        let (mut pos, mut packets, mut granule, mut current) = (0, Vec::new(), 0, Vec::new());
        while pos < data.len() {
            assert_eq!(&data[pos..pos + 4], b"OggS");
            let count = data[pos + 26] as usize;
            let lacing = &data[pos + 27..pos + 27 + count];
            let len: usize = lacing.iter().map(|&l| l as usize).sum();
            let page_end = pos + 27 + count + len;
            let mut copy = data[pos..page_end].to_vec();
            copy[22..26].fill(0);
            let crc = copy.iter().fold(0u32, |crc, &b| (crc << 8) ^ table[((crc >> 24) as u8 ^ b) as usize]);
            assert_eq!(crc.to_le_bytes(), data[pos + 22..pos + 26], "page CRC");
            granule = u64::from_le_bytes(data[pos + 6..pos + 14].try_into().unwrap());
            let mut body = pos + 27 + count;
            for &l in lacing {
                current.extend_from_slice(&data[body..body + l as usize]);
                body += l as usize;
                if l < 255 {
                    packets.push(std::mem::take(&mut current));
                }
            }
            pos = page_end;
        }
        (packets, granule)
    }

    #[test]
    fn packets_survive_byte_for_byte_with_valid_pages() {
        let (webm, packets) = sample_webm();
        let ogg = webm_to_ogg(&webm).unwrap();
        let (read, granule) = read_ogg(&ogg);
        assert!(read[0].starts_with(b"OpusHead"));
        assert_eq!(u16::from_le_bytes([read[0][10], read[0][11]]), 312, "pre-skip from CodecDelay");
        assert!(read[1].starts_with(b"OpusTags"));
        assert_eq!(&read[2..], &packets[..]);
        assert_eq!(granule, 300 * 960);
    }

    #[test]
    fn toc_byte_gives_the_packet_length() {
        assert_eq!(packet_samples(&[0xFC]), 960); // CELT 20 ms, one frame
        assert_eq!(packet_samples(&[0xFD]), 1920); // two frames
        assert_eq!(packet_samples(&[0x00]), 480); // SILK 10 ms
        assert_eq!(packet_samples(&[0x83, 0x03]), 360); // CELT 2.5 ms × 3
    }

    /// A real YouTube download: `KODA_WEBM=<file.webm> cargo test --lib -- --ignored real_webm`
    /// writes `<file>.opus` next to it, tagged the way Android saves it.
    #[test]
    #[ignore]
    fn real_webm_remuxes_and_takes_tags() {
        use lofty::file::TaggedFileExt;
        use lofty::prelude::{Accessor, TagExt};
        let src = std::path::PathBuf::from(std::env::var("KODA_WEBM").expect("KODA_WEBM"));
        let dst = src.with_extension("opus");
        remux_file(&src, &dst).unwrap();
        let mut file = lofty::read_from_path(&dst).unwrap();
        let kind = file.primary_tag_type();
        if file.primary_tag().is_none() {
            file.insert_tag(lofty::tag::Tag::new(kind));
        }
        let tag = file.primary_tag_mut().unwrap();
        tag.set_title("Tarot".into());
        tag.set_artist("Bad Bunny, Jhay Cortez".into());
        tag.push_picture(
            lofty::picture::Picture::unchecked(vec![0xFF, 0xD8, 0xFF, 0xD9])
                .pic_type(lofty::picture::PictureType::CoverFront)
                .mime_type(lofty::picture::MimeType::Jpeg)
                .build(),
        );
        tag.save_to_path(&dst, lofty::config::WriteOptions::default()).unwrap();
        let back = lofty::read_from_path(&dst).unwrap();
        let tag = back.primary_tag().unwrap();
        assert_eq!(tag.title().as_deref(), Some("Tarot"));
        assert_eq!(tag.pictures().len(), 1);
        println!("{} -> {} ({} bytes)", src.display(), dst.display(), std::fs::metadata(&dst).unwrap().len());
    }

    #[test]
    fn not_opus_is_an_error() {
        assert!(webm_to_ogg(b"not a webm file").is_err());
    }
}
