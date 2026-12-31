//! Lists that several friends edit, each when they want and also without a connection.
//!
//! The server only numbers sealed changes (`server/src/list.js`). Everyone applies them in that
//! order to the same start, so everyone has the same list. What this device changed and the server
//! has not numbered yet is applied on top.

use crate::connect::RemoteTrackSpec;
use crate::playlists::Item;
use crate::relay::{hex, mac, open, seal};
use base64::engine::{general_purpose::URL_SAFE_NO_PAD as B64_URL, Engine};
use ring::aead::{LessSafeKey, UnboundKey, CHACHA20_POLY1305};
use ring::digest;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::time::Duration;

/// What an invitation has before its code, in the web link, `koda://lista#` and `koda-lista#`.
pub const MARK: &str = "lista#";
pub const MAX_SONGS: usize = 2000;
const MAX_PEOPLE: usize = 64;
/// Sealed and in base64 it stays under the 64 KB of the server.
const MAX_CHANGE: usize = 40 * 1024;
/// Changes after which this device leaves the whole list for whoever comes later.
const WHOLE_EVERY: usize = 100;
const WHOLE: &str = "koda list: whole";
const CHANGE: &str = "koda list: change";

fn random<const N: usize>() -> Option<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new().fill(&mut bytes).ok()?;
    Some(bytes)
}

/// Whoever has it reads and edits the list.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Key([u8; 32]);

impl Key {
    pub fn new() -> Option<Self> {
        random().map(Self)
    }

    /// From a whole link or `koda-lista#…`.
    pub fn parse(text: &str) -> Option<Self> {
        let (before, code) = text.trim().rsplit_once(MARK)?;
        if !(before.is_empty() || before.ends_with(['/', '-'])) {
            return None;
        }
        Some(Self(B64_URL.decode(code.split('&').next()?).ok()?.try_into().ok()?))
    }

    pub fn code(&self) -> String {
        B64_URL.encode(self.0)
    }

    fn secret(&self) -> String {
        hex(&mac(&self.0, "KODA-LIST-PLACE-V1"))
    }

    pub fn address(&self) -> String {
        hex(digest::digest(&digest::SHA256, self.secret().as_bytes()).as_ref())
    }

    fn cipher(&self) -> LessSafeKey {
        LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &mac(&self.0, "KODA-LIST-KEY-V1")).expect("32 bytes"))
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    /// Name of who added it.
    pub by: String,
    pub song: RemoteTrackSpec,
}

/// `after`: the song it goes behind. `None`: first.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Change {
    Add { after: Option<String>, entries: Vec<Entry> },
    Remove { ids: Vec<String> },
    Move { id: String, after: Option<String> },
    Rename { name: String },
    Here { id: String, name: String },
    Left { id: String },
}

/// `once` tells it apart: the server may hand it over twice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Letter {
    once: String,
    change: Change,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    pub name: String,
    pub entries: Vec<Entry>,
    /// Who is in the list, by a mark of their own, and their name.
    pub people: Vec<(String, String)>,
    pub(crate) seen: VecDeque<String>,
}

impl State {
    fn place(&self, after: &Option<String>) -> usize {
        match after {
            None => 0,
            // The song it went behind is gone: at the end.
            Some(id) => self.entries.iter().position(|e| e.id == *id).map_or(self.entries.len(), |i| i + 1),
        }
    }

    /// As someone else left it whole: the same care as with a change.
    fn checked(mut self) -> Self {
        let entries = std::mem::take(&mut self.entries);
        self.apply(&Change::Add { after: None, entries });
        for (id, name) in std::mem::take(&mut self.people) {
            self.apply(&Change::Here { id, name });
        }
        self.name = clean(&self.name);
        self.seen.truncate(400);
        self
    }

    fn take(&mut self, letter: &Letter) {
        if self.seen.contains(&letter.once) {
            return;
        }
        self.seen.push_back(letter.once.clone());
        if self.seen.len() > 400 {
            self.seen.pop_front();
        }
        self.apply(&letter.change);
    }

