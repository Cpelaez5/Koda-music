//! «Avisos»: what Koda has to tell while nobody was looking (a new version, a new record of an
//! artist the user follows). Kept on this device; whether the system also shows each one is a
//! setting of its own.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::friends::Word;
use crate::online::{Card, Target};

const KEPT: usize = 100;
/// New records of one artist told at once: a reissued catalogue is not news.
const MOST_ALBUMS: usize = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Update,
    Album,
    /// Someone wants to be a friend, or is one now.
    Friend,
    /// Something a friend recommends.
    Gift,
    /// A friend's room.
    Room,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Update => "update",
            Kind::Album => "album",
            Kind::Friend => "friend",
            Kind::Gift => "gift",
            Kind::Room => "room",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Notice {
    pub id: String,
    pub kind: Kind,
    pub title: String,
    pub text: String,
    #[serde(default)]
    pub image: Option<String>,
    #[serde(default)]
    pub target: Option<Target>,
    /// The friend it comes from, and what they sent.
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub word: Option<Word>,
    /// Unix seconds.
    pub at: u64,
    #[serde(default)]
    pub read: bool,
}

#[derive(Default, Serialize)]
pub struct Mailbox {
    /// Newest first.
    pub notices: Vec<Notice>,
    /// Records already known of each artist (channel → ids and names).
    known: HashMap<String, HashSet<String>>,
    /// When new records were last looked for.
    pub looked: u64,
}

fn path() -> PathBuf {
    crate::paths::config().join("notices.json")
}

impl Mailbox {
    pub fn load() -> Self {
        std::fs::read(path()).ok().and_then(|b| Self::read(&b)).unwrap_or_default()
    }

    /// One by one: a kind of notice from a newer Koda is left out, not the whole box.
    fn read(bytes: &[u8]) -> Option<Self> {
        let mut json: Value = serde_json::from_slice(bytes).ok()?;
        let notices = json.get_mut("notices").map(Value::take).unwrap_or_default();
        Some(Self {
            notices: notices.as_array().into_iter().flatten().filter_map(|n| serde_json::from_value(n.clone()).ok()).take(KEPT).collect(),
            known: json.get_mut("known").and_then(|k| serde_json::from_value(k.take()).ok()).unwrap_or_default(),
            looked: json.get("looked").and_then(Value::as_u64).unwrap_or(0),
        })
    }

    pub fn save(&self) {
        let path = path();
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // A room's key is not left lying around, and the room will be gone.
        let kept = Self { notices: self.notices.iter().filter(|n| n.kind != Kind::Room).cloned().collect(), known: self.known.clone(), looked: self.looked };
        if let Ok(json) = serde_json::to_vec(&kept) {
            let part = path.with_extension("json.part");
            if std::fs::write(&part, json).is_ok() {
                let _ = std::fs::rename(&part, &path);
            }
        }
    }

    /// False when it was already here.
    pub fn add(&mut self, notice: Notice) -> bool {
        if self.notices.iter().any(|n| n.id == notice.id) {
            return false;
        }
        // Only the newest version matters.
        if notice.kind == Kind::Update {
            self.notices.retain(|n| n.kind != Kind::Update);
        }
        self.notices.insert(0, notice);
        self.notices.truncate(KEPT);
        true
    }

    /// The version told about is the one running: nothing left to say.
    pub fn updated(&mut self, still_newer: impl Fn(&str) -> bool) {
        self.notices.retain(|n| n.kind != Kind::Update || n.id.strip_prefix("update:").is_some_and(&still_newer));
    }

    pub fn unread(&self) -> usize {
        self.notices.iter().filter(|n| !n.read).count()
    }

    pub fn read_all(&mut self) -> bool {
        let any = self.unread() > 0;
        self.notices.iter_mut().for_each(|n| n.read = true);
        any
    }

    /// The records of an artist that were not there the last time. The first time all are known:
    /// following someone does not bring their whole life as news.
    pub fn new_albums(&mut self, channel: &str, albums: &[Card], year: i64) -> Vec<Card> {
        let first = !self.known.contains_key(channel);
        let known = self.known.entry(channel.to_string()).or_default();
        let mut fresh = Vec::new();
        for card in albums {
            let Target::Album(id) = &card.target else { continue };
            let name = card.title.trim().to_lowercase();
            // The same record comes back under another id; an old one that shows up is not new.
            let seen = known.contains(id) || known.contains(&name);
            if !first && !seen && year_of(&card.subtitle).is_none_or(|y| y >= year) {
                fresh.push(card.clone());
            }
            known.insert(id.clone());
            known.insert(name);
        }
        fresh.truncate(MOST_ALBUMS);
        fresh
    }

    /// Artists no longer followed: following them again starts anew.
    pub fn forget_except(&mut self, channels: &HashSet<String>) {
        self.known.retain(|channel, _| channels.contains(channel));
    }
}

