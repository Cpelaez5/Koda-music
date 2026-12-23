//! Lists that make themselves from the library and the listening history. They are worked out when
//! looked at, never saved: there is nothing to keep up to date, and an empty one doesn't show.

use std::collections::{HashMap, HashSet};

use crate::playlists::Item;
use crate::stats::Listen;

const DAY: u64 = 86_400;
/// Songs in one of them.
const COUNT: usize = 100;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Added,
    Heard,
    Most,
    Forgotten,
    Unheard,
}

impl Kind {
    pub const ALL: [Kind; 5] = [Kind::Added, Kind::Heard, Kind::Most, Kind::Forgotten, Kind::Unheard];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Added => "Recién añadidas",
            Kind::Heard => "Recién escuchadas",
            Kind::Most => "Más escuchadas",
            Kind::Forgotten => "Olvidadas",
            Kind::Unheard => "Sin escuchar",
        }
    }

    /// What puts a song in it.
    pub fn about(self) -> &'static str {
        match self {
            Kind::Added => "Llegaron a tu biblioteca en los últimos 90 días",
            Kind::Heard => "Lo último que sonó, primero",
            Kind::Most => "Las que más veces has puesto",
            Kind::Forgotten => "Sonaron mucho y llevan un mes sin volver",
            Kind::Unheard => "De tu biblioteca, aún sin estrenar",
        }
    }
}

/// A song of the library: its key in the history, when its file arrived (Unix seconds).
pub struct Owned {
    pub key: String,
    pub added: u64,
    pub item: Item,
}

pub fn build(listens: &[Listen], mut library: Vec<Owned>, now: u64) -> Vec<(Kind, Vec<Item>)> {
    struct Tally<'a> {
        plays: u32,
        secs: f64,
        last: u64,
        item: &'a Item,
    }
    let mut songs: HashMap<&str, Tally> = HashMap::new();
    for listen in listens {
        let song = songs.entry(&listen.k).or_insert(Tally { plays: 0, secs: 0.0, last: 0, item: &listen.item });
        song.secs += listen.secs as f64;
        // A skip is not hearing it.
        if listen.counted {
            song.plays += 1;
            if listen.t >= song.last {
                song.last = listen.t;
                song.item = &listen.item;
            }
        }
    }
    let heard: HashSet<&str> = songs.iter().filter(|(_, s)| s.plays > 0).map(|(k, _)| *k).collect();
    let take = |mut list: Vec<&Tally>, order: fn(&Tally, &Tally) -> std::cmp::Ordering| -> Vec<Item> {
        list.sort_by(|a, b| order(a, b));
        list.into_iter().take(COUNT).map(|s| s.item.clone()).collect()
    };
    let by_plays: fn(&Tally, &Tally) -> std::cmp::Ordering = |a, b| b.plays.cmp(&a.plays).then(b.secs.total_cmp(&a.secs)).then(b.last.cmp(&a.last));

    let recent = take(songs.values().filter(|s| s.plays > 0).collect(), |a, b| b.last.cmp(&a.last));
    let most = take(songs.values().filter(|s| s.plays >= 2).collect(), by_plays);
    let forgotten = take(songs.values().filter(|s| s.plays >= 4 && now.saturating_sub(s.last) > 30 * DAY).collect(), by_plays);
    // Without a history everything would be unheard: that says nothing.
    let unheard = if heard.is_empty() { Vec::new() } else { library.iter().filter(|s| !heard.contains(s.key.as_str())).map(|s| s.item.clone()).collect() };
    library.retain(|s| s.added > 0 && now.saturating_sub(s.added) < 90 * DAY);
    library.sort_by(|a, b| b.added.cmp(&a.added));
    let added = library.into_iter().take(COUNT).map(|s| s.item).collect();

    Kind::ALL.into_iter().zip([added, recent, most, forgotten, unheard]).filter(|(_, items)| !items.is_empty()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str) -> Item {
        serde_json::from_value(serde_json::json!({"kind":"youtube","id":id,"title":id,"artist":"","album":"","duration":100.0,"thumbnail":null})).unwrap()
    }

    fn listen(id: &str, t: u64, counted: bool) -> Listen {
        Listen { t, k: format!("y:{id}"), title: id.into(), artist: String::new(), genre: String::new(), secs: if counted { 90.0 } else { 2.0 }, counted, item: item(id) }
    }

    #[test]
    fn songs_land_in_the_right_lists() {
        let now = 1000 * DAY;
        let mut listens = vec![listen("skipped", now - 10, false), listen("new", now - 100, true), listen("new", now - 50, true), listen("once", now - 20, true)];
        listens.extend((0..5).map(|i| listen("old", now - 60 * DAY + i, true)));
        let owned = |id: &str, added| Owned { key: format!("y:{id}"), added, item: item(id) };
        let library = vec![owned("old", now - 400 * DAY), owned("skipped", now - DAY), owned("new", now - 2 * DAY), owned("unknown", 0)];
        let lists: HashMap<Kind, Vec<Item>> = build(&listens, library, now).into_iter().collect();
        let of = |ids: &[&str]| Some(ids.iter().map(|id| item(id)).collect::<Vec<_>>());
        assert_eq!(lists.get(&Kind::Added).cloned(), of(&["skipped", "new"]));
        assert_eq!(lists.get(&Kind::Heard).cloned(), of(&["once", "new", "old"]));
        assert_eq!(lists.get(&Kind::Most).cloned(), of(&["old", "new"]));
        assert_eq!(lists.get(&Kind::Forgotten).cloned(), of(&["old"]));
        assert_eq!(lists.get(&Kind::Unheard).cloned(), of(&["skipped", "unknown"]));
        assert!(build(&[], Vec::new(), now).is_empty());
        assert!(!build(&[], vec![owned("a", now)], now).iter().any(|(k, _)| *k == Kind::Unheard));
    }
}
