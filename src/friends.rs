//! Friends, without accounts: who this person is (a key that only their devices have), the
//! invitation that joins two people, and what they write to each other. It knows nothing about the
//! network or the window. Everything that arrives was written by someone else: it only gets in
//! through `Book::received`, which leaves it within limits.
//!
//! How two people become friends. Ana's link holds a secret for one use, her mailbox's address and
//! her public key. Luis answers it with his, sealed with a key that comes from both people's keys
//! and the link's secret (X25519 + HMAC-SHA256). Ana says yes, and from then on they write with that
//! key. The relay only sees sealed messages; whoever got the link without Ana noticing would show up
//! as a request she did not expect, and `Friend::code` is the same on both sides only if nobody sits
//! between them.

use base64::engine::general_purpose::URL_SAFE_NO_PAD as B64_URL;
use base64::Engine as _;
use ring::aead::{LessSafeKey, UnboundKey, CHACHA20_POLY1305};
use ring::digest;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use x25519_dalek::{PublicKey, StaticSecret};

use crate::connect::{sanitize_str, RemoteTrackSpec};
use crate::online::Target;
use crate::relay::{hex, mac, open, seal};

/// What an invitation has before its code, in the web link, `koda://amigo#` and `koda-amigo#`.
pub const MARK: &str = "amigo#";
const DAY: u64 = 86_400;
/// An invitation is good for this long, and an answer to one is waited for as much.
pub const INVITE_FOR: u64 = 7 * DAY;
/// The relay erases mail after a month: anything older was sent again by someone.
const MAIL_FOR: u64 = 31 * DAY;
const MAX_FRIENDS: usize = 200;
const MAX_REQUESTS: usize = 30;
const MAX_INVITES: usize = 20;
const MAX_NAME: usize = 32;
const MAX_SONGS: usize = 100;
/// Before sealing. The relay takes 64 KB of text, and sealing adds a third.
const MAX_WORD: usize = 46 * 1024;
const SEEN: usize = 2000;

fn random<const N: usize>() -> Option<[u8; N]> {
    let mut bytes = [0; N];
    SystemRandom::new().fill(&mut bytes).ok()?;
    Some(bytes)
}

fn cipher(key: &[u8; 32]) -> LessSafeKey {
    LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, key).expect("32 bytes"))
}

/// What the relay knows a writing key by.
pub fn print_of(token: &str) -> String {
    hex(digest::digest(&digest::SHA256, token.as_bytes()).as_ref())
}

/// What a copy of the friends begins with.
pub const COPY: &str = "koda-amigos:";

/// Makes trying passwords one after another slow.
fn stretch(password: &str, salt: &[u8]) -> [u8; 32] {
    let mut key = [0; 32];
    let rounds = std::num::NonZeroU32::new(if cfg!(test) { 1000 } else { 600_000 }).expect("not zero");
    ring::pbkdf2::derive(ring::pbkdf2::PBKDF2_HMAC_SHA256, rounds, salt, password.as_bytes(), &mut key);
    key
}

fn is_hex(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Who this person is. All their devices share it.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Me {
    seed: [u8; 32],
}

impl Me {
    pub fn new() -> Option<Self> {
        Some(Self { seed: random()? })
    }

    fn secret(&self) -> StaticSecret {
        StaticSecret::from(mac(&self.seed, "KODA-ME-KEY-V1"))
    }

    fn public(&self) -> [u8; 32] {
        PublicKey::from(&self.secret()).to_bytes()
    }

    /// Opens the mailbox.
    pub fn box_secret(&self) -> String {
        hex(&mac(&self.seed, "KODA-ME-BOX-V1"))
    }

    pub fn address(&self) -> String {
        print_of(&self.box_secret())[..32].to_string()
    }

    fn own(&self) -> LessSafeKey {
        cipher(&mac(&self.seed, "KODA-ME-NOTE-V1"))
    }

    /// The key two people share. `asks` is who answered the invitation: both work out the same one.
    fn shared(&self, theirs: &[u8; 32], inviter: &[u8; 32], asks: &[u8; 32], invite: &[u8; 16]) -> Option<[u8; 32]> {
        let dh = self.secret().diffie_hellman(&PublicKey::from(*theirs));
        // A key made up so that anyone knows the result.
        dh.was_contributory().then(|| mac(dh.as_bytes(), &format!("KODA-FRIEND-V1|{}|{}|{}", hex(inviter), hex(asks), hex(invite))))
    }
}

/// What goes in the link.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    invite: [u8; 16],
    address: [u8; 16],
    key: [u8; 32],
}

impl Card {
    /// From a link, alone or inside the message it came in.
    pub fn parse(text: &str) -> Option<Self> {
        let at = text.find(MARK)? + MARK.len();
        let code = text[at..].split_whitespace().next()?.split('&').next()?;
        let bytes: [u8; 64] = B64_URL.decode(code).ok()?.try_into().ok()?;
        Some(Self { invite: bytes[..16].try_into().ok()?, address: bytes[16..32].try_into().ok()?, key: bytes[32..].try_into().ok()? })
    }