    /// The same result on every device, whatever arrives.
    fn apply(&mut self, change: &Change) {
        match change {
            Change::Add { after, entries } => {
                let mut known: HashSet<String> = self.entries.iter().map(|e| e.id.clone()).collect();
                let room = MAX_SONGS.saturating_sub(self.entries.len());
                let new: Vec<Entry> = entries
                    .iter()
                    .filter(|e| e.id.len() == 16 && known.insert(e.id.clone()))
                    .filter_map(|e| Some(Entry { id: e.id.clone(), by: called(&e.by), song: e.song.clone().sanitized()? }))
                    .take(room)
                    .collect();
                let at = self.place(after);
                self.entries.splice(at..at, new);
            }
            Change::Remove { ids } => self.entries.retain(|e| !ids.contains(&e.id)),
            Change::Move { id, after } => {
                if after.as_ref() == Some(id) {
                    return;
                }
                if let Some(from) = self.entries.iter().position(|e| e.id == *id) {
                    let entry = self.entries.remove(from);
                    let at = self.place(after);
                    self.entries.insert(at, entry);
                }
            }
            Change::Rename { name } => {
                let name = clean(name);
                if !name.is_empty() {
                    self.name = name;
                }
            }
            Change::Here { id, name } => {
                let name = called(name);
                match self.people.iter().position(|p| p.0 == *id) {
                    Some(i) => self.people[i].1 = name,
                    None if id.len() == 16 && self.people.len() < MAX_PEOPLE => self.people.push((id.clone(), name)),
                    None => {}
                }
            }
            Change::Left { id } => self.people.retain(|p| p.0 != *id),
        }
    }
}

fn called(name: &str) -> String {
    crate::connect::sanitize_str(name, 32)
}

fn clean(name: &str) -> String {
    name.chars().filter(|c| !c.is_control()).take(120).collect::<String>().trim().into()
}

