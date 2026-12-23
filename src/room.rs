//! What a Jam room is and what each person may do in it. Whoever leads holds the true one, changes
//! it and sends it whole; the others ask. Everything that arrives was written by someone else:
//! `Room::received` and `Ask::received` leave it within limits before anyone uses it.

use serde::{Deserialize, Serialize};

use crate::connect::{sanitize_str, RemoteTrackSpec};
use crate::jam::{turns, Anchor};

/// Songs in the room, and waiting ones by the same person unless they lead.
const MAX_SONGS: usize = 300;
const MAX_WAITING: usize = 25;
const MAX_PEOPLE: usize = 64;
/// From deciding what plays until it sounds: time for the news to arrive and the song to be ready.
pub const LEAD_TIME: f64 = 1.5;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub id: u64,
    /// Who added it (their fingerprint in the room).
    pub by: String,
    pub song: RemoteTrackSpec,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub all_add: bool,
    /// Everyone pauses, skips and reorders, not only whoever leads.
    pub all_control: bool,
    /// One song of each person at a time, instead of by order of arrival.
    pub turns: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self { all_add: true, all_control: false, turns: true }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Room {
    /// In playing order. What already played stays before the current one.
    pub songs: Vec<Song>,
    pub current: Option<u64>,
    /// Where the current song is, in the relay's time.
    pub at: f64,
    pub position: f64,
    pub playing: bool,
    pub rules: Rules,
    /// (fingerprint, name) of everyone who has been here.
    pub names: Vec<(String, String)>,
    next_id: u64,
}

/// What someone asks whoever leads.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Ask {
    Name(String),
    Add { songs: Vec<RemoteTrackSpec>, next: bool },
    Remove(u64),
    /// Put this song right after that one (first if none).
    Move { id: u64, after: Option<u64> },
    Play(u64),
    /// The song with this id is over or not wanted: the next one. Naming it keeps two people who
    /// press at once from skipping two songs.
    Skip(u64),
    Pause(bool),
    Seek(f64),
}

impl Ask {
    pub fn received(text: &[u8]) -> Option<Self> {
        Some(match serde_json::from_slice(text).ok()? {
            Self::Name(name) => Self::Name(sanitize_str(&name, 32)),
            Self::Add { songs, next } => Self::Add { songs: clean(songs, MAX_WAITING), next },
            Self::Seek(to) if !to.is_finite() => return None,
            other => other,
        })
    }
}

fn clean(songs: Vec<RemoteTrackSpec>, most: usize) -> Vec<RemoteTrackSpec> {
    songs.into_iter().take(most).filter_map(clean_song).collect()
}

/// Everyone in the room opens the cover's address, so only YouTube's picture servers will do: any
/// other could be there to learn where each person is, or to reach into their home network.
fn clean_song(song: RemoteTrackSpec) -> Option<RemoteTrackSpec> {
    let mut song = song.sanitized()?;
    song.thumbnail = song.thumbnail.filter(|url| known_picture(url));
    Some(song)
}

fn known_picture(url: &str) -> bool {
    let Some((host, _)) = url.strip_prefix("https://").and_then(|rest| rest.split_once('/')) else { return false };
    host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
        && [".ytimg.com", ".googleusercontent.com", ".ggpht.com"].iter().any(|known| host.ends_with(known))
}

impl Room {
    pub fn received(text: &[u8]) -> Option<Self> {
        let mut room: Self = serde_json::from_slice(text).ok()?;
        if !(room.at.is_finite() && room.position.is_finite()) {
            return None;
        }
        room.songs.truncate(MAX_SONGS);
        room.songs = room.songs.into_iter().filter_map(|s| Some(Song { song: clean_song(s.song)?, by: sanitize_str(&s.by, 16), id: s.id })).collect();
        room.names.truncate(MAX_PEOPLE);
        for (who, name) in &mut room.names {
            *who = sanitize_str(who, 16);
            *name = sanitize_str(name, 32);
        }
        room.current = room.current.filter(|id| room.place(*id).is_some());
        Some(room)
    }

    pub fn place(&self, id: u64) -> Option<usize> {
        self.songs.iter().position(|s| s.id == id)
    }

    /// Where the current one is in the list.
    pub fn now(&self) -> Option<usize> {
        self.place(self.current?)
    }

    pub fn anchor(&self) -> Anchor {
        Anchor { at: self.at, position: self.position, playing: self.playing }
    }

    pub fn name(&self, who: &str) -> Option<&str> {
        self.names.iter().find(|(w, n)| w == who && !n.is_empty()).map(|(_, n)| n.as_str())
    }

    fn start(&mut self, place: usize, time: f64) {
        self.current = self.songs.get(place).map(|s| s.id);
        self.position = 0.0;
        self.at = time + LEAD_TIME;
        self.playing = self.current.is_some();
    }

    /// Where the waiting songs begin. With none playing, all of them have played.
    fn waiting(&self) -> usize {
        self.now().map_or(self.songs.len(), |n| n + 1)
    }