fn year_of(subtitle: &str) -> Option<i64> {
    subtitle.rsplit(' ').next()?.parse().ok().filter(|y| (1900..=2200).contains(y))
}

/// The year of a moment, close enough to tell a new record from an old one.
pub fn year(at: u64) -> i64 {
    1970 + (at / 31_556_952) as i64
}

/// Inside the quiet hours, which usually go past midnight. The same hour twice: none.
pub fn quiet(hour: i32, from: i32, to: i32) -> bool {
    if from <= to { (from..to).contains(&hour) } else { hour >= from || hour < to }
}

/// The first few new things of a version, for a short notice.
/// The system cuts what is long and leaves the separator hanging: the first one, and how many more.
pub fn brief(highlights: &str) -> String {
    let mut items = highlights.split(" · ").filter(|i| !i.is_empty());
    let first = items.next().unwrap_or_default();
    match items.count() {
        0 => first.into(),
        1 => format!("{first} y otra novedad"),
        more => format!("{first} y {more} novedades más"),
    }
}

pub fn highlights(notes: &str) -> String {
    let items: Vec<&str> = notes.lines().filter_map(|l| l.trim().strip_prefix("• ")).map(|l| l.split([':', '.']).next().unwrap_or(l).trim()).filter(|l| !l.is_empty()).take(3).collect();
    items.join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn album(id: &str, title: &str, year: &str) -> Card {
        Card { title: title.into(), subtitle: format!("Álbum · {year}"), thumbnail: None, target: Target::Album(id.into()) }
    }

    fn notice(id: &str, kind: Kind) -> Notice {
        Notice { id: id.into(), kind, title: String::new(), text: String::new(), image: None, target: None, from: None, word: None, at: 1, read: false }
    }

    #[test]
    fn a_version_is_told_in_a_line() {
        assert_eq!(brief("Votos en la sala · Campana de avisos · Avisos del sistema"), "Votos en la sala y 2 novedades más");
        assert_eq!((brief("Votos"), brief("")), ("Votos".into(), String::new()));
    }

    #[test]
    fn only_records_that_were_not_there_are_news() {
        let mut mail = Mailbox::default();
        let old = album("a", "Uno", "2020");
        assert!(mail.new_albums("c", &[old.clone()], 2026).is_empty(), "the first look only learns");
        let again = album("z", "uno", "2026");
        let lost = album("b", "Perdido", "2011");
        let new = album("d", "Dos", "2026");
        assert_eq!(mail.new_albums("c", &[new.clone(), again, lost, old.clone()], 2026).iter().map(|c| c.title.as_str()).collect::<Vec<_>>(), ["Dos"]);
        assert!(mail.new_albums("c", &[new, old], 2026).is_empty(), "told once");
        let many: Vec<_> = (0..9).map(|i| album(&format!("m{i}"), &format!("M{i}"), "2026")).collect();
        assert_eq!(mail.new_albums("c", &many, 2026).len(), MOST_ALBUMS);
    }

    #[test]
    fn a_notice_comes_once_and_the_newest_version_wins() {
        let mut mail = Mailbox::default();
        assert!(mail.add(notice("album:1", Kind::Album)) && !mail.add(notice("album:1", Kind::Album)));
        assert!(mail.add(notice("update:0.5.0", Kind::Update)) && mail.add(notice("update:0.5.1", Kind::Update)));
        assert_eq!(mail.notices.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(), ["update:0.5.1", "album:1"]);
        assert_eq!(mail.unread(), 2);
        assert!(mail.read_all() && !mail.read_all());
        mail.updated(|v| v != "0.5.1");
        assert_eq!(mail.notices.len(), 1);
    }

    #[test]
    fn a_box_from_a_newer_koda_keeps_what_is_understood() {
        let mut mail = Mailbox::default();
        mail.add(notice("album:1", Kind::Album));
        let mut json = serde_json::to_value(&mail).unwrap();
        json["notices"].as_array_mut().unwrap().push(serde_json::json!({"id": "x", "kind": "hologram", "title": "", "text": "", "at": 1}));
        assert_eq!(Mailbox::read(&serde_json::to_vec(&json).unwrap()).unwrap().notices.len(), 1);
        assert!(Mailbox::read(b"no").is_none());
    }

    #[test]
    fn quiet_hours_go_past_midnight() {
        assert!(quiet(23, 22, 8) && quiet(3, 22, 8) && !quiet(8, 22, 8) && !quiet(12, 22, 8));
        assert!(quiet(14, 13, 16) && !quiet(16, 13, 16) && !quiet(5, 5, 5));
    }

    #[test]
    fn a_version_in_a_few_words() {
        assert_eq!(highlights(&crate::update::clean_notes("Koda 1\n\nNovedades:\n- Reacciones en la sala: pulsa.\n- Tu foto. Elígela\n\nNota: x")), "Reacciones en la sala · Tu foto");
        assert_eq!(year(1_798_000_000), 2026);
    }
}
