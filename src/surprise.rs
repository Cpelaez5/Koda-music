//! «Sorpréndeme»: music without choosing. It looks at what the user plays around this hour, adds
//! favourites and leaves room for songs of theirs that have gone unheard.

use std::collections::{HashMap, HashSet};

use crate::playlists::Item;
use crate::stats::Listen;

/// Songs in one surprise.
pub const COUNT: usize = 40;

/// The key a song has in the history ("y:<id>" or "f:<path>").
pub type Keyed = (String, String, Item);

/// `favorites` and `library` come as (key, artist, song). `rank` is a random number per call:
/// the same history must not give the same list twice.
pub fn pick(listens: &[Listen], favorites: Vec<Keyed>, library: Vec<Keyed>, now: u64, offset: i64, mut rank: impl FnMut() -> f64) -> Vec<Item> {
    let hour = |t: u64| ((t as i64 + offset).rem_euclid(86_400)) as f64 / 3600.0;
    let here = hour(now);
    let mut known: HashMap<&str, (f64, &Listen)> = HashMap::new();
    let mut recent: HashSet<&str> = HashSet::new();
    let mut heard: HashSet<&str> = HashSet::new();
    for listen in listens {
        heard.insert(&listen.k);
        if now.saturating_sub(listen.t) < 3 * 3600 {
            recent.insert(&listen.k);
        }
        let apart = (hour(listen.t) - here).abs();
        let apart = apart.min(24.0 - apart);
        // Songs of this hour count in full; those of the opposite side of the day, barely.
        let fits = (1.0 - apart / 6.0).max(0.1);
        // A skipped song is a small vote against it.
        let vote = if listen.counted { fits } else { -0.5 * fits };
        let entry = known.entry(&listen.k).or_insert((0.0, listen));
        entry.0 += vote;
        entry.1 = listen;
    }

    // Weighted draw (Efraimidis-Spirakis): the more it fits, the likelier, never certain.
    let mut draw = |weight: f64| rank().max(1e-9).powf(1.0 / weight.max(1e-3));
    let mut usual: Vec<(f64, String, String, Item)> = known
        .iter()
        .filter(|(k, (score, _))| *score > 0.0 && !recent.contains(*k))
        .map(|(k, (score, l))| (draw(score.sqrt()), k.to_string(), l.artist.clone(), l.item.clone()))
        .collect();
    let mut loved: Vec<_> = favorites.into_iter().filter(|(k, ..)| !recent.contains(k.as_str())).map(|(k, a, i)| (draw(1.0), k, a, i)).collect();
    let mut unheard: Vec<_> = library.into_iter().filter(|(k, ..)| !heard.contains(k.as_str())).map(|(k, a, i)| (draw(1.0), k, a, i)).collect();
    for group in [&mut usual, &mut loved, &mut unheard] {
        group.sort_by(|a, b| a.0.total_cmp(&b.0));
    }

    // Of every five: three of the usual, one favourite, one unheard. When a group runs out the
    // others fill in.
    let mut out: Vec<(String, Item)> = Vec::new();
    let mut taken = HashSet::new();
    let mut turn = 0;
    while out.len() < COUNT {
        let order: [&mut Vec<_>; 3] = match turn % 5 {
            2 => [&mut loved, &mut usual, &mut unheard],
            4 => [&mut unheard, &mut usual, &mut loved],
            _ => [&mut usual, &mut loved, &mut unheard],
        };
        turn += 1;
        let last = out.last().map(|(artist, _)| artist.clone());
        let mut found = None;
        for group in order {
            // Not the same artist twice in a row, when there is another near the front.
            while let Some(at) = {
                let near = group.len().saturating_sub(8);
                (near..group.len()).rev().find(|&i| Some(&group[i].2) != last.as_ref()).or(group.len().checked_sub(1))
            } {
                let (_, key, artist, item) = group.remove(at);
                if taken.insert(key) {
                    found = Some((artist, item));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        match found {
            Some(song) => out.push(song),
            None => break,
        }
    }
    out.into_iter().map(|(_, item)| item).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str) -> Item {
        serde_json::from_value(serde_json::json!({"kind": "youtube", "id": id, "title": id, "artist": "", "album": "", "duration": 1.0, "thumbnail": null})).unwrap()
    }
    fn keyed(id: &str) -> Keyed {
        (format!("y:{id}"), id.into(), item(id))
    }
    fn listen(id: &str, artist: &str, t: u64, counted: bool) -> Listen {
        Listen { t, k: format!("y:{id}"), title: id.into(), artist: artist.into(), genre: String::new(), secs: 60.0, counted, item: item(id) }
    }
    fn dice() -> impl FnMut() -> f64 {
        let mut seed = 7u64;
        move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 11) as f64 / (1u64 << 53) as f64
        }
    }

    #[test]
    fn it_follows_the_hour_and_never_repeats() {
        let day = 86_400;
        let now = 100 * day + 8 * 3600; // eight in the morning
        let mut listens = Vec::new();
        for d in 1..40 {
            listens.push(listen(&format!("dawn{}", d % 20), &format!("a{d}"), (100 - d) * day + 8 * 3600, true));
            listens.push(listen(&format!("night{}", d % 20), &format!("b{d}"), (100 - d) * day + 20 * 3600, true));
        }
        listens.push(listen("justnow", "z", now - 600, true));
        // One draw may lean either way by chance; fifty may not.
        let (mut dawn, mut night) = (0, 0);
        let mut dice = dice();
        for _ in 0..50 {
            let picked = pick(&listens, vec![keyed("fav")], vec![keyed("new"), keyed("dawn1")], now, 0, &mut dice);
            let ids: Vec<&str> = picked.iter().filter_map(|i| i.youtube_id()).collect();
            assert_eq!(ids.len(), ids.iter().collect::<HashSet<_>>().len());
            assert!(!ids.contains(&"justnow"));
            assert!(ids.contains(&"fav") && ids.contains(&"new"));
            for id in ids.iter().take(15) {
                dawn += id.starts_with("dawn") as i32;
                night += id.starts_with("night") as i32;
            }
        }
        assert!(dawn * 2 > night * 3, "{dawn} {night}");
    }

    #[test]
    fn a_new_user_gets_their_library() {
        assert_eq!(pick(&[], vec![], vec![keyed("a"), keyed("b")], 0, 0, dice()).len(), 2);
        assert!(pick(&[], vec![], vec![], 0, 0, dice()).is_empty());
    }
}