    pub fn code(&self) -> String {
        B64_URL.encode([&self.invite[..], &self.address, &self.key].concat())
    }
}

fn invite_token(invite: &[u8; 16]) -> String {
    hex(&mac(invite, "KODA-INVITE-WRITE-V1"))
}

fn invite_cipher(invite: &[u8; 16]) -> LessSafeKey {
    cipher(&mac(invite, "KODA-INVITE-KEY-V1"))
}

/// An invitation of one's own that nobody has answered.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Invite {
    secret: [u8; 16],
    pub until: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Friend {
    /// Their public key, in hexadecimal.
    pub id: String,
    pub name: String,
    /// A small JPEG in base64, or nothing.
    #[serde(default)]
    pub face: String,
    key: [u8; 32],
    address: String,
    /// What this person writes to them with, and what they write here with.
    theirs: String,
    mine: String,
    pub since: u64,
    /// When this was last changed: the newest wins between this person's devices.
    changed: u64,
    #[serde(default)]
    pub muted: bool,
}

impl Friend {
    /// The same on both sides unless someone sits between them.
    pub fn code(&self, me: &Me) -> String {
        let (mut a, mut b) = (hex(&me.public()), self.id.clone());
        if a > b {
            std::mem::swap(&mut a, &mut b);
        }
        let print = digest::digest(&digest::SHA256, format!("KODA-SAFETY-V1|{a}|{b}|{}", hex(&self.key)).as_bytes());
        let groups = print.as_ref().chunks(5).take(4).map(|c| c.iter().fold(0u64, |n, b| n << 8 | u64::from(*b)) % 100_000);
        groups.map(|n| format!("{n:05}")).collect::<Vec<_>>().join(" ")
    }

    fn parcel(&self, sealed: String, at: u64, quiet: bool) -> Parcel {
        Parcel { to: self.id.clone(), address: self.address.clone(), token: self.theirs.clone(), sealed, at, quiet }
    }

    /// The relay's name for the key they write here with.
    pub fn print(&self) -> String {
        print_of(&self.mine)
    }
}

/// Someone who answered an invitation and waits for a yes, or whose yes is waited for.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pending {
    pub friend: Friend,
    pub at: u64,
}

/// What a friend may send.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Word {
    /// Yes to being friends, with what to write to them with.
    Welcome { name: String, face: String, token: String },
    /// Their name or picture changed.
    Profile { name: String, face: String },
    Song { song: RemoteTrackSpec, note: String },
    Music { target: Target, title: String, subtitle: String, image: Option<String>, note: String },
    List { name: String, songs: Vec<RemoteTrackSpec>, note: String },
    /// To a room, by its code.
    Room { code: String },
    /// To a list everyone edits. `was`: the place it had before its key changed. `by`: who sends
    /// it, written by whoever receives it.
    Shared { code: String, name: String, was: Option<String>, #[serde(default)] by: Option<String> },
    /// What they thought of something sent to them: one of the reactions, or a few words.
    Reply { about: String, kind: Option<u8>, text: String },
}

#[derive(Serialize, Deserialize)]
struct Letter {
    id: String,
    at: u64,
    word: Word,
}

#[derive(Serialize, Deserialize)]
struct Hello {
    name: String,
    face: String,
    address: String,
    token: String,
}

/// What this person's devices tell each other.
#[derive(Serialize, Deserialize)]
pub enum Note {
    Invited(Invite),
    Asked(Pending),
    Friend(Friend),
    Gone { id: String, at: u64 },
}

/// What came of a message.
#[derive(Debug, PartialEq)]
pub enum News {
    Request(String),
    /// They said yes.
    Friends(String),
    Word { from: String, id: String, at: u64, word: Word },
    /// Only what is shown of the friends.
    Changed,
}

/// A sealed message on its way to someone's mailbox.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Parcel {
    /// Whom it is for, by their key.
    pub to: String,
    pub address: String,
    pub token: String,
    pub sealed: String,
    at: u64,
    /// Nobody asked for it to be sent: nothing is said if it cannot be.
    pub quiet: bool,
}

/// What has to be told to the relay after a change.
#[derive(Debug, Default, PartialEq)]
pub struct Errands {
    /// Keys that may write from now on, with until when if it is an invitation.
    pub allow: Vec<(String, u64)>,
    pub deny: Vec<String>,
    pub post: Vec<Parcel>,
    /// Sealed, for the other devices.
    pub notes: Vec<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Book {
    pub me: Option<Me>,
    pub friends: Vec<Friend>,
    /// They answered this person's invitation.
    pub requests: Vec<Pending>,
    /// This person answered theirs.
    pub asked: Vec<Pending>,
    invites: Vec<Invite>,
    /// Who was taken away and when, so that an old note does not bring them back.
    gone: Vec<(String, u64)>,
    /// Messages already dealt with.
    seen: Vec<String>,
    /// What waits for a connection. Only of this device.
    pub outbox: Vec<Parcel>,
    pub unsent: Vec<String>,
    denied: Vec<(String, u64)>,
    /// The name and picture the friends have, by their fingerprint.
    #[serde(default)]
    pub told: String,
}

/// Never its keys, not even in a trace.
impl std::fmt::Debug for Book {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Book({} friends)", self.friends.len())
    }
}