/// What makes two songs the same one here, whatever else is known of them.
pub(crate) fn mark(item: &Item) -> String {
    match item {
        Item::YouTube { id, .. } => id.clone(),
        Item::Local { path, .. } => path.to_string_lossy().into_owned(),
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Shared {
    pub key: Key,
    /// Only whoever made it has this: with it the list can be erased from the server.
    pub owner: Option<String>,
    /// This person's mark in the list.
    pub me: String,
    base: State,
    at: u64,
    /// Changes since the last whole list, to know when to leave another.
    loose: usize,
    pending: Vec<Letter>,
    /// The songs this device can play, as they are in its list.
    shown: Vec<(String, Item)>,
    /// Friends who were invited directly, to send them the new key when someone is taken out.
    pub given: Vec<String>,
    /// The friend who invited this person.
    pub from: Option<String>,
    /// Its first contents have not been left on the server yet.
    new: bool,
    /// It has not arrived for the first time.
    pub waiting: bool,
    /// It is no longer on the server: from now on, a list like any other.
    pub gone: bool,
    /// The key it had before and its owner's token, until that place is erased.
    pub old: Option<(Key, String)>,
    /// The friends who stay have been sent the new key.
    pub told: bool,
    /// The name this device last gave here.
    #[serde(default)]
    said: String,
}

impl Shared {
    pub fn start(name: &str, songs: Vec<(Item, RemoteTrackSpec)>, who: &str) -> Option<Self> {
        let me = hex(&random::<8>()?);
        let mut shown = Vec::new();
        let mut base = State { name: clean(name), people: vec![(me.clone(), called(who))], ..Default::default() };
        for (item, song) in songs.into_iter().take(MAX_SONGS) {
            let id = hex(&random::<8>()?);
            if let Some(song) = song.sanitized() {
                base.entries.push(Entry { id: id.clone(), by: called(who), song });
                shown.push((id, item));
            }
        }
        Some(Self { key: Key::new()?, owner: Some(hex(&random::<32>()?)), me, base, at: 0, loose: 0, pending: Vec::new(), shown, given: Vec::new(), from: None, new: true, waiting: false, gone: false, old: None, told: false, said: String::new() })
    }

    pub fn enter(key: Key, who: &str) -> Option<Self> {
        Self::enter_as(key, who, hex(&random::<8>()?))
    }

    /// Back in a list under the same mark as before: the same person, not one more.
    pub fn enter_as(key: Key, who: &str, me: String) -> Option<Self> {
        if me.len() != 16 || !me.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let mut shared = Self { key, owner: None, me: me.clone(), base: State::default(), at: 0, loose: 0, pending: Vec::new(), shown: Vec::new(), given: Vec::new(), from: None, new: false, waiting: true, gone: false, old: None, told: false, said: String::new() };
        shared.change(Change::Here { id: me, name: who.into() });
        Some(shared)
    }

    /// The same list under another key: whoever had the old one stays out of what comes next.
    pub fn again(&self) -> Option<Self> {
        let mut base = self.view();
        base.people.retain(|p| p.0 == self.me);
        base.seen.clear();
        Some(Self { key: Key::new()?, owner: Some(hex(&random::<32>()?)), base, at: 0, loose: 0, pending: Vec::new(), new: true, waiting: false, gone: false, old: Some((self.key, self.owner.clone()?)), told: false, ..self.clone() })
    }

    /// Whoever keeps the list gave it another key.
    pub fn moved(&mut self, key: Key, who: &str) {
        (self.key, self.at, self.loose, self.waiting, self.gone) = (key, 0, 0, true, false);
        // What had not been sent yet still goes; there it is found by the same marks.
        self.change(Change::Here { id: self.me.clone(), name: who.into() });
    }

    pub fn change(&mut self, change: Change) {
        if let Some(once) = random::<16>() {
            self.pending.push(Letter { once: hex(&once), change });
        }
    }

    pub fn view(&self) -> State {
        let mut state = self.base.clone();
        self.pending.iter().for_each(|l| state.take(l));
        state
    }

    pub fn unsent(&self) -> bool {
        self.new || !self.pending.is_empty()
    }

    /// The list as it should look here. `find`: how a song that was not here is played on this
    /// device, if it can be.
    pub fn items(&mut self, mut find: impl FnMut(&Entry) -> Option<Item>) -> Vec<Item> {
        let mut here: HashMap<String, Item> = self.shown.drain(..).collect();
        for entry in self.view().entries {
            if let Some(item) = here.remove(&entry.id).or_else(|| find(&entry)) {
                self.shown.push((entry.id, item));
            }
        }
        self.shown.iter().map(|s| s.1.clone()).collect()
    }

    /// Songs of the list that this device cannot play.
    pub fn hidden(&self) -> Vec<Entry> {
        let here: HashSet<&String> = self.shown.iter().map(|s| &s.0).collect();
        self.view().entries.into_iter().filter(|e| !here.contains(&e.id)).collect()
    }

    /// Songs that are only a file: the others need to have them, or find them.
    pub fn files(&self) -> usize {
        self.view().entries.iter().filter(|e| e.song.yt_id.is_none()).count()
    }

    /// The person's own name, if this device has not given it yet. Once for each name: another
    /// device of the same person may have another one, and they would undo each other for ever.
    pub fn named(&mut self, who: &str) -> bool {
        let who = who.trim();
        if who.is_empty() || self.gone || self.waiting || self.said == who {
            return false;
        }
        self.said = who.into();
        let known = self.view().people.iter().any(|(id, name)| *id == self.me && *name == called(who));
        if !known {
            self.change(Change::Here { id: self.me.clone(), name: who.into() });
        }
        true
    }

    /// Whether every one of these songs is in the list.
    pub fn covers(&self, items: &[Item]) -> bool {
        let here: HashSet<String> = self.shown.iter().map(|s| mark(&s.1)).collect();
        items.iter().all(|i| here.contains(&mark(i)))
    }

    /// The user edited the list: what changed, to send it. `false`: nothing did.
    pub fn edited(&mut self, name: &str, items: &[Item], who: &str, mut spec: impl FnMut(&Item) -> RemoteTrackSpec) -> bool {
        let before = self.pending.len();
        if clean(name) != self.view().name && !clean(name).is_empty() {
            self.change(Change::Rename { name: clean(name) });
        }
        // Which of the songs that were here each one is. A download is still the same song.
        let mut mark = |item: &Item| spec(item).yt_id.unwrap_or_else(|| mark(item));
        let mut free: HashMap<String, VecDeque<usize>> = HashMap::new();
        for (i, (_, item)) in self.shown.iter().enumerate() {
            free.entry(mark(item)).or_default().push_back(i);
        }
        let was: Vec<Option<usize>> = items.iter().map(|i| free.get_mut(&mark(i)).and_then(VecDeque::pop_front)).collect();
        let gone: Vec<String> = {
            let mut left: Vec<usize> = free.into_values().flatten().collect();
            left.sort_unstable();
            left.into_iter().map(|i| self.shown[i].0.clone()).collect()
        };
        for ids in gone.chunks(1000) {
            self.change(Change::Remove { ids: ids.to_vec() });
        }
        // Those that keep their order stay; only the others move.
        drop(mark);
        let still = rising(&was.iter().flatten().copied().collect::<Vec<_>>());
        // At the end here is at the end for everyone: behind the songs that cannot be seen here.
        let end = was.iter().rposition(|w| w.is_some_and(|i| still.contains(&i))).map_or(0, |i| i + 1);
        let known: HashSet<&String> = self.shown.iter().map(|s| &s.0).collect();
        let tail = self.view().entries.into_iter().map(|e| e.id).rfind(|id| !gone.contains(id)).filter(|id| !known.contains(id));
        let mut shown: Vec<(String, Item)> = Vec::with_capacity(items.len());
        let mut adding: Vec<Entry> = Vec::new();
        let mut size = 0;
        let mut behind: Option<String> = None;
        for (at, (item, was)) in items.iter().zip(was).enumerate() {
            let last = tail.clone().filter(|_| at == end).or_else(|| shown.last().map(|s| s.0.clone()));
            if let Some(i) = was {
                self.flush(&behind, &mut adding, &mut size);
                let id = self.shown[i].0.clone();
                if !still.contains(&i) {
                    self.change(Change::Move { id: id.clone(), after: last });
                }
                shown.push((id, item.clone()));
                continue;
            }
            let (Some(id), Some(song)) = (random::<8>().map(|b| hex(&b)), spec(item).sanitized()) else { continue };
            let entry = Entry { id: id.clone(), by: called(who), song };
            let weight = serde_json::to_string(&entry).map_or(0, |t| t.len());
            if size + weight > MAX_CHANGE {
                self.flush(&behind, &mut adding, &mut size);
            }
            if adding.is_empty() {
                behind = last;
            }
            size += weight;
            adding.push(entry);
            shown.push((id, item.clone()));
        }
        self.flush(&behind, &mut adding, &mut size);
        self.shown = shown;
        self.pending.len() > before
    }

    fn flush(&mut self, after: &Option<String>, entries: &mut Vec<Entry>, size: &mut usize) {
        *size = 0;
        if !entries.is_empty() {
            self.change(Change::Add { after: after.clone(), entries: std::mem::take(entries) });
        }
    }

    /// What came back from `Trip::go`. The user may have gone on editing meanwhile.
    pub fn arrived(&mut self, trip: Trip) {
        let Trip { shared, trouble } = trip;
        if shared.key != self.key {
            return;
        }
        let mut sent: HashSet<&String> = shared.base.seen.iter().collect();
        if trouble.is_none() {
            sent.extend(shared.pending.iter().map(|l| &l.once));
        }
        self.pending.retain(|l| !sent.contains(&l.once));
        self.base = shared.base;
        (self.at, self.loose, self.new, self.gone) = (shared.at, shared.loose, shared.new, shared.gone);
        self.waiting = shared.waiting;
    }
}

/// Positions of the longest run of numbers that go up: the songs that need not move.
fn rising(numbers: &[usize]) -> HashSet<usize> {
    let mut ends: Vec<usize> = Vec::new();
    let mut before: Vec<Option<usize>> = Vec::with_capacity(numbers.len());
    for (i, n) in numbers.iter().enumerate() {
        let at = ends.partition_point(|&e| numbers[e] < *n);
        before.push(at.checked_sub(1).map(|p| ends[p]));
        if at == ends.len() { ends.push(i) } else { ends[at] = i }
    }
    std::iter::successors(ends.last().copied(), |&i| before[i]).map(|i| numbers[i]).collect()
}

#[derive(Deserialize)]
struct Answer {
    last: u64,
    more: bool,
    whole: Option<Numbered>,
    changes: Vec<Numbered>,
}

#[derive(Deserialize)]
struct Numbered {
    n: u64,
    d: String,
}

#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// Nothing there: it was erased, or never was.
    None,
    Later,
}

/// One visit to the server: sends what is pending and fetches what is new.
pub struct Trip {
    pub shared: Shared,
    pub trouble: Option<Trouble>,
}

impl Trip {
    /// Waits for the network: never on the thread of the window.
    pub fn go(server: &str, shared: Shared) -> Self {
        let mut trip = Self { shared, trouble: None };
        trip.trouble = Place::of(server, &trip.shared.key).visit(&mut trip.shared).err();
        if trip.trouble == Some(Trouble::None) {
            trip.shared.gone = true;
        }
        trip
    }
}

struct Place {
    url: String,
    secret: String,
    agent: ureq::Agent,
}

impl Place {
    fn of(server: &str, key: &Key) -> Self {
        Self {
            url: format!("{}/list/{}", server.trim_end_matches('/').replacen("ws", "http", 1), key.address()),
            secret: key.secret(),
            agent: ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(40))).https_only(server.starts_with("wss")).build().into(),
        }
    }

    fn visit(&self, shared: &mut Shared) -> Result<(), Trouble> {
        let cipher = shared.key.cipher();
        if shared.new {
            let whole = whole(&cipher, &shared.base)?;
            let owner = shared.owner.clone().unwrap_or_default();
            match self.agent.put(&self.url).header("X-Koda-List", &self.secret).header("X-Koda-Owner", &owner).send(&whole) {
                // 409: it was already there. The answer was lost on the way.
                Ok(_) | Err(ureq::Error::StatusCode(409)) => shared.new = false,
                Err(e) => return Err(why(e)),
            }
        }
        for letter in &shared.pending {
            let text = serde_json::to_vec(letter).map_err(|_| Trouble::Later)?;
            let sealed = seal(&cipher, CHANGE, &text).map_err(|_| Trouble::Later)?;
            match self.agent.post(&self.url).header("X-Koda-List", &self.secret).header("X-Koda-Once", &letter.once).send(&sealed) {
                Ok(_) => {}
                Err(e) => return Err(why(e)),
            }
        }
        loop {
            let url = if shared.waiting { self.url.clone() } else { format!("{}?after={}", self.url, shared.at) };
            let mut answer = self.agent.get(&url).header("X-Koda-List", &self.secret).call().map_err(why)?;
            let text = answer.body_mut().with_config().limit(8 << 20).read_to_string().map_err(|_| Trouble::Later)?;
            let answer: Answer = serde_json::from_str(&text).map_err(|_| Trouble::Later)?;
            let (from, last, more) = (shared.at, answer.last, answer.more);
            receive(shared, &cipher, answer)?;
            if !more {
                break;
            }
            // It never goes round for nothing.
            if shared.at <= from || shared.at > last {
                return Err(Trouble::Later);
            }
        }
        if shared.loose >= WHOLE_EVERY {
            if let Ok(whole) = whole(&cipher, &shared.base) {
                // Someone else may have left it first: all the same.
                let _ = self.agent.put(format!("{}?upto={}", self.url, shared.at)).header("X-Koda-List", &self.secret).send(&whole);
                shared.loose = 0;
            }
        }
        Ok(())
    }
}

