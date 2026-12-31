//! «Tu Koda»: a copy of everything the user made in Koda, kept on Koda's server to have it back on
//! another device. It is sealed here with a key only the user has (twelve words, or a code to
//! scan): the server never sees the key, nor what is inside, nor whose it is. Whoever loses the
//! words and every device loses the copy: nobody can open it for them.

use std::io::{Read, Write};
use std::time::Duration;

use bip39::{Language, Mnemonic};
use flate2::{read::DeflateDecoder, write::DeflateEncoder, Compression};
use ring::aead::{LessSafeKey, UnboundKey, CHACHA20_POLY1305};
use serde::{Deserialize, Serialize};

use crate::friends::Book;
use crate::relay::{hex, mac, open, seal};

/// What a code to scan begins with. It is only taken from Koda's own camera, never from a link.
pub const CODE: &str = "koda-copia:";
const ABOUT: &str = "KODA-TU-KODA-V1";
/// Every copy is filled up to a multiple of this: its size says little about what is inside.
const STEP: usize = 32 * 1024;
/// Neither written nor accepted when it is bigger, before and after making it small.
const MAX_OPEN: usize = 48 * 1024 * 1024;
const MAX_SEALED: usize = 6 * 1024 * 1024;

/// The user's key: 128 bits at random.
#[derive(Clone, PartialEq)]
pub struct Key([u8; 16]);

impl Key {
    pub fn new() -> Option<Self> {
        let mut bytes = [0; 16];
        ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut bytes).ok()?;
        Some(Self(bytes))
    }

    pub fn from_bytes(bytes: &[u8]) -> Option<Self> {
        bytes.try_into().ok().map(Self)
    }

    pub fn bytes(&self) -> &[u8; 16] {
        &self.0
    }

    /// Twelve words, the last with a check on the others.
    pub fn words(&self) -> Vec<&'static str> {
        Mnemonic::from_entropy_in(Language::Spanish, &self.0).map(|m| m.words().collect()).unwrap_or_default()
    }

    pub fn code(&self) -> String {
        format!("{CODE}{}", hex(&self.0))
    }

    /// The words as anyone would type them (capitals, no accents, numbered, only the first four
    /// letters of each), or the code.
    pub fn read(text: &str) -> Result<Self, String> {
        if let Some(code) = text.trim().strip_prefix(CODE) {
            let bytes: Option<Vec<u8>> = (code.len() == 32 && code.bytes().all(|b| b.is_ascii_hexdigit()))
                .then(|| (0..16).map(|i| u8::from_str_radix(&code[i * 2..i * 2 + 2], 16).ok()).collect())
                .flatten();
            return bytes.and_then(|b| Self::from_bytes(&b)).ok_or_else(|| "Ese código está incompleto".into());
        }
        let list = Language::Spanish.word_list();
        let start = |word: &str| word.chars().take(4).collect::<String>();
        let mut words = Vec::new();
        for typed in text.split(|c: char| !c.is_alphabetic() && !('\u{300}'..='\u{36f}').contains(&c)).filter(|w| !w.is_empty()) {
            let plain = plain(typed);
            let known = list.iter().find(|w| self::plain(w) == plain).or_else(|| {
                // The first four letters tell them all apart.
                let mut like = list.iter().filter(|w| plain.chars().count() >= 4 && start(&self::plain(w)) == start(&plain) && self::plain(w).starts_with(&plain));
                like.next().filter(|_| like.next().is_none())
            });
            words.push(*known.ok_or_else(|| format!("«{typed}» no es una de las palabras. Revisa cómo está escrita"))?);
        }
        if words.len() != 12 {
            return Err(format!("Son 12 palabras y hay {}", words.len()));
        }
        let mnemonic = Mnemonic::parse_in_normalized(Language::Spanish, &words.join(" ")).map_err(|_| "Alguna palabra no es esa, o no están en su orden")?;
        Self::from_bytes(&mnemonic.to_entropy()).ok_or_else(|| "Son 12 palabras".into())
    }

    /// What the server asks for to read or write the copy. It says nothing about `cipher`.
    fn secret(&self) -> String {
        hex(&mac(&self.0, "koda tu koda: address v1"))
    }

    fn address(&self) -> String {
        hex(ring::digest::digest(&ring::digest::SHA256, self.secret().as_bytes()).as_ref())
    }

    fn cipher(&self) -> LessSafeKey {
        LessSafeKey::new(UnboundKey::new(&CHACHA20_POLY1305, &mac(&self.0, "koda tu koda: seal v1")).expect("32 bytes"))
    }
}