fn clean_name(name: &str) -> String {
    let name = sanitize_str(name, MAX_NAME);
    if name.is_empty() { "Alguien".into() } else { name }
}

fn clean_face(face: String) -> String {
    if crate::people::read_face(&face).is_some() { face } else { String::new() }
}

impl Word {
    /// Within limits, or nothing.
    fn clean(self) -> Option<Self> {
        let image = |url: Option<String>| url.map(|u| crate::connect::sanitize_url(&u)).filter(|u| !u.is_empty());
        Some(match self {
            Self::Welcome { name, face, token } => {
                is_hex(&token, 64).then_some(())?;
                Self::Welcome { name: clean_name(&name), face: clean_face(face), token }
            }
            Self::Profile { name, face } => Self::Profile { name: clean_name(&name), face: clean_face(face) },
            Self::Song { song, note } => Self::Song { song: song.sanitized()?, note: crate::people::words(&note) },
            Self::Music { target, title, subtitle, image: url, note } => {
                let id = |id: &str| (1..=128).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b));
                let target = match target {
                    Target::Artist(x) if id(&x) => Target::Artist(x),
                    Target::Album(x) if id(&x) => Target::Album(x),
                    Target::Playlist(x) if id(&x) => Target::Playlist(x),
                    _ => return None,
                };
                let title = sanitize_str(&title, 200);
                (!title.is_empty()).then_some(())?;
                Self::Music { target, title, subtitle: sanitize_str(&subtitle, 200), image: image(url), note: crate::people::words(&note) }
            }
            Self::List { name, songs, note } => {
                let songs: Vec<_> = songs.into_iter().take(MAX_SONGS).filter_map(RemoteTrackSpec::sanitized).collect();
                let name = sanitize_str(&name, 120);
                (!songs.is_empty() && !name.is_empty()).then_some(())?;
                Self::List { name, songs, note: crate::people::words(&note) }
            }
            Self::Reply { about, kind, text } => {
                let (kind, text) = (kind.filter(|k| *k < crate::people::KINDS), crate::people::words(&text));
                (kind.is_some() || !text.is_empty()).then_some(())?;
                Self::Reply { about: crate::people::words(&about), kind, text }
            }
            Self::Room { code } => {
                crate::relay::Invite::parse(&code)?;
                Self::Room { code: code.trim().to_string() }
            }
            // Who sends it is never what the message says.
            Self::Shared { code, name, was, by: _ } => {
                crate::shared::Key::parse(&format!("{}{code}", crate::shared::MARK))?;
                was.as_ref().is_none_or(|w| is_hex(w, 64)).then_some(())?;
                let name = sanitize_str(&name, 120);
                Self::Shared { code, name: if name.is_empty() { "Lista".into() } else { name }, was, by: None }
            }
        })
    }
}

fn about(from: &str, to: &str) -> String {
    format!("KODA-MAIL-V1|{from}|{to}")
}

fn letter(key: &[u8; 32], from: &str, to: &str, word: Word, now: u64) -> Option<String> {
    let letter = Letter { id: hex(&random::<12>()?), at: now, word };
    let text = serde_json::to_vec(&letter).ok().filter(|t| t.len() <= MAX_WORD)?;
    seal(&cipher(key), &about(from, to), &text).ok()
}

impl Book {
    /// This person's identity, made the first time it is needed.
    fn me(&mut self) -> Option<Me> {
        if self.me.is_none() {
            self.me = Me::new();
        }
        self.me.clone()
    }

    pub fn is_empty(&self) -> bool {
        self.friends.is_empty() && self.requests.is_empty() && self.asked.is_empty()
    }

    pub fn friend(&self, id: &str) -> Option<&Friend> {
        self.friends.iter().find(|f| f.id == id)
    }

    fn note(&self, errands: &mut Errands, note: &Note) {
        let Some(me) = &self.me else { return };
        if let Some(sealed) = serde_json::to_vec(note).ok().and_then(|t| seal(&me.own(), "KODA-NOTE-V1", &t).ok()) {
            errands.notes.push(sealed);
        }
    }

    /// Takes note of what has to be told, for when there is a connection.
    pub fn keep(&mut self, errands: &Errands, now: u64) {
        self.outbox.extend(errands.post.iter().cloned());
        self.unsent.extend(errands.notes.iter().cloned());
        self.denied.extend(errands.deny.iter().map(|print| (print.clone(), now)));
    }