fn whole(cipher: &LessSafeKey, state: &State) -> Result<String, Trouble> {
    let text = serde_json::to_vec(state).map_err(|_| Trouble::Later)?;
    seal(cipher, WHOLE, &text).map_err(|_| Trouble::Later)
}

fn receive(shared: &mut Shared, cipher: &LessSafeKey, answer: Answer) -> Result<(), Trouble> {
    if let Some(Numbered { n, d }) = answer.whole {
        let text = open(cipher, WHOLE, &d).ok_or(Trouble::Later)?;
        shared.base = serde_json::from_slice::<State>(&text).map_err(|_| Trouble::Later)?.checked();
        shared.at = n;
        shared.loose = 0;
        shared.waiting = false;
    }
    if shared.waiting {
        return Err(Trouble::Later);
    }
    for Numbered { n, d } in answer.changes {
        // In order and without gaps: numbers are never skipped.
        if n != shared.at + 1 {
            return Err(Trouble::Later);
        }
        shared.at = n;
        shared.loose += 1;
        // One that cannot be read, or from a newer Koda, is passed over.
        if let Some(letter) = open(cipher, CHANGE, &d).and_then(|t| serde_json::from_slice::<Letter>(&t).ok()) {
            shared.base.take(&letter);
        }
    }
    Ok(())
}

