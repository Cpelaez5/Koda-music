//! Parts of a YouTube video that are not music (spoken intros, sketches, silent endings), as
//! marked by the SponsorBlock community (sponsor.ajay.app, data under CC BY-NC-SA 4.0).
//!
//! Private: the service is asked for every video whose hashed id starts with the same four
//! characters, so it never learns which one is playing. Nothing else is sent.

use std::time::Duration;

use serde::Deserialize;

/// A stretch to jump over, in seconds.
pub type Part = (f64, f64);

#[derive(Deserialize)]
struct Video {
    #[serde(rename = "videoID")]
    id: String,
    segments: Vec<Segment>,
}

#[derive(Deserialize)]
struct Segment {
    segment: [f64; 2],
    #[serde(rename = "actionType")]
    action: String,
    #[serde(default)]
    votes: i32,
}

fn prefix(id: &str) -> String {
    ring::digest::digest(&ring::digest::SHA256, id.as_bytes()).as_ref()[..2].iter().map(|b| format!("{b:02x}")).collect()
}

/// The parts of one video, in order and without overlaps. A song is never emptied: marks that
/// would drop more than half of it are left out as a mistake.
fn parts(answer: &str, id: &str, duration: f64) -> Vec<Part> {
    let videos: Vec<Video> = serde_json::from_str(answer).unwrap_or_default();
    let mut found: Vec<Part> = videos
        .into_iter()
        .filter(|v| v.id == id)
        .flat_map(|v| v.segments)
        .filter(|s| s.action == "skip" && s.votes >= 0 && s.segment[1] - s.segment[0] >= 1.5)
        .map(|s| (s.segment[0].max(0.0), s.segment[1]))
        .collect();
    found.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut out: Vec<Part> = Vec::new();
    for (from, to) in found {
        match out.last_mut() {
            Some(last) if from <= last.1 + 0.5 => last.1 = last.1.max(to),
            _ => out.push((from, to)),
        }
    }
    let dropped: f64 = out.iter().map(|(a, b)| b - a).sum();
    if duration > 0.0 && dropped > duration * 0.5 {
        out.clear();
    }
    out
}

/// Asks for a video's parts (blocking). `None` when the service did not answer.
pub fn fetch(id: &str, duration: f64) -> Option<Vec<Part>> {
    let agent: ureq::Agent = ureq::config::Config::builder().timeout_global(Some(Duration::from_secs(8))).build().into();
    let url = format!("https://sponsor.ajay.app/api/skipSegments/{}?categories=%5B%22music_offtopic%22%5D", prefix(id));
    match agent.get(&url).call() {
        Ok(mut answer) => Some(parts(&answer.body_mut().read_to_string().ok()?, id, duration)),
        // Nothing marked for any video with that prefix.
        Err(ureq::Error::StatusCode(404)) => Some(Vec::new()),
        Err(_) => None,
    }
}

/// Where to jump from `position`, if it is inside a part. A little early at the end of the
/// part would repeat the jump, so landing exactly on its end counts as out.
pub fn jump(parts: &[Part], position: f64) -> Option<f64> {
    parts.iter().find(|(from, to)| position >= *from && position < to - 0.3).map(|p| p.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANSWER: &str = r#"[{"videoID":"other","segments":[{"segment":[0,99],"actionType":"skip","votes":3}]},
        {"videoID":"mine","segments":[{"segment":[180,200],"actionType":"skip","votes":0},{"segment":[0,10],"actionType":"skip","votes":1},
        {"segment":[9,14.5],"actionType":"skip","votes":0},{"segment":[50,60],"actionType":"skip","votes":-2},{"segment":[70,80],"actionType":"mute","votes":1}]}]"#;

    #[test]
    fn only_the_parts_of_that_video() {
        assert_eq!(parts(ANSWER, "mine", 200.0), [(0.0, 14.5), (180.0, 200.0)]);
        assert_eq!(parts(ANSWER, "other", 100.0), []);
        assert_eq!(parts("no es json", "mine", 200.0), []);
    }

    #[test]
    fn it_jumps_once() {
        let parts = [(0.0, 14.5), (180.0, 200.0)];
        assert_eq!(jump(&parts, 0.0), Some(14.5));
        assert_eq!(jump(&parts, 14.5), None);
        assert_eq!(jump(&parts, 100.0), None);
        assert_eq!(jump(&parts, 181.0), Some(200.0));
    }

    #[test]
    fn the_service_gets_four_characters() {
        assert_eq!(prefix("dQw4w9WgXcQ").len(), 4);
    }
}