    /// The songs from `first` on in turns: one of each person.
    fn take_turns(&mut self, first: usize) {
        if !self.rules.turns || first >= self.songs.len() {
            return;
        }
        let playing = self.now().map(|n| self.songs[n].by.clone());
        let waiting = self.songs.split_off(first);
        // By arrival, whatever order they were in.
        let mut waiting: Vec<Option<Song>> = {
            let mut w = waiting;
            w.sort_by_key(|s| s.id);
            w.into_iter().map(Some).collect()
        };
        let who: Vec<&str> = waiting.iter().flatten().map(|s| s.by.as_str()).collect();
        let order = turns(&who, playing.as_deref());
        self.songs.extend(order.into_iter().filter_map(|i| waiting[i].take()));
    }

    /// Does what `from` asks, if they may. `leads`: they are who leads. `time`: the relay's. Says
    /// whether anything changed.
    pub fn apply(&mut self, ask: Ask, from: &str, leads: bool, time: f64) -> bool {
        let control = leads || self.rules.all_control;
        let before = self.clone();
        match ask {
            Ask::Name(name) => match self.names.iter().position(|(w, _)| w == from) {
                Some(place) => self.names[place].1 = name,
                None if self.names.len() < MAX_PEOPLE => self.names.push((from.into(), name)),
                None => {}
            },
            Ask::Add { songs, next } => {
                if !(leads || self.rules.all_add) {
                    return false;
                }
                let first = self.waiting();
                let waiting = self.songs[first..].iter().filter(|s| s.by == from).count();
                let room = MAX_SONGS.saturating_sub(self.songs.len());
                let most = if leads { room } else { room.min(MAX_WAITING.saturating_sub(waiting)) };
                let new: Vec<Song> = songs
                    .into_iter()
                    .take(most)
                    .map(|song| {
                        self.next_id += 1;
                        Song { id: self.next_id, by: from.into(), song }
                    })
                    .collect();
                if new.is_empty() {
                    return false;
                }
                if next && control {
                    self.songs.splice(first..first, new);
                } else {
                    self.songs.extend(new);
                    self.take_turns(first);
                }
                // Nothing was playing (or everything had played): it starts.
                if self.current.is_none() {
                    self.start(first, time);
                }
            }
            Ask::Remove(id) => {
                let Some(place) = self.place(id) else { return false };
                if self.current == Some(id) || !(control || self.songs[place].by == from) {
                    return false;
                }
                self.songs.remove(place);
            }
            Ask::Move { id, after } => {
                let Some(place) = self.place(id).filter(|_| control && after != Some(id)) else { return false };
                let song = self.songs.remove(place);
                let to = after.and_then(|a| self.place(a)).map_or(0, |a| a + 1);
                self.songs.insert(to, song);
            }
            Ask::Play(id) => {
                let Some(place) = self.place(id).filter(|_| control) else { return false };
                self.start(place, time);
            }
            Ask::Skip(id) => {
                let Some(place) = self.now().filter(|_| control && self.current == Some(id)) else { return false };
                if place + 1 < self.songs.len() {
                    self.start(place + 1, time);
                } else {
                    // The end of the list: silent until someone adds more.
                    self.current = None;
                    self.playing = false;
                }
            }
            Ask::Pause(pause) => {
                if !control || self.current.is_none() || self.playing != pause {
                    return false;
                }
                let anchor = self.anchor();
                if pause {
                    self.position = anchor.position_at(time).max(0.0);
                    self.at = time;
                } else {
                    self.at = time + 0.5;
                }
                self.playing = !pause;
            }
            Ask::Seek(to) => {
                if !control || self.current.is_none() {
                    return false;
                }
                self.position = to.max(0.0);
                self.at = time + if self.playing { 0.5 } else { 0.0 };
            }
        }
        // What played long ago leaves.
        if let Some(now) = self.now().filter(|n| *n > 30) {
            self.songs.drain(..now - 30);
        }
        *self != before
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(title: &str) -> RemoteTrackSpec {
        RemoteTrackSpec { yt_id: None, title: title.into(), artist: "x".into(), album: String::new(), duration: 200.0, thumbnail: None }
    }
    fn add(titles: &[&str]) -> Ask {
        Ask::Add { songs: titles.iter().map(|t| song(t)).collect(), next: false }
    }
    fn titles(room: &Room) -> Vec<&str> {
        room.songs.iter().map(|s| s.song.title.as_str()).collect()
    }

    #[test]
    fn the_first_song_starts_and_people_take_turns() {
        let mut room = Room::default();
        assert!(room.apply(add(&["a1", "a2", "a3"]), "ana", true, 100.0));
        assert_eq!((room.now(), room.playing, room.at), (Some(0), true, 100.0 + LEAD_TIME));
        assert!(room.apply(add(&["l1"]), "luis", false, 110.0));
        assert_eq!(titles(&room), ["a1", "l1", "a2", "a3"]);
        // It is still at the same song and second.
        assert_eq!((room.now(), room.at), (Some(0), 100.0 + LEAD_TIME));
    }

    #[test]
    fn guests_ask_only_for_what_they_may() {
        let mut room = Room::default();
        room.apply(add(&["a1", "a2"]), "ana", true, 0.0);
        room.apply(add(&["l1"]), "luis", false, 0.0);
        let (a2, l1) = (room.songs[2].id, room.songs[1].id);
        for ask in [Ask::Skip(room.current.unwrap()), Ask::Pause(true), Ask::Seek(5.0), Ask::Remove(a2), Ask::Play(a2), Ask::Move { id: a2, after: None }] {
            assert!(!room.apply(ask.clone(), "luis", false, 1.0), "{ask:?}");
        }
        assert!(room.apply(Ask::Remove(l1), "luis", false, 1.0));
        room.rules.all_control = true;
        assert!(room.apply(Ask::Pause(true), "luis", false, 11.5));
        assert_eq!((room.playing, room.position), (false, 10.0));
        room.rules.all_add = false;
        assert!(!room.apply(add(&["l2"]), "luis", false, 1.0));
    }

    #[test]
    fn two_skips_at_once_skip_one_song_and_the_end_waits() {
        let mut room = Room::default();
        room.apply(add(&["1", "2"]), "ana", true, 0.0);
        let first = room.current.unwrap();
        assert!(room.apply(Ask::Skip(first), "ana", true, 50.0));
        assert!(!room.apply(Ask::Skip(first), "ana", true, 50.1));
        assert_eq!(room.now(), Some(1));
        assert!(room.apply(Ask::Skip(room.current.unwrap()), "ana", true, 90.0));
        assert_eq!((room.current, room.playing), (None, false));
        // Someone adds: it goes on from there, not from the beginning.
        assert!(room.apply(add(&["3"]), "luis", false, 95.0));
        assert_eq!(room.songs[room.now().unwrap()].song.title, "3");
        assert_eq!(titles(&room), ["1", "2", "3"]);
    }

    #[test]
    fn nobody_fills_the_room() {
        let mut room = Room::default();
        room.apply(add(&["a"]), "ana", true, 0.0);
        let many: Vec<String> = (0..200).map(|i| i.to_string()).collect();
        let ask = Ask::Add { songs: many.iter().map(|t| song(t)).collect(), next: false };
        room.apply(ask, "luis", false, 0.0);
        assert_eq!(room.songs.len(), 1 + MAX_WAITING);
        assert!(!room.apply(add(&["more"]), "luis", false, 0.0));
        for i in 0..200 {
            room.apply(Ask::Name("x".into()), &format!("p{i}"), false, 0.0);
        }
        assert_eq!(room.names.len(), MAX_PEOPLE);
    }

    #[test]
    fn covers_come_only_from_youtube() {
        for good in ["https://i.ytimg.com/vi/x/hq.jpg", "https://lh3.googleusercontent.com/a=w1", "https://yt3.ggpht.com/a"] {
            assert!(known_picture(good), "{good}");
        }
        for bad in [
            "https://evil.com/a.jpg", "https://evil.com/i.ytimg.com/a", "https://i.ytimg.com@evil.com/a", "https://i.ytimg.com:8443/a",
            "https://evil.com\\.ytimg.com/a", "https://evil.com?.ytimg.com/a", "https://evil.com#.ytimg.com/a", "https://notytimg.com/a",
            "https://192.168.1.1/a", "http://i.ytimg.com/a", "https://i.ytimg.com",
        ] {
            assert!(!known_picture(bad), "{bad}");
        }
        let spy = RemoteTrackSpec { thumbnail: Some("https://evil.com/a.jpg".into()), ..song("a") };
        let ask = serde_json::to_vec(&Ask::Add { songs: vec![spy.clone()], next: false }).unwrap();
        assert!(matches!(Ask::received(&ask), Some(Ask::Add { songs, .. }) if songs[0].thumbnail.is_none()));
        // Nor from whoever leads.
        let mut room = Room::default();
        room.apply(Ask::Add { songs: vec![spy], next: false }, "ana", true, 0.0);
        assert!(Room::received(&serde_json::to_vec(&room).unwrap()).unwrap().songs[0].song.thumbnail.is_none());
    }

    #[test]
    fn what_arrives_is_cleaned() {
        let mut room = Room::default();
        room.apply(add(&["a"]), "ana", true, 0.0);
        room.apply(Ask::Name("Ana\n".repeat(50)), "ana", true, 0.0);
        let back = Room::received(&serde_json::to_vec(&room).unwrap()).unwrap();
        assert!(back.name("ana").unwrap().chars().count() <= 32 && !back.name("ana").unwrap().contains('\n'));
        assert_eq!(back.current, room.current);
        room.current = Some(999);
        assert_eq!(Room::received(&serde_json::to_vec(&room).unwrap()).unwrap().current, None);
        assert!(Room::received(b"{").is_none() && Ask::received(b"\"Drop\"").is_none());
    }
}