/// Without accents nor capitals.
fn plain(word: &str) -> String {
    word.to_lowercase()
        .chars()
        .filter(|c| !('\u{300}'..='\u{36f}').contains(c))
        .map(|c| match c {
            'á' => 'a',
            'é' => 'e',
            'í' => 'i',
            'ó' => 'o',
            'ú' | 'ü' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// What goes in a copy. Never the songs, nor the session of any account, nor paired devices.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Contents {
    /// The files of `backup`, in its own format.
    pub files: String,
    pub friends: Book,
    /// The device it was made on, to tell the user.
    pub device: String,
    pub photo: Option<String>,
    /// The keys of the lists shared with friends.
    pub lists: Vec<crate::shared_ui::Kept>,
    /// Those of the community lists.
    #[serde(default)]
    pub commons: Vec<crate::community::Kept>,
}

pub fn pack(key: &Key, contents: &Contents) -> Result<String, String> {
    let json = serde_json::to_vec(contents).map_err(|e| e.to_string())?;
    if json.len() > MAX_OPEN {
        return Err("Tu Koda es demasiado grande para la copia".into());
    }
    let mut small = DeflateEncoder::new(Vec::new(), Compression::default());
    small.write_all(&json).map_err(|e| e.to_string())?;
    let small = small.finish().map_err(|e| e.to_string())?;
    let mut bytes = (small.len() as u32).to_le_bytes().to_vec();
    bytes.extend(small);
    bytes.resize(bytes.len().next_multiple_of(STEP), 0);
    let sealed = seal(&key.cipher(), ABOUT, &bytes)?;
    if sealed.len() > MAX_SEALED {
        return Err("Tu Koda es demasiado grande para la copia".into());
    }
    Ok(sealed)
}

pub fn unpack(key: &Key, sealed: &str) -> Option<Contents> {
    let bytes = open(&key.cipher(), ABOUT, sealed)?;
    let len = u32::from_le_bytes(bytes.get(..4)?.try_into().ok()?) as usize;
    let mut json = Vec::new();
    DeflateDecoder::new(bytes.get(4..4usize.checked_add(len)?)?).take(MAX_OPEN as u64 + 1).read_to_end(&mut json).ok()?;
    if json.len() > MAX_OPEN {
        return None;
    }
    serde_json::from_slice(&json).ok()
}

/// One of the copies the server keeps: the last one of each day and device, a few.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub struct Kept {
    pub n: u64,
    /// Unix milliseconds, by the server's clock.
    pub at: u64,
    pub device: String,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    /// There is no copy with that key.
    None,
    /// Another device keeps it now.
    Other,
    TooBig,
    /// Without network, or too often.
    Later,
}

/// The server's place for one key. Everything here blocks: not for the window's thread.
pub struct Place {
    url: String,
    secret: String,
    agent: ureq::Agent,
}

impl Place {
    pub fn of(server: &str, key: &Key) -> Self {
        Self {
            url: format!("{}/copy/{}", server.trim_end_matches('/').replacen("ws", "http", 1), key.address()),
            secret: key.secret(),
            agent: ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(90))).https_only(server.starts_with("wss")).build().into(),
        }
    }

    pub fn list(&self) -> Result<Vec<Kept>, Refused> {
        let mut answer = self.agent.get(&self.url).header("X-Koda-Copy", &self.secret).call().map_err(why)?;
        let text = answer.body_mut().with_config().limit(64 * 1024).read_to_string().map_err(|_| Refused::Later)?;
        serde_json::from_str(&text).map_err(|_| Refused::Later)
    }

    pub fn read(&self, n: u64) -> Result<String, Refused> {
        let mut answer = self.agent.get(format!("{}?n={n}", self.url)).header("X-Koda-Copy", &self.secret).call().map_err(why)?;
        answer.body_mut().with_config().limit(MAX_SEALED as u64 + 1).read_to_string().map_err(|_| Refused::Later)
    }

    /// `take`: this device keeps the copy from now on, whoever kept it before.
    pub fn write(&self, sealed: &str, device: &str, take: bool) -> Result<(), Refused> {
        self.agent
            .put(&self.url)
            .header("X-Koda-Copy", &self.secret)
            .header("X-Koda-Device", device)
            .header("X-Koda-Take", if take { "1" } else { "0" })
            .send(sealed)
            .map(|_| ())
            .map_err(why)
    }

    pub fn erase(&self) -> Result<(), Refused> {
        self.agent.delete(&self.url).header("X-Koda-Copy", &self.secret).call().map(|_| ()).map_err(why)
    }
}

