//! «Radio»: a room that never runs out of songs. It takes them from a list of its own, all of them
//! before repeating any, and whoever comes back after hours finds it where it would be if someone
//! had stayed: with the lengths of the songs and the common clock there is nothing to broadcast.

use serde::{Deserialize, Serialize};

use crate::connect::RemoteTrackSpec;

/// Songs a radio picks from. The whole room travels with every change, so it cannot be endless.
pub const MAX_POOL: usize = 300;
/// A radio with fewer would repeat itself all the time.
pub const MIN_POOL: usize = 5;
pub const MAX_MODS: usize = 16;
/// Songs between two of the same artist, if there are enough artists.
const APART: usize = 6;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Station {
    pub name: String,
    /// Fingerprint of whoever made it: only they decide, even if someone else leads meanwhile.
    pub owner: String,
    /// Fingerprints of those who decide with the maker. Only the maker names them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub mods: Vec<String>,
    pub pool: Vec<RemoteTrackSpec>,
    /// Songs taken so far. With the pool it says which one comes next, the same for everyone.
    pub taken: u64,
}

impl Station {
    /// The next song of its own.
    pub fn next(&mut self) -> Option<RemoteTrackSpec> {
        let n = self.pool.len() as u64;
        if n == 0 {
            return None;
        }
        let order = self.order(self.taken / n);
        let song = self.pool[order[(self.taken % n) as usize]].clone();
        self.taken = self.taken.wrapping_add(1);
        Some(song)
    }

    /// Goes forward as many whole rounds as fit in `time` seconds, and returns what is left. Coming
    /// back after a month must not mean counting songs one by one.
    pub fn skip_rounds(&mut self, time: f64, gap: f64) -> f64 {
        let round: f64 = self.pool.iter().map(|s| length(s) + gap).sum();
        let rounds = (time / round).floor();
        if !(round > 0.0 && rounds >= 1.0 && rounds < 1e9) {
            return time;
        }
        self.taken = self.taken.wrapping_add(rounds as u64 * self.pool.len() as u64);
        time - rounds * round
    }

    /// The pool mixed for this round: the same artist apart, and never the last song of the round
    /// before right at the beginning.
    fn order(&self, round: u64) -> Vec<usize> {
        let order = self.mixed(round);
        let Some(before) = round.checked_sub(1).filter(|_| order.len() > 2).map(|r| self.mixed(r)) else { return order };
        let mut order = order;
        if before.last() == order.first() {
            order.swap(0, 1);
        }
        order
    }

    fn mixed(&self, round: u64) -> Vec<usize> {
        let mut seed = round.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ self.pool.len() as u64;
        let mut random = move || {
            // SplitMix64.
            seed = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut z = seed;
            z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            z ^ (z >> 31)
        };
        let mut left: Vec<usize> = (0..self.pool.len()).collect();
        for i in (1..left.len()).rev() {
            left.swap(i, (random() % (i as u64 + 1)) as usize);
        }
        // Artists as numbers: this is worked out again for each song.
        let mut seen = std::collections::HashMap::new();
        let mut artists = Vec::with_capacity(self.pool.len());
        for song in &self.pool {
            let new = seen.len();
            artists.push(*seen.entry(song.artist.to_lowercase()).or_insert(new));
        }
        let mut to_go = vec![0usize; self.pool.len()];
        artists.iter().for_each(|&a| to_go[a] += 1);
        let mut last: Vec<Option<usize>> = vec![None; self.pool.len()];
        let mut order: Vec<usize> = Vec::with_capacity(left.len());
        while !left.is_empty() {
            // The one whose artist sounded longest ago, looking only a little back; and among
            // those, whoever has more to go: left for the end, they would come one after another.
            let since = |a: usize| last[a].map_or(APART, |l| (order.len() - 1 - l).min(APART));
            let at = (0..left.len()).max_by_key(|&at| (since(artists[left[at]]), to_go[artists[left[at]]], std::cmp::Reverse(at))).unwrap_or(0);
            let song = left.remove(at);
            to_go[artists[song]] -= 1;
            last[artists[song]] = Some(order.len());
            order.push(song);
        }
        order
    }
}

