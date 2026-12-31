//! Lists of the community: anyone with the link opens, follows and feeds them.
//!
//! They are public, so nothing is sealed. The server (`server/src/open.js`) decides who may do what
//! and keeps only YouTube's ids, names and votes. What it says is still treated as unknown data.

use crate::relay::hex;
use ring::digest;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::time::Duration;

/// What a link has before the address, in the web link and in `koda://comunidad#`.
pub const MARK: &str = "comunidad#";
pub const MAX_AT_ONCE: usize = 50;
const MAX_SONGS: usize = 10_000;
const MAX_PEOPLE: usize = 20_000;
const MAX_IMAGE: usize = 80 * 1024;
/// Votes against from which a song may stop being heard.
const REJECTED: u32 = 3;

fn random() -> Option<String> {
    let mut bytes = [0; 32];
    SystemRandom::new().fill(&mut bytes).ok()?;
    Some(hex(&bytes))
}

fn is_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn is_song(id: &str) -> bool {
    id.len() == 11 && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// One line, without marks that change how the rest of the screen reads.
fn clean(text: &str, max: usize) -> String {
    let marks = |c: char| c.is_control() || matches!(c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    let text: String = text.chars().map(|c| if marks(c) { ' ' } else { c }).collect();
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    text.chars().take(max).collect::<String>().trim_end().to_string()
}

/// The address inside a link, or inside `koda-comunidad#…`.
pub fn parse(text: &str) -> Option<String> {
    let (before, code) = text.trim().rsplit_once(MARK)?;
    if !(before.is_empty() || before.ends_with(['/', '-'])) {
        return None;
    }
    let code = code.split('&').next()?;
    is_hex(code, 32).then(|| code.to_string())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Role {
    #[default]
    Guest,
    Moderator,
    Owner,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub n: u64,
    pub id: String,
    /// The mark of who added it.
    pub who: String,
    pub waiting: bool,
    pub up: u32,
    pub down: u32,
}

impl Song {
    fn score(&self) -> i64 {
        i64::from(self.up) - i64::from(self.down)
    }

    /// Clearly not wanted: it stays in the list, but is not played.
    pub fn rejected(&self) -> bool {
        self.down >= REJECTED && self.down > self.up * 2
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Person {
    pub name: String,
    pub moderator: bool,
    pub barred: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    Add(Vec<String>),
    Vote(u64, i8),
    Remove(u64),
    Allow(u64),
    Bar(String, bool),
    Moderator(String, bool),
}

/// What a copy of «Tu Koda» keeps of a list: with this one is the same person there again.
#[derive(Clone, Serialize, Deserialize)]
pub struct Kept {
    address: String,
    owner: Option<String>,
    me: String,
}

/// The list as this device knows it.
#[derive(Clone, Serialize, Deserialize)]
pub struct Community {
    pub address: String,
    /// Only on the devices of whoever made it.
    owner: Option<String>,
    /// Who this device is there, and only there: two lists cannot be linked to one person.
    me: String,
    at: u64,
    pub name: String,
    pub about: String,
    pub image: String,
    pub asks: bool,
    pub chief: String,
    pub who: String,
    pub role: Role,
    pub barred: bool,
    pub gone: bool,
    songs: Vec<Song>,
    pub people: HashMap<String, Person>,
    pub votes: HashMap<u64, i8>,
}

#[derive(Debug, PartialEq)]
pub enum Trouble {
    /// Erased, or never was.
    None,
    /// Not allowed.
    No,
    /// Enough for today, or too fast.
    Enough,
    Full,
    Later,
}

#[derive(Deserialize)]
struct Page {
    v: u64,
    fresh: bool,
    more: bool,
    me: String,
    role: u8,
    barred: bool,
    about: Option<About>,
    songs: Vec<Row>,
    people: Vec<Who>,
    votes: Vec<Vote>,
}

#[derive(Deserialize)]
struct About {
    name: String,
    about: String,
    image: String,
    asks: bool,
    owner: String,
}

#[derive(Deserialize)]
struct Row {
    n: u64,
    id: String,
    who: String,
    state: u8,
    up: u32,
    down: u32,
}

#[derive(Deserialize)]
struct Who {
    who: String,
    name: String,
    #[serde(rename = "mod")]
    moderator: u8,
    barred: u8,
}

#[derive(Deserialize)]
struct Vote {
    n: u64,
    vote: i8,
}

impl Community {
    fn blank(address: String, owner: Option<String>) -> Option<Self> {
        Some(Self { address, owner, me: random()?, at: 0, name: String::new(), about: String::new(), image: String::new(), asks: false, chief: String::new(), who: String::new(), role: Role::Guest, barred: false, gone: false, songs: Vec::new(), people: HashMap::new(), votes: HashMap::new() })
    }

    /// A new one. It exists for the others after `describe`.
    pub fn start() -> Option<Self> {
        let owner = random()?;
        let address = hex(digest::digest(&digest::SHA256, owner.as_bytes()).as_ref())[..32].to_string();
        Self::blank(address, Some(owner))
    }

    pub fn enter(address: String) -> Option<Self> {
        is_hex(&address, 32).then(|| Self::blank(address, None)).flatten()
    }

    pub fn kept(&self) -> Kept {
        Kept { address: self.address.clone(), owner: self.owner.clone(), me: self.me.clone() }
    }

    pub fn back(kept: Kept) -> Option<Self> {
        let mut list = Self::enter(kept.address)?;
        if is_hex(&kept.me, 64) {
            list.me = kept.me;
        }
        list.owner = kept.owner.filter(|o| is_hex(o, 64));
        Some(list)
    }

    pub fn mine(&self) -> bool {
        self.owner.is_some()
    }

    pub fn keeps(&self) -> bool {
        self.role != Role::Guest
    }

    /// What is heard, the most wanted first. Between equals, the one that came first.
    pub fn heard(&self) -> Vec<&Song> {
        self.sorted(|s| !s.waiting && !s.rejected())
    }

    pub fn rejected(&self) -> Vec<&Song> {
        self.sorted(|s| !s.waiting && s.rejected())
    }

    pub fn waiting(&self) -> Vec<&Song> {
        self.sorted(|s| s.waiting)
    }

    fn sorted(&self, which: impl Fn(&Song) -> bool) -> Vec<&Song> {
        let mut songs: Vec<&Song> = self.songs.iter().filter(|s| which(s)).collect();
        songs.sort_by_key(|s| (-s.score(), s.n));
        songs
    }

    pub fn song(&self, id: &str) -> Option<&Song> {
        self.songs.iter().find(|s| s.id == id)
    }

    pub fn by(&self, song: &Song) -> &str {
        self.people.get(&song.who).map_or("", |p| p.name.as_str())
    }

    pub fn may_remove(&self, song: &Song) -> bool {
        self.keeps() || song.who == self.who
    }

    fn receive(&mut self, page: Page) {
        if page.fresh {
            self.songs.clear();
            self.people.clear();
            self.votes.clear();
        }
        self.at = page.v;
        self.role = match page.role {
            2 if self.owner.is_some() => Role::Owner,
            1 => Role::Moderator,
            _ => Role::Guest,
        };
        self.barred = page.barred;
        if is_hex(&page.me, 16) {
            self.who = page.me;
        }
        if let Some(about) = page.about {
            self.name = clean(&about.name, 60);
            self.about = clean(&about.about, 200);
            self.image = if about.image.len() <= MAX_IMAGE { about.image } else { String::new() };
            self.asks = about.asks;
            self.chief = about.owner;
        }
        let mut places: HashMap<u64, usize> = self.songs.iter().enumerate().map(|(i, s)| (s.n, i)).collect();
        let mut out = Vec::new();
        for row in page.songs {
            if row.state > 1 {
                out.push(row.n);
                continue;
            }
            if !is_song(&row.id) || !is_hex(&row.who, 16) {
                continue;
            }
            out.retain(|n| *n != row.n);
            let song = Song { n: row.n, id: row.id, who: row.who, waiting: row.state == 1, up: row.up, down: row.down };
            match places.get(&song.n) {
                Some(&i) => self.songs[i] = song,
                None if self.songs.len() < MAX_SONGS => {
                    places.insert(song.n, self.songs.len());
                    self.songs.push(song);
                }
                None => {}
            }
        }
        if !out.is_empty() {
            let out: std::collections::HashSet<u64> = out.into_iter().collect();
            self.songs.retain(|s| !out.contains(&s.n));
        }
        for p in page.people {
            if is_hex(&p.who, 16) && (self.people.contains_key(&p.who) || self.people.len() < MAX_PEOPLE) {
                self.people.insert(p.who, Person { name: clean(&p.name, 32), moderator: p.moderator != 0, barred: p.barred != 0 });
            }
        }
        for Vote { n, vote } in page.votes {
            self.votes.insert(n, vote.signum());
        }
        self.votes.retain(|_, v| *v != 0);
    }

    fn ask(&self, server: &str) -> Ask<'_> {
        Ask {
            url: format!("{}/open/{}", server.trim_end_matches('/').replacen("ws", "http", 1), self.address),
            list: self,
            agent: ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(40))).https_only(server.starts_with("wss")).build().into(),
        }
    }

    /// Fetches what is new. Waits for the network: never on the thread of the window.
    pub fn visit(&mut self, server: &str) -> Result<(), Trouble> {
        loop {
            let got = self.ask(server).get(self.at);
            let page = match got {
                Err(Trouble::None) => {
                    self.gone = true;
                    return Err(Trouble::None);
                }
                other => other?,
            };
            let (before, more) = (self.at, page.more);
            self.receive(page);
            if !more {
                return Ok(());
            }
            // It never goes round for nothing.
            if self.at <= before {
                return Err(Trouble::Later);
            }
        }
    }

    /// Name, description, image (`None`: as it was) and whether new songs wait for a yes.
    pub fn describe(&mut self, server: &str, name: &str, about: &str, image: Option<&str>, asks: bool) -> Result<(), Trouble> {
        let mut body = json!({ "name": clean(name, 60), "about": clean(about, 200), "asks": asks });
        if let Some(image) = image {
            body["image"] = image.into();
        }
        self.ask(server).send("PUT", &body)?;
        self.visit(server)
    }

    /// Answers how many songs went in, and whether they wait for a yes.
    pub fn act(&mut self, server: &str, act: Act, name: &str) -> Result<(usize, bool), Trouble> {
        let name = clean(name, 32);
        let bodies = match act {
            Act::Add(ids) => {
                let ids: Vec<String> = ids.into_iter().filter(|id| is_song(id)).collect();
                ids.chunks(MAX_AT_ONCE).map(|ids| json!({ "do": "add", "ids": ids, "name": name })).collect()
            }
            Act::Vote(n, vote) => {
                self.votes.remove(&n);
                vec![json!({ "do": "vote", "n": n, "vote": vote.signum(), "name": name })]
            }
            Act::Remove(n) => vec![json!({ "do": "remove", "n": n })],
            Act::Allow(n) => vec![json!({ "do": "allow", "n": n })],
            Act::Bar(who, on) => vec![json!({ "do": if on { "bar" } else { "unbar" }, "who": who })],
            Act::Moderator(who, on) => vec![json!({ "do": "mod", "who": who, "on": on })],
        };
        let (mut added, mut waiting) = (0, false);
        let mut trouble = Ok(());
        for body in bodies {
            match self.ask(server).send("POST", &body) {
                Ok(answer) => {
                    added += answer["added"].as_u64().unwrap_or(0) as usize;
                    waiting |= answer["waiting"].as_bool().unwrap_or(false);
                }
                // What went in before still counts.
                Err(e) => {
                    trouble = Err(e);
                    break;
                }
            }
        }
        let seen = self.visit(server);
        if added == 0 {
            trouble?;
            seen?;
        }
        Ok((added, waiting))
    }

    /// Erases it for everyone.
    pub fn erase(&self, server: &str) -> Result<(), Trouble> {
        self.ask(server).send("DELETE", &Value::Null).map(|_| ())
    }
}

struct Ask<'a> {
    url: String,
    list: &'a Community,
    agent: ureq::Agent,
}

impl Ask<'_> {
    fn get(&self, after: u64) -> Result<Page, Trouble> {
        let mut call = self.agent.get(format!("{}?after={after}", self.url)).header("X-Koda-Me", &self.list.me);
        if let Some(owner) = &self.list.owner {
            call = call.header("X-Koda-Owner", owner);
        }
        let mut answer = call.call().map_err(why)?;
        let text = answer.body_mut().with_config().limit(8 << 20).read_to_string().map_err(|_| Trouble::Later)?;
        serde_json::from_str(&text).map_err(|_| Trouble::Later)
    }

    fn send(&self, method: &str, body: &Value) -> Result<Value, Trouble> {
        let mut call = ureq::http::Request::builder().method(method).uri(&self.url).header("X-Koda-Me", &self.list.me);
        if let Some(owner) = &self.list.owner {
            call = call.header("X-Koda-Owner", owner);
        }
        let text = if body.is_null() { String::new() } else { body.to_string() };
        let call = call.body(text).map_err(|_| Trouble::Later)?;
        let mut answer = self.agent.run(call).map_err(why)?;
        let text = answer.body_mut().with_config().limit(1 << 16).read_to_string().map_err(|_| Trouble::Later)?;
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }
}