fn why(error: ureq::Error) -> Refused {
    match error {
        ureq::Error::StatusCode(404) => Refused::None,
        ureq::Error::StatusCode(409) => Refused::Other,
        ureq::Error::StatusCode(413) => Refused::TooBig,
        _ => Refused::Later,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn some() -> Contents {
        Contents { files: "{\"koda\":1}".repeat(9000), device: "Pixel".into(), ..Default::default() }
    }

    #[test]
    fn the_key_comes_back_from_what_people_type() {
        for _ in 0..200 {
            let key = Key::new().unwrap();
            let words = key.words();
            assert_eq!(words.len(), 12);
            let said = words.join(" ");
            let mut ways = vec![said.clone(), said.to_uppercase(), plain(&said), key.code(), format!("  {}\n", key.code())];
            ways.push(words.iter().enumerate().map(|(i, w)| format!("{}. {w}\n", i + 1)).collect());
            ways.push(words.iter().map(|w| plain(w).chars().take(4).collect::<String>()).collect::<Vec<_>>().join(", "));
            for way in ways {
                assert!(Key::read(&way).is_ok_and(|k| k == key), "{way}");
            }
        }
    }

    #[test]
    fn a_wrong_key_says_what_is_wrong() {
        let key = Key::from_bytes(&[7; 16]).unwrap();
        let mut words = key.words();
        assert!(Key::read(&words[..11].join(" ")).is_err_and(|e| e.contains("hay 11")));
        words[3] = "kodaaa";
        assert!(Key::read(&words.join(" ")).is_err_and(|e| e.contains("kodaaa")));
        for bad in ["", "koda-copia:", "koda-copia:00", "koda-copia:zz000000000000000000000000000000", "koda-copia:ññññññññññññññññ", "koda-copia:+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1+1"] {
            assert!(Key::read(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn only_its_key_opens_a_copy() {
        let (key, other) = (Key::new().unwrap(), Key::new().unwrap());
        let sealed = pack(&key, &some()).unwrap();
        assert_eq!(unpack(&key, &sealed).unwrap().files, some().files);
        assert!(unpack(&other, &sealed).is_none());
        assert!(!sealed.contains("Pixel"));
        // The same thing never looks the same twice, and its size is a round one.
        assert_ne!(sealed, pack(&key, &some()).unwrap());
        assert_eq!(sealed.len(), pack(&key, &Contents::default()).unwrap().len());
        for at in [0, sealed.len() / 2, sealed.len() - 8] {
            let mut bad = sealed.clone().into_bytes();
            bad[at] = if bad[at] == b'A' { b'B' } else { b'A' };
            assert!(unpack(&key, &String::from_utf8(bad).unwrap()).is_none());
        }
        for bad in ["", "QUJD", "*"] {
            assert!(unpack(&key, bad).is_none());
        }
    }

    #[test]
    fn what_the_server_sees_does_not_give_the_key_away() {
        let key = Key::from_bytes(&[9; 16]).unwrap();
        let seal = hex(&mac(&key.0, "koda tu koda: seal v1"));
        assert_ne!(key.secret(), seal);
        assert_ne!(key.address(), key.secret());
        assert!(![key.secret(), key.address()].iter().any(|t| t.contains(&hex(&key.0))));
    }

    /// Against a real relay: `KODA_RELAY=ws://127.0.0.1:8787`.
    #[test]
    #[ignore]
    fn a_copy_goes_and_comes_back() {
        let server = std::env::var("KODA_RELAY").unwrap();
        let key = Key::new().unwrap();
        let place = Place::of(&server, &key);
        assert_eq!(place.list(), Err(Refused::None));
        place.write(&pack(&key, &some()).unwrap(), "0123456789abcdef", false).unwrap();
        // The new phone, which only has the words.
        let key = Key::read(&key.words().join(" ")).unwrap();
        let place = Place::of(&server, &key);
        let kept = place.list().unwrap();
        assert_eq!(unpack(&key, &place.read(kept[0].n).unwrap()).unwrap().device, "Pixel");
        let mine = pack(&key, &Contents::default()).unwrap();
        assert_eq!(place.write(&mine, "fedcba9876543210", false), Err(Refused::Other));
        place.write(&mine, "fedcba9876543210", true).unwrap();
        assert_eq!(place.write(&mine, "0123456789abcdef", false), Err(Refused::Other));
        place.erase().unwrap();
        assert_eq!(place.list(), Err(Refused::None));
    }
}