    pub fn denied(&self) -> impl Iterator<Item = &String> {
        self.denied.iter().map(|(print, _)| print)
    }

    /// Everything the relay must know, on every connection: it may have forgotten this mailbox.
    pub fn standing(&self, now: u64) -> Vec<(String, u64)> {
        let friends = self.friends.iter().chain(self.asked.iter().map(|p| &p.friend)).map(|f| (f.print(), 0));
        let invites = self.invites.iter().filter(|i| i.until > now).map(|i| (print_of(&invite_token(&i.secret)), i.until * 1000));
        friends.chain(invites).collect()
    }

    /// Forgets what expired.
    pub fn tidy(&mut self, now: u64) -> bool {
        let count = |b: &Self| (b.invites.len(), b.asked.len(), b.requests.len());
        let before = count(self);
        self.invites.retain(|i| i.until > now);
        self.asked.retain(|p| p.at + INVITE_FOR + DAY > now);
        self.requests.retain(|p| p.at + 30 * DAY > now);
        self.gone.retain(|(_, at)| at + 90 * DAY > now);
        self.denied.retain(|(_, at)| at + 90 * DAY > now);
        self.outbox.retain(|p| p.at + INVITE_FOR > now);
        self.unsent.drain(..self.unsent.len().saturating_sub(200));
        before != count(self)
    }

    pub fn invite(&mut self, now: u64) -> Option<(Card, Errands)> {
        let me = self.me()?;
        let invite = Invite { secret: random()?, until: now + INVITE_FOR };
        let mut address = [0; 16];
        for (byte, pair) in address.iter_mut().zip(me.address().as_bytes().chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        }
        let card = Card { invite: invite.secret, address, key: me.public() };
        let mut errands = Errands { allow: vec![(print_of(&invite_token(&invite.secret)), invite.until * 1000)], ..Default::default() };
        self.note(&mut errands, &Note::Invited(invite.clone()));
        self.invites.push(invite);
        if self.invites.len() > MAX_INVITES {
            errands.deny.push(print_of(&invite_token(&self.invites.remove(0).secret)));
        }
        Some((card, errands))
    }