/// How long a song lasts for the clock. Without knowing it, the usual.
pub fn length(song: &RemoteTrackSpec) -> f64 {
    if song.duration > 1.0 { song.duration } else { 210.0 }
}

/// Up to `MAX_POOL` songs of a list, taken from all over it.
pub fn pool(songs: Vec<RemoteTrackSpec>) -> Vec<RemoteTrackSpec> {
    let mut known = std::collections::HashSet::new();
    let songs: Vec<_> = songs
        .into_iter()
        // An hour-long mix is not a song, and nobody could ask for another meanwhile.
        .filter(|s| s.duration < 20.0 * 60.0)
        .filter(|s| known.insert(s.yt_id.clone().unwrap_or_else(|| format!("{}\n{}", s.title.to_lowercase(), s.artist.to_lowercase()))))
        .collect();
    let n = songs.len();
    if n <= MAX_POOL {
        return songs;
    }
    let keep: std::collections::HashSet<usize> = (0..MAX_POOL).map(|i| i * n / MAX_POOL).collect();
    songs.into_iter().enumerate().filter(|(i, _)| keep.contains(i)).map(|(_, s)| s).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub fn station(songs: usize, artists: usize) -> Station {
        let pool = (0..songs)
            .map(|i| RemoteTrackSpec { yt_id: None, title: format!("t{i}"), artist: format!("a{}", i % artists), album: String::new(), duration: 100.0, thumbnail: None })
            .collect();
        Station { name: "Noche".into(), owner: "ana".into(), pool, ..Station::default() }
    }

    #[test]
    fn every_song_plays_before_any_repeats() {
        let mut radio = station(40, 10);
        for _ in 0..3 {
            let mut round: Vec<String> = (0..40).map(|_| radio.next().unwrap().title).collect();
            round.sort();
            round.dedup();
            assert_eq!(round.len(), 40);
        }
        assert!(station(0, 1).next().is_none());
    }

    #[test]
    fn the_same_artist_and_song_stay_apart() {
        let mut radio = station(60, 12);
        let heard: Vec<_> = (0..60).map(|_| radio.next().unwrap()).collect();
        assert!(heard.windows(5).all(|w| w[1..].iter().all(|s| s.artist != w[0].artist)));
        // Even a tiny list does not say the same song twice in a row.
        for n in 3..8 {
            let mut radio = station(n, 1);
            let heard: Vec<_> = (0..200).map(|_| radio.next().unwrap().title).collect();
            assert!(heard.windows(2).all(|w| w[0] != w[1]), "{n}");
        }
    }

    #[test]
    fn a_long_list_is_worked_out_at_once() {
        let mut radio = station(MAX_POOL, 40);
        let start = std::time::Instant::now();
        (0..MAX_POOL).for_each(|_| drop(radio.next()));
        assert!(start.elapsed().as_secs_f64() < 4.0, "{:?}", start.elapsed());
    }

    #[test]
    fn whole_rounds_are_skipped_at_once() {
        let (mut fast, mut slow) = (station(7, 3), station(7, 3));
        for _ in 0..7 * 1000 {
            slow.next();
        }
        let left = fast.skip_rounds(7.0 * 1000.0 * 101.5 + 50.0, 1.5);
        assert!((left - 50.0).abs() < 0.01);
        assert_eq!(fast.taken, slow.taken);
        assert_eq!(fast.next(), slow.next());
        assert_eq!(station(0, 1).skip_rounds(10.0, 1.5), 10.0);
        assert_eq!(station(7, 3).skip_rounds(f64::INFINITY, 1.5), f64::INFINITY);
    }

    #[test]
    fn a_long_list_is_taken_from_all_over_without_repeats() {
        let mut many = station(1000, 9).pool;
        many.push(many[3].clone());
        many[0].duration = 3600.0;
        let some = pool(many);
        assert_eq!(some.len(), MAX_POOL);
        assert!(some.iter().any(|s| s.title == "t1") && some.iter().filter(|s| s.title[1..].parse::<usize>().unwrap() > 900).count() > 20);
        assert_eq!(pool(station(12, 3).pool).len(), 12);
    }
}
