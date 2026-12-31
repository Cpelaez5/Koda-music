//! What a Jam room is and what each person may do in it. Whoever leads holds the true one, changes
//! it and sends it whole; the others ask. Everything that arrives was written by someone else:
//! `Room::received` and `Ask::received` leave it within limits before anyone uses it.

use serde::{Deserialize, Serialize};

use crate::connect::{sanitize_str, RemoteTrackSpec};
use crate::jam::{turns, Anchor};
use crate::station::{length, Station, MAX_MODS, MAX_POOL};

/// Songs in the room, and waiting ones by the same person unless they lead.
const MAX_SONGS: usize = 300;
const MAX_WAITING: usize = 25;
const MAX_PEOPLE: usize = 64;
/// From deciding what plays until it sounds: time for the news to arrive and the song to be ready.
pub const LEAD_TIME: f64 = 1.5;
/// Songs a radio has ready: the next one is being prepared, the others let people see what comes.
const READY: usize = 4;
/// A song over for longer than this in a radio: nobody was here, and it went on without them.
const AWAY: f64 = 6.0;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub id: u64,
    /// Who added it (their fingerprint in the room).
    pub by: String,
    pub song: RemoteTrackSpec,
    /// Who wants to hear it soon, whoever added it among them.
    #[serde(default)]
    pub votes: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rules {
    pub all_add: bool,
    /// Everyone pauses, skips and reorders, not only whoever leads.
    pub all_control: bool,
    /// One song of each person at a time, instead of by order of arrival.
    pub turns: bool,
    /// The waiting songs go by votes, and half of those present skip one. A Koda from before this
    /// does not say it: there, nobody would count them.
    #[serde(default)]
    pub by_votes: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Self { all_add: true, all_control: false, turns: true, by_votes: true }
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
    /// Who wants the current song over.
    pub skip_votes: Vec<String>,
    next_id: u64,
    /// This room is a radio.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub radio: Option<Station>,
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
    Vote { id: u64, up: bool },
    /// Enough is enough with the song that has this id.
    VoteSkip { id: u64, up: bool },
    /// A radio's maker trusts someone with it, or no longer.
    Moderate { who: String, on: bool },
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

fn voters(who: Vec<String>) -> Vec<String> {
    who.into_iter().take(MAX_PEOPLE).map(|w| sanitize_str(&w, 16)).collect()
}

/// Adds or takes away a person's vote. Says whether it changed.
fn cast(votes: &mut Vec<String>, who: &str, up: bool) -> bool {
    let place = votes.iter().position(|v| v == who);
    match place {
        None if up => votes.push(who.into()),
        Some(place) if !up => drop(votes.remove(place)),
        _ => return false,
    }
    true
}

pub fn same_song(a: &RemoteTrackSpec, b: &RemoteTrackSpec) -> bool {
    match (&a.yt_id, &b.yt_id) {
        (Some(a), Some(b)) => a == b,
        _ => a.title.to_lowercase() == b.title.to_lowercase() && a.artist.to_lowercase() == b.artist.to_lowercase(),
    }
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
        room.songs = room.songs.into_iter().filter_map(|s| Some(Song { song: clean_song(s.song)?, by: sanitize_str(&s.by, 16), id: s.id, votes: voters(s.votes) })).collect();
        room.skip_votes = voters(room.skip_votes);
        room.names.truncate(MAX_PEOPLE);
        for (who, name) in &mut room.names {
            *who = sanitize_str(who, 16);
            *name = sanitize_str(name, 32);
        }
        room.current = room.current.filter(|id| room.place(*id).is_some());
        if let Some(radio) = &mut room.radio {
            radio.name = sanitize_str(&radio.name, 40);
            radio.owner = sanitize_str(&radio.owner, 16);
            radio.mods.truncate(MAX_MODS);
            radio.mods.iter_mut().for_each(|m| *m = sanitize_str(m, 16));
            radio.pool = clean(std::mem::take(&mut radio.pool), MAX_POOL);
            room.rules.all_control = false;
        }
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
        self.skip_votes.clear();
    }

    /// Whether what they say goes. In a radio, only for whoever made it.
    pub fn decides(&self, who: &str, leads: bool) -> bool {
        match &self.radio {
            Some(radio) => radio.owner == who || radio.mods.iter().any(|m| m == who),
            None => leads || self.rules.all_control,
        }
    }

    /// A radio always has songs to come.
    fn fill(&mut self) {
        let ready = self.now().map_or(0, |now| self.songs.len() - now - 1);
        let Some(radio) = &mut self.radio else { return };
        for _ in ready..READY {
            let Some(song) = radio.next() else { break };
            self.next_id += 1;
            self.songs.push(Song { id: self.next_id, by: String::new(), song, votes: Vec::new() });
        }
    }

    /// The radio begins, or goes on with what its maker keeps of it.
    pub fn tune(&mut self, radio: Station, time: f64) {
        self.radio = Some(match self.radio.take() {
            Some(old) if old.pool == radio.pool => Station { taken: old.taken, ..radio },
            _ => radio,
        });
        self.rules.all_control = false;
        if self.current.is_none() {
            let first = self.songs.len();
            self.fill();
            self.start(first, time);
        }
        self.fill();
    }

    /// The current song ended: whoever leads moves on, may they decide or not. A radio left alone
    /// goes on to where it would be by now.
    pub fn over(&mut self, id: u64, time: f64) -> bool {
        let Some(place) = self.now().filter(|_| self.current == Some(id)) else { return false };
        let late = self.anchor().position_at(time) - length(&self.songs[place].song);
        if self.radio.is_some() && late > AWAY {
            self.catch_up(place, late, time);
        } else {
            self.skip(place, time);
        }
        self.forget();
        self.fill();
        true
    }

    fn catch_up(&mut self, mut place: usize, late: f64, time: f64) {
        // Years are as good as any other wrong number.
        let mut late = late.min(1e8);
        loop {
            self.fill();
            if place + 1 >= self.songs.len() {
                return;
            }
            place += 1;
            self.start(place, time);
            // What people asked for has played: from here whole rounds go at once.
            if self.songs[place..].iter().all(|s| s.by.is_empty()) {
                if let Some(radio) = &mut self.radio {
                    late = radio.skip_rounds(late, LEAD_TIME);
                }
            }
            let long = length(&self.songs[place].song) + LEAD_TIME;
            if late < long {
                // It began in the past.
                self.at = time - (late - LEAD_TIME).max(0.0);
                return;
            }
            late -= long;
            self.forget();
            place = self.now().unwrap_or(place);
        }
    }

    /// What played long ago leaves.
    fn forget(&mut self) {
        if let Some(now) = self.now().filter(|n| *n > 30) {
            self.songs.drain(..now - 30);
        }
    }

    fn skip(&mut self, place: usize, time: f64) {
        self.fill();
        if place + 1 < self.songs.len() {
            self.start(place + 1, time);
        } else {
            // The end of the list: silent until someone adds more.
            self.current = None;
            self.playing = false;
            self.skip_votes.clear();
        }
    }

    /// The song's place among the waiting ones, if it is one of them.
    pub fn waits(&self, id: u64) -> Option<usize> {
        self.place(id)?.checked_sub(self.waiting())
    }

    pub fn waiting_like(&self, song: &RemoteTrackSpec) -> Option<u64> {
        self.songs[self.waiting()..].iter().find(|s| same_song(&s.song, song)).map(|s| s.id)
    }

    /// Votes that make a song be over, with so many people here: half of them.
    pub fn enough(people: usize) -> usize {
        people.div_ceil(2).max(1)
    }

    /// Counts the votes to skip of those who are here. Says whether anything changed.
    pub fn settle(&mut self, present: &[String], time: f64) -> bool {
        let before = self.skip_votes.len();
        self.skip_votes.retain(|v| present.contains(v));
        if self.rules.by_votes && !self.skip_votes.is_empty() && self.skip_votes.len() >= Self::enough(present.len()) {
            if let Some(now) = self.now() {
                self.skip(now, time);
                self.fill();
                return true;
            }
        }
        self.skip_votes.len() != before
    }

    /// After a vote the song goes past those with fewer (or lets those with more go by). The others
    /// keep the order they had, and the next one stays: it is already being prepared.
    fn resettle(&mut self, mut place: usize) {
        let first = self.waiting() + 1;
        if place < first {
            return;
        }
        let votes = |room: &Self, i: usize| room.songs[i].votes.len();
        while place > first && votes(self, place - 1) < votes(self, place) {
            self.songs.swap(place - 1, place);
            place -= 1;
        }
        while place + 1 < self.songs.len() && votes(self, place + 1) > votes(self, place) {
            self.songs.swap(place, place + 1);
            place += 1;
        }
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
        let control = self.decides(from, leads);
        let before = self.clone();
        match ask {
            Ask::Name(name) => match self.names.iter().position(|(w, _)| w == from) {
                Some(place) => self.names[place].1 = name,
                None if self.names.len() < MAX_PEOPLE => self.names.push((from.into(), name)),
                None => {}
            },
            Ask::Add { songs, next } => {
                let rules = leads && self.radio.is_none() || control && self.radio.is_some();
                if !(rules || self.rules.all_add) {
                    return false;
                }
                let first = self.waiting();
                let waiting = self.songs[first..].iter().filter(|s| s.by == from).count();
                let room = MAX_SONGS.saturating_sub(self.songs.len());
                // Asking for what already waits is a vote for it.
                let votes = self.rules.by_votes && !(next && control);
                let mut voted = false;
                let mut songs = songs;
                if votes {
                    songs.retain(|song| {
                        let Some(place) = self.waiting_like(song).and_then(|id| self.place(id)) else { return true };
                        if cast(&mut self.songs[place].votes, from, true) {
                            self.resettle(place);
                            voted = true;
                        }
                        false
                    });
                }
                let most = if rules { room } else { room.min(MAX_WAITING.saturating_sub(waiting)) };
                let new: Vec<Song> = songs
                    .into_iter()
                    .take(most)
                    .map(|song| {
                        self.next_id += 1;
                        Song { id: self.next_id, by: from.into(), song, votes: vec![from.into()] }
                    })
                    .collect();
                if new.is_empty() {
                    return voted;
                }
                if next && control {
                    self.songs.splice(first..first, new);
                } else {
                    let had_next = votes && self.current.is_some() && first < self.songs.len();
                    self.songs.extend(new);
                    if self.radio.is_none() {
                        self.take_turns(first + usize::from(had_next));
                    } else {
                        // What people ask for goes before what the radio had thought of.
                        let after = (first + 1).min(self.songs.len());
                        self.songs[after..].sort_by_key(|s| s.by.is_empty());
                    }
                    if votes {
                        self.songs[first + usize::from(had_next)..].sort_by_key(|s| std::cmp::Reverse(s.votes.len()));
                    }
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
                self.skip(place, time);
            }
            Ask::Vote { id, up } => {
                let Some(place) = self.waits(id).and_then(|_| self.place(id)).filter(|_| self.rules.by_votes) else { return false };
                if !cast(&mut self.songs[place].votes, from, up) {
                    return false;
                }
                self.resettle(place);
            }
            Ask::VoteSkip { id, up } => {
                if !self.rules.by_votes || self.current != Some(id) || !cast(&mut self.skip_votes, from, up) {
                    return false;
                }
            }
            Ask::Moderate { who, on } => {
                let Some(radio) = self.radio.as_mut().filter(|r| r.owner == from && r.owner != who) else { return false };
                radio.mods.retain(|m| *m != who);
                if on && radio.mods.len() < MAX_MODS {
                    radio.mods.push(who);
                }
            }
            Ask::Pause(pause) => {
                // A radio does not wait for anyone.
                if self.radio.is_some() || !control || self.current.is_none() || self.playing != pause {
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
                if self.radio.is_some() || !control || self.current.is_none() {
                    return false;
                }
                self.position = to.max(0.0);
                self.at = time + if self.playing { 0.5 } else { 0.0 };
            }
        }
        self.forget();
        self.fill();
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

    fn by_turns() -> Room {
        Room { rules: Rules { by_votes: false, ..Rules::default() }, ..Room::default() }
    }
    fn id(room: &Room, title: &str) -> u64 {
        room.songs.iter().find(|s| s.song.title == title).unwrap().id
    }

    fn on_air() -> Room {
        let mut room = Room::default();
        room.tune(crate::station::tests::station(20, 7), 1000.0);
        room
    }

    #[test]
    fn a_radio_never_runs_out() {
        let mut room = on_air();
        let mut time = 1000.0;
        for _ in 0..100 {
            assert_eq!(room.songs.len() - room.now().unwrap() - 1, READY);
            time = room.at + 100.0;
            assert!(room.over(room.current.unwrap(), time));
            assert!(room.playing && room.songs.len() <= 31 + READY);
        }
        // Someone else's news of the same end does not skip another.
        assert!(!room.over(1, time));
    }

    #[test]
    fn a_radio_left_alone_goes_on_as_if_someone_had_stayed() {
        for away in [7.0, 250.0, 3_600.0, 90_000.0, 3_000_000.0] {
            let (mut stayed, mut left) = (on_air(), on_air());
            let back = stayed.at + 100.0 + away;
            while stayed.anchor().position_at(back) > 100.0 {
                let end = stayed.at + 100.0;
                stayed.over(stayed.current.unwrap(), end);
            }
            left.over(left.current.unwrap(), back);
            let song = |r: &Room| r.songs[r.now().unwrap()].song.title.clone();
            // After whole rounds the mix may be another; the place in time is the same.
            if away < 2000.0 {
                assert_eq!(song(&stayed), song(&left), "{away}");
            }
            assert!((stayed.anchor().position_at(back) - left.anchor().position_at(back)).abs() < 0.01, "{away}");
            assert_eq!(left.songs.len() - left.now().unwrap() - 1, READY);
        }
    }

    #[test]
    fn a_wrong_clock_does_not_hang_a_radio() {
        for at in [-1e300, -1e12, f64::MIN] {
            let mut room = on_air();
            room.at = at;
            room.over(room.current.unwrap(), 1000.0);
            assert!((0.0..=100.0).contains(&room.anchor().position_at(1000.0).max(0.0)));
        }
        let mut room = on_air();
        room.radio.as_mut().unwrap().pool.clear();
        room.songs.truncate(1);
        room.over(1, 9e9);
        assert!(!room.playing || room.current.is_some());
    }

    #[test]
    fn listeners_ask_for_songs_and_only_its_maker_decides() {
        let mut room = on_air();
        let (now, next) = (room.current.unwrap(), room.songs[1].id);
        // Luis leads while Ana is away: it is still her radio.
        assert!(room.apply(add(&["una"]), "luis", true, 1010.0));
        assert_eq!(room.songs[2].song.title, "una");
        for ask in [Ask::Skip(now), Ask::Play(next), Ask::Remove(next), Ask::Pause(true), Ask::Seek(3.0), Ask::Move { id: next, after: None }] {
            assert!(!room.apply(ask, "luis", true, 1010.0));
        }
        room.apply(add(&["dos", "tres"]), "eva", false, 1010.0);
        assert!(room.apply(Ask::Vote { id: id(&room, "tres"), up: true }, "luis", true, 1010.0));
        assert_eq!(titles(&room)[2..5], ["tres", "una", "dos"]);
        assert!(!room.apply(Ask::Pause(true), "ana", false, 1010.0));
        assert!(room.apply(Ask::Skip(now), "ana", false, 1010.0));
        assert_eq!(room.current, Some(next));
        // Half of those here can also be tired of a song.
        assert!(room.apply(Ask::VoteSkip { id: next, up: true }, "luis", true, 1011.0));
        assert!(room.settle(&["luis".into(), "eva".into()], 1011.0));
        assert_eq!(room.songs[room.now().unwrap()].song.title, "tres");
        room.rules.all_add = false;
        assert!(!room.apply(add(&["no"]), "luis", true, 1012.0));
    }

    #[test]
    fn a_maker_names_who_decides_too() {
        let mut room = on_air();
        let name = |who: &str, on| Ask::Moderate { who: who.into(), on };
        let now = room.current.unwrap();
        // Nobody names themselves, not even leading.
        assert!(!room.apply(name("luis", true), "luis", true, 1001.0));
        assert!(room.apply(name("luis", true), "ana", true, 1001.0));
        assert!(!room.apply(name("luis", true), "ana", true, 1001.0), "already");
        // He decides what sounds, not who decides, and a radio still waits for nobody.
        assert!(!room.apply(name("eva", true), "luis", true, 1002.0));
        assert!(!room.apply(name("ana", false), "luis", true, 1002.0));
        assert!(!room.apply(Ask::Pause(true), "luis", true, 1002.0));
        assert!(!room.apply(Ask::Skip(now), "eva", false, 1002.0));
        assert!(room.apply(Ask::Skip(now), "luis", false, 1002.0));
        // The maker is not one of them, and there is a limit.
        assert!(!room.apply(name("ana", true), "ana", true, 1003.0));
        (0..40).for_each(|i| drop(room.apply(name(&format!("m{i}"), true), "ana", true, 1003.0)));
        assert_eq!(room.radio.as_ref().unwrap().mods.len(), MAX_MODS);
        assert!(room.apply(name("luis", false), "ana", true, 1004.0));
        let now = room.current.unwrap();
        assert!(!room.apply(Ask::Skip(now), "luis", false, 1004.0));
        // A common room has none.
        assert!(!Room::default().apply(name("luis", true), "ana", true, 0.0));
        room.radio.as_mut().unwrap().mods = vec!["x".repeat(90); 90];
        let room = Room::received(&serde_json::to_vec(&room).unwrap()).unwrap();
        let mods = &room.radio.as_ref().unwrap().mods;
        assert!(mods.len() == MAX_MODS && mods[0].len() == 16);
    }

    #[test]
    fn a_radio_from_outside_is_cleaned_and_its_maker_renews_it() {
        let mut room = on_air();
        room.rules.all_control = true;
        let radio = room.radio.as_mut().unwrap();
        radio.name = "x".repeat(500);
        radio.pool = vec![radio.pool[0].clone(); 900];
        radio.pool[0].thumbnail = Some("http://192.168.1.1/x".into());
        let room = Room::received(&serde_json::to_vec(&room).unwrap()).unwrap();
        let radio = room.radio.as_ref().unwrap();
        assert!(radio.name.chars().count() <= 40 && radio.pool.len() == MAX_POOL && radio.pool[0].thumbnail.is_none() && !room.rules.all_control);
        let mut room = on_air();
        let (current, taken) = (room.current, room.radio.as_ref().unwrap().taken);
        room.tune(Station { name: "Otra".into(), ..crate::station::tests::station(20, 7) }, 1010.0);
        let radio = room.radio.as_ref().unwrap();
        assert_eq!((room.current, radio.taken, radio.name.as_str()), (current, taken, "Otra"));
        // A room that is not a radio says nothing of it.
        assert!(!serde_json::to_string(&Room::default()).unwrap().contains("radio"));
    }

    #[test]
    fn votes_bring_a_song_forward_but_never_before_the_next() {
        let mut room = Room::default();
        room.apply(add(&["1", "2", "3", "4", "5"]), "ana", true, 0.0);
        let (one, two, five) = (id(&room, "1"), id(&room, "2"), id(&room, "5"));
        assert!(room.apply(Ask::Vote { id: five, up: true }, "luis", false, 1.0));
        assert_eq!(titles(&room), ["1", "2", "5", "3", "4"]);
        assert!(!room.apply(Ask::Vote { id: five, up: true }, "luis", false, 1.0), "one vote each");
        assert!(!room.apply(Ask::Vote { id: one, up: true }, "luis", false, 1.0), "it is playing");
        // The next one can be voted, and stays where it is.
        assert!(room.apply(Ask::Vote { id: two, up: true }, "luis", false, 1.0));
        assert_eq!(titles(&room), ["1", "2", "5", "3", "4"]);
        // What whoever leads put by hand stays when another song is voted.
        room.apply(Ask::Move { id: id(&room, "4"), after: Some(five) }, "ana", true, 1.0);
        assert!(room.apply(Ask::Vote { id: five, up: false }, "luis", false, 1.0));
        assert_eq!(titles(&room), ["1", "2", "5", "4", "3"]);
        room.rules.by_votes = false;
        assert!(!room.apply(Ask::Vote { id: five, up: true }, "luis", false, 1.0));
    }

    #[test]
    fn asking_for_a_song_that_waits_votes_for_it() {
        let mut room = Room::default();
        room.apply(add(&["1", "2", "3", "4"]), "ana", true, 0.0);
        assert!(room.apply(add(&["4"]), "luis", false, 1.0));
        assert_eq!(titles(&room), ["1", "2", "4", "3"]);
        assert!(!room.apply(add(&["4"]), "luis", false, 1.0));
        // The one playing can be asked for again, and a new one goes behind those with more votes.
        assert!(room.apply(add(&["1", "l"]), "luis", false, 1.0));
        assert_eq!(titles(&room)[..3], ["1", "2", "4"]);
        assert_eq!(room.songs.len(), 6);
    }

    #[test]
    fn half_of_those_present_skip_a_song() {
        let people = |who: &[&str]| who.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        let mut room = Room::default();
        room.apply(add(&["1", "2"]), "ana", true, 0.0);
        let one = room.current.unwrap();
        let skip = Ask::VoteSkip { id: one, up: true };
        assert!(room.apply(skip.clone(), "luis", false, 1.0));
        assert!(!room.settle(&people(&["ana", "luis", "eva"]), 1.0));
        assert_eq!(room.current, Some(one));
        // Whoever votes and leaves no longer counts.
        assert!(room.settle(&people(&["ana", "eva", "leo"]), 1.0) && room.skip_votes.is_empty());
        room.apply(skip.clone(), "luis", false, 1.0);
        room.apply(skip, "eva", false, 1.0);
        assert!(room.settle(&people(&["ana", "luis", "eva"]), 2.0));
        assert_eq!((room.now(), room.skip_votes.len()), (Some(1), 0));
        // A late vote for the song before does nothing.
        assert!(!room.apply(Ask::VoteSkip { id: one, up: true }, "luis", false, 2.0));
    }

    #[test]
    fn a_room_led_by_an_older_koda_has_no_votes() {
        let mut json = serde_json::to_value(Room::default()).unwrap();
        json["rules"].as_object_mut().unwrap().remove("by_votes");
        json.as_object_mut().unwrap().remove("skip_votes");
        assert!(!Room::received(&serde_json::to_vec(&json).unwrap()).unwrap().rules.by_votes);
    }

    #[test]
    fn the_first_song_starts_and_people_take_turns() {
        let mut room = by_turns();
        assert!(room.apply(add(&["a1", "a2", "a3"]), "ana", true, 100.0));
        assert_eq!((room.now(), room.playing, room.at), (Some(0), true, 100.0 + LEAD_TIME));
        assert!(room.apply(add(&["l1"]), "luis", false, 110.0));
        assert_eq!(titles(&room), ["a1", "l1", "a2", "a3"]);
        // It is still at the same song and second.
        assert_eq!((room.now(), room.at), (Some(0), 100.0 + LEAD_TIME));
    }

    #[test]
    fn guests_ask_only_for_what_they_may() {
        let mut room = by_turns();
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