    /// Answers someone's invitation: from here on, it is up to them. `called`: the name in the link.
    pub fn answer(&mut self, card: &Card, called: &str, name: &str, face: &str, now: u64) -> Result<Errands, &'static str> {
        const FAILED: &str = "No se pudo responder a la invitación";
        let me = self.me().ok_or(FAILED)?;
        if card.key == me.public() {
            return Err("Esa invitación es tuya: mándasela a otra persona");
        }
        if self.friends.len() + self.asked.len() >= MAX_FRIENDS {
            return Err("Has llegado al máximo de 200 amigos");
        }
        let key = me.shared(&card.key, &card.key, &me.public(), &card.invite).ok_or("Esa invitación no es válida")?;
        let token = hex(&random::<32>().ok_or(FAILED)?);
        let hello = Hello { name: name.into(), face: face.into(), address: me.address(), token: token.clone() };
        let inner = serde_json::to_vec(&hello).ok().and_then(|t| seal(&cipher(&key), "KODA-HELLO-V1", &t).ok()).ok_or(FAILED)?;
        let outer = seal(&invite_cipher(&card.invite), "KODA-ANSWER-V1", format!("{}{inner}", hex(&me.public())).as_bytes()).map_err(|_| FAILED)?;
        let friend = Friend {
            id: hex(&card.key),
            name: clean_name(called),
            face: String::new(),
            key,
            address: hex(&card.address),
            theirs: invite_token(&card.invite),
            mine: token,
            since: now,
            changed: now,
            muted: false,
        };
        let mut errands = Errands { allow: vec![(friend.print(), 0)], post: vec![friend.parcel(outer, now, false)], ..Default::default() };
        let pending = Pending { friend, at: now };
        self.note(&mut errands, &Note::Asked(pending.clone()));
        self.put_asked(pending);
        Ok(errands)
    }

    fn put_asked(&mut self, pending: Pending) {
        self.asked.retain(|p| p.friend.id != pending.friend.id);
        self.asked.push(pending);
    }

    /// The newest wins; what was taken away later does not come back.
    fn put_friend(&mut self, friend: Friend) -> bool {
        if self.gone.iter().any(|(id, at)| *id == friend.id && *at >= friend.changed) {
            return false;
        }
        self.requests.retain(|p| p.friend.id != friend.id || p.at > friend.changed);
        self.asked.retain(|p| p.friend.id != friend.id || p.at > friend.changed);
        let full = self.friends.len() >= MAX_FRIENDS;
        match self.friends.iter_mut().find(|f| f.id == friend.id) {
            Some(old) if old.changed >= friend.changed => return false,
            Some(old) => *old = friend,
            None if full => return false,
            None => self.friends.push(friend),
        }
        true
    }

    pub fn accept(&mut self, id: &str, name: &str, face: &str, now: u64) -> Option<Errands> {
        let me = self.me.clone()?;
        let at = self.requests.iter().position(|p| p.friend.id == id)?;
        if self.friend(id).is_none() && self.friends.len() >= MAX_FRIENDS {
            return None;
        }
        let mut friend = self.requests[at].friend.clone();
        (friend.since, friend.changed) = (now, now.max(friend.changed + 1));
        let welcome = Word::Welcome { name: name.into(), face: face.into(), token: friend.mine.clone() };
        let sealed = letter(&friend.key, &hex(&me.public()), id, welcome, now)?;
        let mut errands = Errands { allow: vec![(friend.print(), 0)], ..Default::default() };
        // Friends again: what they wrote with before is no longer good.
        errands.deny.extend(self.friend(id).map(Friend::print));
        errands.post.push(friend.parcel(sealed, now, true));
        self.requests.remove(at);
        self.note(&mut errands, &Note::Friend(friend.clone()));
        self.gone.retain(|(gone, _)| gone != id);
        self.put_friend(friend);
        Some(errands)
    }

    /// Takes away a friend, a request or an answer. Nobody is told; they just cannot write any more.
    pub fn remove(&mut self, id: &str, now: u64) -> Errands {
        let mut errands = Errands::default();
        let who = self.friends.iter().chain(self.asked.iter().chain(&self.requests).map(|p| &p.friend)).filter(|f| f.id == id);
        errands.deny = who.map(Friend::print).collect();
        self.forget(id, now);
        self.note(&mut errands, &Note::Gone { id: id.into(), at: now });
        errands
    }

    fn forget(&mut self, id: &str, at: u64) {
        self.friends.retain(|f| f.id != id || f.changed > at);
        self.asked.retain(|p| p.friend.id != id || p.at > at);
        self.requests.retain(|p| p.friend.id != id || p.at > at);
        self.gone.retain(|(gone, _)| gone != id);
        self.gone.push((id.into(), at));
    }

    pub fn mute(&mut self, id: &str, muted: bool, now: u64) -> Errands {
        let mut errands = Errands::default();
        if let Some(friend) = self.friends.iter_mut().find(|f| f.id == id) {
            (friend.muted, friend.changed) = (muted, now.max(friend.changed + 1));
            let note = Note::Friend(friend.clone());
            self.note(&mut errands, &note);
        }
        errands
    }

    /// A message for a friend.
    pub fn write(&self, id: &str, word: Word, now: u64) -> Option<Parcel> {
        let (me, friend) = (self.me.as_ref()?, self.friend(id)?);
        // It does not fit whole: the list goes as far as it does.
        let mut word = word.clean()?;
        loop {
            if let Some(sealed) = letter(&friend.key, &hex(&me.public()), id, word.clone(), now) {
                return Some(friend.parcel(sealed, now, matches!(word, Word::Profile { .. })));
            }
            match &mut word {
                Word::List { songs, .. } if songs.len() > 1 => songs.truncate(songs.len() * 3 / 4),
                _ => return None,
            }
        }
    }

    /// One message of the mailbox. `print`: the relay's name for the key it was written with.
    pub fn received(&mut self, print: &str, sealed: &str, now: u64) -> Option<News> {
        let me = self.me.clone()?;
        if print == "me" {
            let note = serde_json::from_slice(&open(&me.own(), "KODA-NOTE-V1", sealed)?).ok()?;
            return self.heard_note(note, now).then_some(News::Changed);
        }
        if let Some(at) = self.invites.iter().position(|i| print_of(&invite_token(&i.secret)) == print) {
            return self.heard_answer(&me, at, sealed, now);
        }
        let mine = hex(&me.public());
        let friend = self.friends.iter().chain(self.asked.iter().map(|p| &p.friend)).find(|f| f.print() == print)?.clone();
        let letter: Letter = serde_json::from_slice(&open(&cipher(&friend.key), &about(&friend.id, &mine), sealed)?).ok()?;
        // Sent again by the relay, or by someone who kept it.
        if letter.id.len() != 24 || self.seen.contains(&letter.id) || letter.at + MAIL_FOR < now {
            return None;
        }
        self.seen.push(letter.id.clone());
        if self.seen.len() > SEEN {
            self.seen.remove(0);
        }
        // A clock that runs ahead does not put a notice in the future.
        let at = letter.at.min(now);
        let id = friend.id.clone();
        match letter.word.clean()? {
            Word::Welcome { name, face, token } => {
                let pending = self.asked.iter().find(|p| p.friend.print() == print)?.friend.clone();
                self.put_friend(Friend { name, face, theirs: token, since: now, changed: now.max(pending.changed + 1), ..pending }).then_some(News::Friends(id))
            }
            Word::Profile { name, face } => {
                let friend = self.friends.iter_mut().find(|f| f.id == id)?;
                (friend.name, friend.face) = (name, face);
                Some(News::Changed)
            }
            // Until the yes there is nothing else to say.
            word => self.friend(&id).map(|_| News::Word { from: id.clone(), id: letter.id, at, word }),
        }
    }

    fn heard_answer(&mut self, me: &Me, at: usize, sealed: &str, now: u64) -> Option<News> {
        let invite = self.invites[at].clone();
        let outer = String::from_utf8(open(&invite_cipher(&invite.secret), "KODA-ANSWER-V1", sealed)?).ok()?;
        let (id, inner) = outer.split_at_checked(64)?;
        is_hex(id, 64).then_some(())?;
        let mut theirs = [0; 32];
        for (byte, pair) in theirs.iter_mut().zip(id.as_bytes().chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        }
        let key = me.shared(&theirs, &me.public(), &theirs, &invite.secret)?;
        let hello: Hello = serde_json::from_slice(&open(&cipher(&key), "KODA-HELLO-V1", inner)?).ok()?;
        (is_hex(&hello.address, 32) && is_hex(&hello.token, 64) && theirs != me.public()).then_some(())?;
        // For one person: whoever comes later with the same link finds nothing.
        self.invites.remove(at);
        if self.requests.len() >= MAX_REQUESTS || invite.until < now {
            return None;
        }
        let friend = Friend {
            id: id.into(),
            name: clean_name(&hello.name),
            face: clean_face(hello.face),
            // The same on all of this person's devices without telling each other.
            mine: hex(&mac(&key, "KODA-FRIEND-WRITE-V1")),
            key,
            address: hello.address,
            theirs: hello.token,
            since: now,
            changed: now,
            muted: false,
        };
        self.requests.retain(|p| p.friend.id != id);
        self.requests.push(Pending { friend, at: now });
        Some(News::Request(id.into()))
    }

    fn heard_note(&mut self, note: Note, now: u64) -> bool {
        match note {
            Note::Invited(invite) => {
                if invite.until > now && !self.invites.contains(&invite) {
                    self.invites.push(invite);
                }
                false
            }
            Note::Asked(pending) => {
                let known = self.asked.contains(&pending) || self.friend(&pending.friend.id).is_some_and(|f| f.changed >= pending.at);
                if !known {
                    self.put_asked(pending);
                }
                !known
            }
            Note::Friend(friend) => self.put_friend(friend),
            Note::Gone { id, at } => {
                let known = self.gone.iter().any(|(gone, when)| *gone == id && *when >= at);
                if !known {
                    self.forget(&id, at);
                }
                !known
            }
        }
    }

    /// For another device of the same person: without what only this one has to do.
    pub fn for_another(&self) -> Self {
        Self { outbox: Vec::new(), unsent: Vec::new(), denied: Vec::new(), ..self.clone() }
    }

    /// The friends as text that only opens with a password, to keep anywhere.
    pub fn export(&self, password: &str) -> Option<String> {
        let salt = random::<16>()?;
        let mut book = self.for_another();
        // Pictures come back on their own, and make the text enormous.
        book.friends.iter_mut().chain(book.asked.iter_mut().chain(&mut book.requests).map(|p| &mut p.friend)).for_each(|f| f.face.clear());
        let sealed = seal(&cipher(&stretch(password, &salt)), "KODA-COPY-V1", &serde_json::to_vec(&book).ok()?).ok()?;
        Some(format!("{COPY}{}.{sealed}", hex(&salt)))
    }

    /// Slow on purpose (`stretch`): not for the window's thread.
    pub fn import(text: &str, password: &str) -> Option<Self> {
        let text: String = text[text.find(COPY)? + COPY.len()..].split_whitespace().next()?.into();
        let (salt, sealed) = text.split_once('.').filter(|(salt, _)| is_hex(salt, 32))?;
        let mut bytes = [0; 16];
        for (byte, pair) in bytes.iter_mut().zip(salt.as_bytes().chunks(2)) {
            *byte = u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()?;
        }
        serde_json::from_slice(&open(&cipher(&stretch(password, &bytes)), "KODA-COPY-V1", sealed)?).ok()
    }

    /// What another device of the same person has. `false`: it is another person, and both have
    /// friends already: nothing is mixed.
    pub fn join(&mut self, other: Self) -> bool {
        let Some(them) = &other.me else { return true };
        if self.me.as_ref() != Some(them) {
            if !self.is_empty() {
                return other.is_empty();
            }
            *self = other;
            return true;
        }
        for (id, at) in other.gone {
            if !self.gone.iter().any(|(gone, when)| *gone == id && *when >= at) {
                self.forget(&id, at);
            }
        }
        for friend in other.friends {
            self.put_friend(friend);
        }
        for pending in other.asked {
            if self.friend(&pending.friend.id).is_none() && !self.asked.iter().any(|p| p.friend.id == pending.friend.id) {
                self.asked.push(pending);
            }
        }
        for pending in other.requests {
            if self.friend(&pending.friend.id).is_none() && !self.requests.iter().any(|p| p.friend.id == pending.friend.id) {
                self.requests.push(pending);
            }
        }
        for invite in other.invites {
            if !self.invites.contains(&invite) {
                self.invites.push(invite);
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_800_000_000;

    /// Delivers what one person posts to the other, as the relay would.
    fn deliver(errands: &Errands, to: &mut Book) -> Vec<Option<News>> {
        errands.post.iter().map(|p| to.received(&print_of(&p.token), &p.sealed, NOW)).collect()
    }

    fn friends() -> (Book, Book) {
        let (mut ana, mut luis) = (Book::default(), Book::default());
        let (card, _) = ana.invite(NOW).unwrap();
        let card = Card::parse(&format!("Únete: https://example.com/amigo#{}&n=QW5h ya", card.code())).unwrap();
        let hello = luis.answer(&card, "Ana", "Luis", "", NOW).unwrap();
        let id = hex(&luis.me.as_ref().unwrap().public());
        assert_eq!(deliver(&hello, &mut ana), [Some(News::Request(id.clone()))]);
        assert!(ana.friends.is_empty() && luis.friends.is_empty());
        let yes = ana.accept(&id, "Ana", "", NOW).unwrap();
        assert!(matches!(deliver(&yes, &mut luis)[..], [Some(News::Friends(_))]));
        (ana, luis)
    }

    fn song() -> Word {
        Word::Song { song: RemoteTrackSpec { title: "Peaje".into(), ..Default::default() }, note: "Óyela".into() }
    }

    #[test]
    fn two_people_become_friends_and_write_to_each_other() {
        let (mut ana, mut luis) = friends();
        assert_eq!((ana.friends[0].name.as_str(), luis.friends[0].name.as_str()), ("Luis", "Ana"));
        assert!(ana.requests.is_empty() && luis.asked.is_empty() && ana.invites.is_empty());
        let code = ana.friends[0].code(ana.me.as_ref().unwrap());
        assert_eq!(code, luis.friends[0].code(luis.me.as_ref().unwrap()));
        assert_eq!(code.len(), 23);
        for (from, to) in [(0, 1), (1, 0)] {
            let mut both = [&mut ana, &mut luis];
            let Parcel { address, token, sealed, .. } = both[from].write(&both[from].friends[0].id.clone(), song(), NOW).unwrap();
            assert_eq!(address, both[to].me.as_ref().unwrap().address());
            // The key it is written with is one the other allowed.
            assert!(both[to].standing(NOW).contains(&(print_of(&token), 0)));
            assert!(matches!(both[to].received(&print_of(&token), &sealed, NOW), Some(News::Word { word: Word::Song { .. }, .. })));
            // The same message twice counts once.
            assert_eq!(both[to].received(&print_of(&token), &sealed, NOW), None);
        }
    }

    #[test]
    fn an_invitation_is_for_one_person() {
        let (mut ana, mut luis, mut eva) = (Book::default(), Book::default(), Book::default());
        let (card, _) = ana.invite(NOW).unwrap();
        assert!(ana.answer(&card, "", "Ana", "", NOW).is_err());
        let (first, second) = (luis.answer(&card, "", "Luis", "", NOW).unwrap(), eva.answer(&card, "", "Eva", "", NOW).unwrap());
        assert!(deliver(&first, &mut ana)[0].is_some());
        assert_eq!(deliver(&second, &mut ana), [None]);
        assert_eq!(ana.requests.len(), 1);
        for bad in ["", "amigo#", "amigo#AAAA", "jam#AAAA", &format!("amigo#{}", &card.code()[1..])] {
            assert!(Card::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn nobody_writes_as_another_nor_reads_what_is_not_theirs() {
        let (mut ana, luis) = friends();
        let Parcel { token, sealed, .. } = luis.write(&luis.friends[0].id, song(), NOW).unwrap();
        // The relay moves it to another key, changes it, or keeps it for months.
        assert_eq!(ana.received(&print_of("other"), &sealed, NOW), None);
        assert_eq!(ana.received("me", &sealed, NOW), None);
        let mut cut = sealed.clone();
        cut.replace_range(20..21, if &sealed[20..21] == "A" { "B" } else { "A" });
        assert_eq!(ana.received(&print_of(&token), &cut, NOW), None);
        assert_eq!(ana.received(&print_of(&token), &sealed, NOW + MAIL_FOR + 1), None);
        // What Ana writes does not come back as if Luis had written it.
        let Parcel { sealed: own, .. } = ana.write(&ana.friends[0].id, song(), NOW).unwrap();
        assert_eq!(ana.received(&print_of(&token), &own, NOW), None);
        // Keys that give the same result to anybody.
        let mut eva = Book::default();
        assert!(eva.answer(&Card { invite: [1; 16], address: [2; 16], key: [0; 32] }, "", "Eva", "", NOW).is_err());
    }

    #[test]
    fn someone_taken_away_cannot_write_and_does_not_come_back() {
        let (mut ana, luis) = friends();
        let old = ana.clone();
        let id = ana.friends[0].id.clone();
        let Parcel { token, sealed, .. } = luis.write(&luis.friends[0].id, song(), NOW).unwrap();
        let errands = ana.remove(&id, NOW + 1);
        assert_eq!(errands.deny, [print_of(&token)]);
        assert_eq!(ana.received(&print_of(&token), &sealed, NOW + 1), None);
        // Another device that had not heard.
        assert!(ana.join(old.clone()));
        assert!(ana.friends.is_empty());
        let mut phone = old;
        assert_eq!(phone.received("me", &errands.notes[0], NOW + 2), Some(News::Changed));
        assert!(phone.friends.is_empty());
    }

    #[test]
    fn the_devices_of_one_person_agree() {
        let mut pc = Book::default();
        pc.invite(NOW).unwrap();
        let mut phone = Book::default();
        assert!(phone.join(pc.clone()));
        let (card, invited) = pc.invite(NOW).unwrap();
        phone.received("me", &invited.notes[0], NOW);
        let mut luis = Book::default();
        let hello = luis.answer(&card, "", "Luis", "", NOW).unwrap();
        for device in [&mut pc, &mut phone] {
            assert!(matches!(deliver(&hello, device)[0], Some(News::Request(_))));
        }
        let id = phone.requests[0].friend.id.clone();
        let yes = phone.accept(&id, "Ana", "", NOW).unwrap();
        assert_eq!(pc.received("me", &yes.notes[0], NOW), Some(News::Changed));
        assert_eq!(pc.friends, phone.friends);
        assert!(pc.requests.is_empty());
        // Someone else's Koda is not mixed in.
        let (mut other, _) = friends();
        assert!(!other.join(pc));
    }

    #[test]
    fn a_copy_opens_only_with_its_password() {
        let (ana, _) = friends();
        let copy = ana.export("nubes de abril").unwrap();
        assert!(!copy.contains("Luis"));
        assert!(Book::import(&copy, "nubes de mayo").is_none());
        let mut fresh = Book::default();
        assert!(fresh.join(Book::import(&format!("Mi copia: {copy} fin"), "nubes de abril").unwrap()));
        assert_eq!(fresh.friends, ana.friends);
        assert!(fresh.me == ana.me && Book::import("koda-amigos:zz.AA", "x").is_none());
    }

    #[test]
    fn what_arrives_is_left_within_limits() {
        let (mut ana, luis) = friends();
        let id = luis.friends[0].id.clone();
        // Sealed by a Koda that checks nothing.
        let (key, from, print) = (luis.friends[0].key, ana.friends[0].id.clone(), ana.friends[0].print());
        let mut hear = |word| {
            let sealed = letter(&key, &from, &id, word, NOW)?;
            match ana.received(&print, &sealed, NOW)? {
                News::Word { word, .. } => Some(word),
                _ => None,
            }
        };
        let list = |n| Word::List { name: "Viaje".into(), songs: vec![RemoteTrackSpec { title: "x".into(), ..Default::default() }; n], note: String::new() };
        let Some(Word::List { songs, .. }) = hear(list(300)) else { panic!("no list") };
        assert_eq!(songs.len(), MAX_SONGS);
        assert!(hear(list(0)).is_none());
        assert!(hear(Word::Room { code: "hola".into() }).is_none());
        let bad = Word::Music { target: Target::Album("../x".into()), title: "x".into(), subtitle: String::new(), image: None, note: String::new() };
        assert!(hear(bad).is_none());
        let reply = |kind, text: &str| Word::Reply { about: "Peaje".into(), kind, text: text.into() };
        assert_eq!(hear(reply(Some(1), "")), Some(reply(Some(1), "")));
        assert_eq!(hear(reply(Some(99), "¡Temazo!\n")), Some(reply(None, "¡Temazo!")));
        assert!(hear(reply(Some(99), " \u{202e}")).is_none());
        // Out of the blue: it answers nothing.
        let hello = Word::Reply { about: String::new(), kind: None, text: "¿Vienes a la radio?".into() };
        assert_eq!(hear(hello.clone()), Some(hello));
        // A long list goes as far as it fits.
        let long = RemoteTrackSpec { title: "ñ".repeat(400), artist: "ñ".repeat(400), album: "ñ".repeat(400), ..Default::default() };
        let Parcel { sealed, .. } = luis.write(&id, Word::List { name: "Viaje".into(), songs: vec![long; 90], note: String::new() }, NOW).unwrap();
        assert!(sealed.len() < 64 * 1024);
        assert!(matches!(ana.received(&print, &sealed, NOW), Some(News::Word { word: Word::List { .. }, .. })));
    }
}