/// Erases it from the server, for everyone.
pub fn erase(server: &str, key: &Key, owner: &str) -> Result<(), Trouble> {
    let place = Place::of(server, key);
    place.agent.delete(&place.url).header("X-Koda-List", &place.secret).header("X-Koda-Owner", owner).call().map(|_| ()).map_err(why)
}

fn why(error: ureq::Error) -> Trouble {
    match error {
        ureq::Error::StatusCode(404) => Trouble::None,
        _ => Trouble::Later,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn song(n: usize) -> Item {
        Item::YouTube { id: format!("{n:011}"), title: format!("Canción {n}"), artist: "Ana".into(), album: String::new(), duration: 1.0, thumbnail: None }
    }

    fn spec(item: &Item) -> RemoteTrackSpec {
        let Item::YouTube { id, title, .. } = item else { panic!() };
        RemoteTrackSpec { yt_id: Some(id.clone()), title: title.clone(), ..Default::default() }
    }

    fn back(entry: &Entry) -> Option<Item> {
        entry.song.yt_id.as_ref().and_then(|id| id.parse().ok()).map(self::song)
    }

    fn list(songs: &[usize]) -> Shared {
        Shared::start("Viaje", songs.iter().map(|n| (song(*n), spec(&song(*n)))).collect(), "Ana").unwrap()
    }

    fn numbers(items: &[Item]) -> Vec<usize> {
        items.iter().map(|i| mark(i).parse().unwrap()).collect()
    }

    fn edit(shared: &mut Shared, songs: &[usize]) -> usize {
        let before = shared.pending.len();
        shared.edited("Viaje", &songs.iter().map(|n| song(*n)).collect::<Vec<_>>(), "Ana", spec);
        assert_eq!(shared.view().entries.iter().map(|e| e.song.yt_id.clone().unwrap().parse().unwrap()).collect::<Vec<usize>>(), songs);
        assert_eq!(numbers(&shared.items(back)), songs);
        shared.pending.len() - before
    }

    #[test]
    fn an_edit_becomes_the_fewest_changes() {
        let mut l = list(&[1, 2, 3, 4, 5]);
        assert_eq!(edit(&mut l, &[1, 2, 3, 4, 5]), 0);
        assert_eq!(edit(&mut l, &[5, 1, 2, 3, 4]), 1, "one song moved");
        assert_eq!(edit(&mut l, &[5, 1, 3, 4]), 1);
        assert_eq!(edit(&mut l, &[5, 1, 7, 8, 9, 3, 4]), 1, "three together, one change");
        assert_eq!(edit(&mut l, &[4, 9, 7, 7, 1]), 5);
        assert_eq!(edit(&mut l, &[]), 1);
        assert!(edit(&mut l, &(0..900).collect::<Vec<_>>()) < 10);
        assert!(l.pending.iter().all(|p| serde_json::to_string(p).unwrap().len() < 47_000));
    }

    #[test]
    fn a_new_name_is_given_once() {
        let mut l = list(&[1]);
        let people = |l: &Shared| l.view().people.iter().map(|p| p.1.clone()).collect::<Vec<_>>();
        assert!(!l.named("  ") && people(&l) == ["Ana"]);
        let before = l.pending.len();
        assert!(l.named("Ana") && l.pending.len() == before);
        assert!(l.named("Anita") && people(&l) == ["Anita"]);
        // Another device of the same person says another one: this one does not insist.
        l.change(Change::Here { id: l.me.clone(), name: "Ana M.".into() });
        assert!(!l.named("Anita") && people(&l) == ["Ana M."]);
        l.waiting = true;
        assert!(!l.named("Otra"));
    }

    #[test]
    fn who_comes_back_from_a_copy_is_the_same_person() {
        let was = list(&[1, 2]);
        let mut back = Shared::enter_as(was.key, "Ana", was.me.clone()).unwrap();
        back.base = was.view();
        assert_eq!(back.view().people, was.view().people);
        for bad in ["", "corta", "no es hexadecima", "0123456789abcdef0"] {
            assert!(Shared::enter_as(was.key, "Ana", bad.into()).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_name_changes_and_an_empty_one_does_not() {
        let mut l = list(&[1]);
        assert!(l.edited("Playa", &[song(1)], "Ana", spec) && l.view().name == "Playa");
        assert!(!l.edited("  ", &[song(1)], "Ana", spec) && l.view().name == "Playa");
    }

    #[test]
    fn songs_that_cannot_be_played_here_stay_for_the_others() {
        let mut l = list(&[1, 2, 3]);
        l.shown.clear();
        let some = l.items(|s| back(s).filter(|i| *i != song(2)));
        assert_eq!((numbers(&some), l.hidden().len()), (vec![1, 3], 1));
        l.edited("Viaje", &[song(3), song(1)], "Ana", spec);
        assert_eq!(l.view().entries.len(), 3);
    }

    #[test]
    fn what_is_added_at_the_end_goes_behind_the_songs_that_cannot_be_seen() {
        let order = |l: &Shared| l.view().entries.iter().map(|e| e.song.yt_id.clone().unwrap().parse::<usize>().unwrap()).collect::<Vec<_>>();
        // None of them can be played here.
        let mut l = list(&[1, 2, 3]);
        l.shown.clear();
        assert!(l.items(|_| None).is_empty());
        l.edited("Viaje", &[song(7), song(8)], "Ana", spec);
        l.edited("Viaje", &[song(7), song(8), song(9)], "Ana", spec);
        assert_eq!(order(&l), [1, 2, 3, 7, 8, 9]);
        // Only the last one cannot.
        let mut l = list(&[1, 2, 3]);
        l.shown.clear();
        l.items(|s| back(s).filter(|i| *i != song(3)));
        l.edited("Viaje", &[song(1), song(2), song(7)], "Ana", spec);
        assert_eq!(order(&l), [1, 2, 3, 7]);
        // To the end, by moving it; and in the middle it stays in the middle.
        l.edited("Viaje", &[song(2), song(7), song(1)], "Ana", spec);
        assert_eq!(order(&l), [2, 3, 7, 1]);
        l.edited("Viaje", &[song(2), song(8), song(7), song(1)], "Ana", spec);
        assert_eq!(order(&l), [2, 8, 3, 7, 1]);
    }

    #[test]
    fn the_invitation_comes_back_from_every_way_of_writing_it() {
        let key = Key::new().unwrap();
        for before in ["https://koda-player.pages.dev/", "koda://", "koda-", "", " koda-"] {
            assert!(Key::parse(&format!("{before}{MARK}{}&n=QW5h", key.code())) == Some(key), "{before}");
        }
        for bad in ["", "lista#", "lista#AAAA", &format!("jam#{}", key.code()), &format!("otralista#{}", key.code())] {
            assert!(Key::parse(bad).is_none(), "{bad}");
        }
    }

    /// The server, without the server.
    #[derive(Default)]
    struct Log(Vec<Letter>);

    impl Log {
        fn visit(&mut self, who: &mut Shared, start: &State) {
            let mut trip = who.clone();
            for letter in &trip.pending {
                if !self.0.contains(letter) {
                    self.0.push(letter.clone());
                }
            }
            if trip.waiting {
                (trip.base, trip.waiting) = (start.clone(), false);
            }
            for letter in &self.0[trip.at as usize..] {
                trip.base.take(letter);
            }
            (trip.at, trip.new) = (self.0.len() as u64, false);
            who.arrived(Trip { shared: trip, trouble: None });
        }
    }

    #[test]
    fn everyone_ends_up_with_the_same_list() {
        let mut seed = 7u64;
        let mut dice = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        for _ in 0..60 {
            let first = list(&[1, 2, 3, 4, 5, 6]);
            let start = first.base.clone();
            let mut people = vec![first.clone(), Shared::enter(first.key, "Luis").unwrap(), Shared::enter(first.key, "Eva").unwrap()];
            let mut log = Log::default();
            people.iter_mut().for_each(|p| log.visit(p, &start));
            for turn in 0..40 {
                let who = &mut people[dice(3)];
                let mut now = numbers(&who.items(back));
                match dice(4) {
                    0 => now.insert(dice(now.len() + 1), 100 + turn),
                    1 if !now.is_empty() => drop(now.remove(dice(now.len()))),
                    2 if !now.is_empty() => {
                        let song = now.remove(dice(now.len()));
                        now.insert(dice(now.len() + 1), song);
                    }
                    _ => {
                        log.visit(who, &start);
                        continue;
                    }
                }
                edit(who, &now);
            }
            for _ in 0..2 {
                people.iter_mut().for_each(|p| log.visit(p, &start));
            }
            let ends: Vec<Vec<usize>> = people.iter_mut().map(|p| numbers(&p.items(back))).collect();
            assert!(ends[0] == ends[1] && ends[1] == ends[2], "{ends:?}");
            assert!(people.iter().all(|p| !p.unsent() && p.base == people[0].base && p.base.people.len() == 3));
        }
    }

    #[test]
    fn what_is_wrong_or_repeated_changes_nothing() {
        let mut l = list(&[1, 2]);
        let cipher = l.key.cipher();
        let letter = Letter { once: "a".into(), change: Change::Remove { ids: vec![l.base.entries[0].id.clone()] } };
        let sealed = seal(&cipher, CHANGE, &serde_json::to_vec(&letter).unwrap()).unwrap();
        let other = seal(&Key::new().unwrap().cipher(), CHANGE, b"{}").unwrap();
        let all = |ds: &[(u64, &String)]| Answer { last: 9, more: false, whole: None, changes: ds.iter().map(|(n, d)| Numbered { n: *n, d: (*d).clone() }).collect() };
        assert!(receive(&mut l, &cipher, all(&[(1, &other), (2, &sealed), (3, &sealed)])).is_ok());
        assert_eq!((l.at, l.base.entries.len()), (3, 1));
        assert!(receive(&mut l, &cipher, all(&[(5, &sealed)])).is_err(), "one is missing");
        let mut state = l.base.clone();
        let long = Entry { id: "x".into(), by: "z".repeat(900), song: spec(&song(4)) };
        state.apply(&Change::Add { after: None, entries: vec![long.clone(), Entry { id: "0".repeat(16), ..long }] });
        assert!(state.entries.len() == 2 && state.entries[0].by.chars().count() <= 32);
        state.apply(&Change::Move { id: "0".repeat(16), after: Some("0".repeat(16)) });
        assert_eq!(state.entries.len(), 2);
    }

    /// Against a relay: KODA_RELAY=ws://127.0.0.1:8787 cargo test --lib a_list_is_shared -- --ignored
    #[test]
    #[ignore]
    fn a_list_is_shared() {
        let server = std::env::var("KODA_RELAY").expect("KODA_RELAY");
        let visit = |who: &mut Shared| {
            let trip = Trip::go(&server, who.clone());
            assert!(trip.trouble.is_none(), "{:?}", trip.trouble);
            who.arrived(trip);
        };
        let mut ana = list(&[1, 2, 3]);
        let mut luis = Shared::enter(ana.key, "Luis").unwrap();
        assert!(Trip::go(&server, luis.clone()).trouble == Some(Trouble::None), "not made yet");
        visit(&mut ana);
        visit(&mut luis);
        assert_eq!(numbers(&luis.items(back)), [1, 2, 3]);
        edit(&mut ana, &[3, 1, 2]);
        edit(&mut luis, &[1, 2, 3, 4]);
        visit(&mut luis);
        visit(&mut ana);
        visit(&mut luis);
        assert_eq!(numbers(&ana.items(back)), [3, 1, 2, 4]);
        assert!(ana.base == luis.base && ana.view().people.len() == 2);
        // Enough for a whole list to be left; whoever comes later starts from it.
        for n in 10..10 + WHOLE_EVERY {
            let mut now = numbers(&ana.items(back));
            now.push(n);
            edit(&mut ana, &now);
        }
        visit(&mut ana);
        assert_eq!(ana.loose, 0);
        let mut eva = Shared::enter(ana.key, "Eva").unwrap();
        visit(&mut eva);
        visit(&mut ana);
        assert!(eva.base == ana.base && eva.base.entries.len() == 104);
        // Taken out: a new place, and the old one is gone.
        let mut new = ana.again().unwrap();
        visit(&mut new);
        assert_eq!(erase(&server, &ana.key, &"0".repeat(64)), Err(Trouble::Later));
        erase(&server, &ana.key, ana.owner.as_ref().unwrap()).unwrap();
        assert!(Trip::go(&server, luis).shared.gone);
        assert_eq!(new.view().entries.len(), 104);
        erase(&server, &new.key, new.owner.as_ref().unwrap()).unwrap();
    }
}