fn why(error: ureq::Error) -> Trouble {
    match error {
        ureq::Error::StatusCode(404) => Trouble::None,
        ureq::Error::StatusCode(403) => Trouble::No,
        ureq::Error::StatusCode(429) => Trouble::Enough,
        ureq::Error::StatusCode(507) => Trouble::Full,
        _ => Trouble::Later,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANA: &str = "00000000000000aa";

    fn page(value: Value) -> Page {
        let mut whole = json!({ "v": 1, "fresh": false, "more": false, "me": ANA, "role": 0, "barred": false, "about": null, "songs": [], "people": [], "votes": [] });
        for (k, v) in value.as_object().unwrap() {
            whole[k] = v.clone();
        }
        serde_json::from_value(whole).unwrap()
    }

    fn row(n: u64, state: u8, up: u32, down: u32) -> Value {
        json!({ "n": n, "id": format!("{n:011}"), "who": ANA, "at": 1, "state": state, "up": up, "down": down })
    }

    fn order(songs: Vec<&Song>) -> Vec<u64> {
        songs.iter().map(|s| s.n).collect()
    }

    #[test]
    fn a_copy_brings_back_the_same_person_and_nothing_made_up() {
        let list = Community::start().unwrap();
        let text = serde_json::to_string(&list.kept()).unwrap();
        let back = Community::back(serde_json::from_str(&text).unwrap()).unwrap();
        assert_eq!((&back.address, &back.owner, &back.me), (&list.address, &list.owner, &list.me));
        assert!(back.mine());

        let odd = Community::back(Kept { address: list.address.clone(), owner: Some("../x".into()), me: "corto".into() }).unwrap();
        assert!(!odd.mine() && is_hex(&odd.me, 64));
        assert!(Community::back(Kept { address: "../../box".into(), owner: None, me: list.me.clone() }).is_none());
    }

    #[test]
    fn a_link_only_opens_with_a_real_address() {
        let address = "0123456789abcdef0123456789abcdef";
        for good in ["https://koda-player.pages.dev/comunidad#", "koda://comunidad#", "koda-comunidad#", "comunidad#"] {
            assert_eq!(parse(&format!(" {good}{address}&x=1 ")).as_deref(), Some(address));
        }
        for bad in ["comunidad#", "comunidad#../../box/0123456789abcdef012345", "micomunidad#0123456789abcdef0123456789abcdef", "comunidad#0123456789ABCDEF0123456789ABCDEF", "lista#0123456789abcdef0123456789abcdef"] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn votes_put_it_in_order_and_hide_what_nobody_wants() {
        let mut list = Community::start().unwrap();
        list.receive(page(json!({ "songs": [row(1, 0, 0, 0), row(2, 0, 5, 1), row(3, 0, 1, 3), row(4, 1, 0, 0), row(5, 0, 0, 2), row(6, 0, 0, 0)] })));
        assert_eq!(order(list.heard()), [2, 1, 6, 5]);
        assert_eq!(order(list.rejected()), [3]);
        assert_eq!(order(list.waiting()), [4]);
        list.receive(page(json!({ "v": 2, "songs": [row(2, 2, 0, 0), row(4, 0, 0, 0), row(3, 0, 2, 3)] })));
        assert_eq!(order(list.heard()), [1, 4, 6, 3, 5]);
        // Made again on the server: nothing from before stays.
        list.receive(page(json!({ "fresh": true, "songs": [row(9, 0, 0, 0)] })));
        assert_eq!(order(list.heard()), [9]);
    }

    #[test]
    fn a_hostile_server_does_not_get_strange_things_in() {
        let mut list = Community::enter("0".repeat(32)).unwrap();
        list.receive(page(json!({
            "role": 2,
            "about": { "name": "Hola\n\u{202e}atsil", "about": "a".repeat(900), "image": "x".repeat(200_000), "asks": false, "owner": "?" },
            "songs": [{ "n": 1, "id": "../../../etc", "who": ANA, "at": 1, "state": 0, "up": 0, "down": 0 }, { "n": 2, "id": "00000000002", "who": "<b>", "at": 1, "state": 0, "up": 0, "down": 0 }],
            "people": [{ "who": "x", "name": "x", "mod": 1, "barred": 0 }, { "who": ANA, "name": "A\u{200f}\nna", "mod": 0, "barred": 0 }],
            "votes": [{ "n": 1, "vote": 100 }, { "n": 2, "vote": 0 }],
        })));
        assert_eq!((list.name.as_str(), list.about.len(), list.image.len()), ("Hola atsil", 200, 0));
        assert!(list.heard().is_empty() && list.role == Role::Guest);
        assert_eq!(list.people.len(), 1);
        assert_eq!(list.people[ANA].name, "A na");
        assert_eq!(list.votes, HashMap::from([(1, 1)]));
        assert!(Community::enter("../x".into()).is_none());
    }

    #[test]
    #[ignore = "needs a relay: KODA_RELAY"]
    fn a_community_list_from_end_to_end() {
        let server = std::env::var("KODA_RELAY").unwrap();
        let mut boss = Community::start().unwrap();
        let mut ana = Community::enter(boss.address.clone()).unwrap();
        assert_eq!(ana.visit(&server), Err(Trouble::None));
        assert!(ana.gone);
        boss.describe(&server, "Verano", "Para la playa", Some(""), false).unwrap();
        let mut ana = Community::enter(boss.address.clone()).unwrap();
        ana.visit(&server).unwrap();
        assert_eq!((ana.name.as_str(), ana.role, ana.mine()), ("Verano", Role::Guest, false));
        let ids: Vec<String> = (0..60).map(|n| format!("{n:011}")).collect();
        assert_eq!(ana.act(&server, Act::Add(ids.clone()), "Ana"), Ok((60, false)));
        assert_eq!(ana.act(&server, Act::Add(ids), "Ana"), Err(Trouble::Enough));
        boss.visit(&server).unwrap();
        assert_eq!(boss.heard().len(), 60);
        let last = boss.heard()[59].n;
        boss.act(&server, Act::Vote(last, 1), "Eva").unwrap();
        ana.visit(&server).unwrap();
        assert_eq!(ana.heard()[0].n, last);
        assert_eq!(ana.by(ana.heard()[0]), "Ana");
        assert_eq!(ana.act(&server, Act::Bar(boss.who.clone(), true), ""), Err(Trouble::No));
        boss.act(&server, Act::Bar(ana.who.clone(), true), "").unwrap();
        assert!(boss.heard().is_empty());
        ana.visit(&server).unwrap();
        assert!(ana.barred);
        assert_eq!(ana.act(&server, Act::Add(vec!["a".repeat(11)]), "Ana"), Err(Trouble::No));
        assert_eq!(ana.erase(&server), Err(Trouble::No));
        boss.erase(&server).unwrap();
        assert_eq!(boss.visit(&server), Err(Trouble::None));
    }
}
