//! A room on Koda's relay (`server/`): the connection, its encryption and the common clock. The
//! relay only passes messages on. The key is in the link, after the `#`, and never reaches it.

use std::io::ErrorKind;
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use base64::Engine as _;
use base64::engine::general_purpose::{STANDARD as B64, URL_SAFE_NO_PAD as B64_URL};
use ring::aead::{Aad, CHACHA20_POLY1305, LessSafeKey, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};
use ring::{digest, hmac};
use serde::Deserialize;
use tungstenite::protocol::WebSocketConfig;
use tungstenite::stream::MaybeTlsStream;
use tungstenite::{ClientRequestBuilder, Error as WsError, HandshakeError, Message, WebSocket};

use crate::jam::ClockOffset;

/// The invitation to a room: whoever has it can enter and read.
#[derive(Clone, PartialEq)]
pub struct Invite([u8; 32]);

impl Invite {
    pub fn new() -> Result<Self, String> {
        let mut secret = [0; 32];
        SystemRandom::new().fill(&mut secret).map_err(|_| "El sistema no dio números al azar")?;
        Ok(Self(secret))
    }

    /// From a whole link or only its code.
    pub fn parse(text: &str) -> Option<Self> {
        // What may follow the key (who invites) is not part of it.
        let code = text.trim().rsplit('#').next()?.split('&').next()?;
        Some(Self(B64_URL.decode(code).ok()?.try_into().ok()?))
    }

    /// What goes after the `#` of the link.
    pub fn code(&self) -> String {
        B64_URL.encode(self.0)
    }

    fn derive(&self, what: &str) -> [u8; 32] {
        mac(&self.0, what)
    }

    /// The room's name for the relay. The key cannot be worked out from it.
    fn room(&self) -> String {
        hex(&self.derive("KODA-ROOM-ID-V1"))
    }

    fn cipher(&self) -> LessSafeKey {
        let key = UnboundKey::new(&CHACHA20_POLY1305, &self.derive("KODA-ROOM-KEY-V1")).expect("32 bytes");
        LessSafeKey::new(key)
    }
}

pub(crate) fn mac(key: &[u8], what: &str) -> [u8; 32] {
    hmac::sign(&hmac::Key::new(hmac::HMAC_SHA256, key), what.as_bytes()).as_ref().try_into().expect("32 bytes")
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `about` ties the text to its room, its kind and who wrote it: the relay cannot pass one off as another.
pub(crate) fn seal(cipher: &LessSafeKey, about: &str, text: &[u8]) -> Result<String, String> {
    let mut nonce = [0; 12];
    SystemRandom::new().fill(&mut nonce).map_err(|_| "El sistema no dio números al azar")?;
    let mut sealed = text.to_vec();
    cipher
        .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(about.as_bytes()), &mut sealed)
        .map_err(|_| "No se pudo cifrar")?;
    Ok(B64.encode([&nonce[..], &sealed].concat()))
}

pub(crate) fn open(cipher: &LessSafeKey, about: &str, sealed: &str) -> Option<Vec<u8>> {
    let mut bytes = B64.decode(sealed).ok()?;
    let nonce: [u8; 12] = bytes.get(..12)?.try_into().ok()?;
    let text = cipher.open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from(about.as_bytes()), &mut bytes[12..]).ok()?;
    Some(text.to_vec())
}

/// Connects to the relay. Reading gives up after `turn`. `Err(Some)`: it answered with that status.
pub(crate) fn dial(url: &str, headers: &[(&str, &str)], turn: Duration) -> Result<Socket, Option<u16>> {
    let uri: tungstenite::http::Uri = url.parse().map_err(|_| None)?;
    let host = uri.host().ok_or(None)?.to_string();
    let port = uri.port_u16().unwrap_or(if uri.scheme_str() == Some("ws") { 80 } else { 443 });
    let stream = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|_| None)?
        .find_map(|addr| TcpStream::connect_timeout(&addr, Duration::from_secs(6)).ok())
        .ok_or(None)?;
    let _ = stream.set_nodelay(true);
    let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(10)));
    let request = headers.iter().fold(ClientRequestBuilder::new(uri), |r, (name, value)| r.with_header(*name, *value));
    let config = WebSocketConfig::default().max_message_size(Some(1 << 20)).max_frame_size(Some(1 << 20));
    let (socket, _) = tungstenite::client_tls_with_config(request, stream, Some(config), None).map_err(|e| match e {
        HandshakeError::Failure(WsError::Http(answer)) => Some(answer.status().as_u16()),
        _ => None,
    })?;
    let (MaybeTlsStream::Plain(tcp) | MaybeTlsStream::Rustls(rustls::StreamOwned { sock: tcp, .. })) = socket.get_ref() else {
        return Err(None);
    };
    tcp.set_read_timeout(Some(turn)).map_err(|_| None)?;
    Ok(socket)
}

/// Seconds on a clock that nobody sets or corrects, unlike the system's.
pub fn now() -> f64 {
    static START: LazyLock<Instant> = LazyLock::new(Instant::now);
    START.elapsed().as_secs_f64()
}

#[derive(Clone, Debug, PartialEq)]
pub enum Why {
    /// Whoever leads closed the room.
    Ended,
    PutOut,
    Full,
    /// This same Koda entered from another window.
    Elsewhere,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// In the room (again, if the network was lost). People are fingerprints.
    Here { me: String, leader: String, people: Vec<String>, state: Option<Vec<u8>> },
    Came(String),
    Left(String),
    Leader(String),
    Said { from: String, text: Vec<u8> },
    State(Vec<u8>),
    /// No network: it goes on trying by itself.
    Lost,
    /// Over; it will not try again.
    Out(Why),
}

enum Order {
    All(Vec<u8>),
    To(String, Vec<u8>),
    Keep(Vec<u8>),
    Kick(String),
    Stay,
    Mods(Vec<String>),
    End,
}

/// Being in a room. Leaves when dropped.
pub struct Relay {
    orders: mpsc::Sender<Order>,
    stop: Arc<AtomicBool>,
    clock: Arc<Mutex<ClockOffset>>,
}

impl Relay {
    /// `server`: `wss://…`. `device`: this Koda's secret; each room sees a different person in it, so
    /// the relay cannot follow anyone from room to room. `tell` is called from another thread.
    pub fn enter(server: &str, invite: &Invite, device: &[u8; 32], tell: impl Fn(Event) + Send + 'static) -> Self {
        let (orders, inbox) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let clock = Arc::new(Mutex::new(ClockOffset::default()));
        let room = invite.room();
        let secret = hex(&mac(device, &format!("KODA-ROOM-ME-V1:{room}")));
        let line = Line {
            url: format!("{}/room/{room}", server.trim_end_matches('/')),
            me: hex(digest::digest(&digest::SHA256, secret.as_bytes()).as_ref())[..16].to_string(),
            secret,
            room,
            cipher: invite.cipher(),
            clock: clock.clone(),
            stop: stop.clone(),
            tell: Box::new(tell),
        };
        std::thread::Builder::new().name("koda-relay".into()).spawn(move || line.stay(inbox)).ok();
        Self { orders, stop, clock }
    }

    /// To everyone else in the room.
    pub fn say(&self, text: Vec<u8>) {
        let _ = self.orders.send(Order::All(text));
    }

    pub fn say_to(&self, who: &str, text: Vec<u8>) {
        let _ = self.orders.send(Order::To(who.into(), text));
    }

    /// The state of the room, for those here and those to come. Only counts from whoever leads.
    pub fn keep(&self, text: Vec<u8>) {
        let _ = self.orders.send(Order::Keep(text));
    }

    pub fn put_out(&self, who: &str) {
        let _ = self.orders.send(Order::Kick(who.into()));
    }

    /// The room is a radio: it is not forgotten when it is left empty. Only counts from its maker.
    pub fn stay(&self) {
        let _ = self.orders.send(Order::Stay);
    }

    /// Who else may put someone out of this radio. Only counts from its maker.
    pub fn mods(&self, who: Vec<String>) {
        let _ = self.orders.send(Order::Mods(who));
    }

    /// Closes the room for everyone.
    pub fn end(&self) {
        let _ = self.orders.send(Order::End);
    }

    /// The common time (the relay's, in seconds). `None` until it is known.
    pub fn time(&self) -> Option<f64> {
        self.clock.lock().ok()?.theirs(now())
    }
}

impl Drop for Relay {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// What the relay says.
#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum Heard {
    Hi { leader: String, people: Vec<String>, kept: Option<String> },
    In { p: String },
    Out { p: String },
    Leader { p: String },
    Msg { p: String, d: String },
    Kept { d: String },
    Time { c: f64, now: f64 },
    Again,
    #[serde(other)]
    Unknown,
}

pub(crate) type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

struct Line {
    url: String,
    room: String,
    secret: String,
    me: String,
    cipher: LessSafeKey,
    clock: Arc<Mutex<ClockOffset>>,
    stop: Arc<AtomicBool>,
    tell: Box<dyn Fn(Event) + Send>,
}

impl Line {
    /// How often it looks whether there is something to send.
    const TURN: Duration = Duration::from_millis(80);
    const PING: Duration = Duration::from_secs(25);
    /// Without a word (not even the answer to a ping) for this long, the network is gone.
    const SILENCE: Duration = Duration::from_secs(60);
    const ASK_TIME: Duration = Duration::from_secs(180);

    fn stay(&self, inbox: mpsc::Receiver<Order>) {
        let mut wait = 1;
        while !self.stop.load(Ordering::Relaxed) {
            let started = Instant::now();
            match self.connect() {
                Ok(mut socket) => {
                    let end = self.talk(&mut socket, &inbox);
                    let _ = socket.close(None);
                    let _ = socket.flush();
                    if let Some(why) = end {
                        return (self.tell)(Event::Out(why));
                    }
                }
                Err(Some(why)) => return (self.tell)(Event::Out(why)),
                Err(None) => {}
            }
            if self.stop.load(Ordering::Relaxed) {
                return;
            }
            (self.tell)(Event::Lost);
            if started.elapsed() > Self::SILENCE {
                wait = 1;
            }
            // Not all at the same second, if it was the relay that fell.
            let mut spread = [0];
            let _ = SystemRandom::new().fill(&mut spread);
            let until = Instant::now() + Duration::from_millis(wait * 1000 + u64::from(spread[0]) * 4);
            while Instant::now() < until && !self.stop.load(Ordering::Relaxed) {
                std::thread::sleep(Self::TURN);
            }
            wait = (wait * 2).min(30);
            // What was asked for meanwhile is old: on coming back everyone gets the state again.
            while inbox.try_recv().is_ok() {}
        }
    }

    /// `Err(Some)`: there is no point in trying again.
    fn connect(&self) -> Result<Socket, Option<Why>> {
        dial(&self.url, &[("X-Koda-Me", &self.secret)], Self::TURN).map_err(|refused| match refused {
            Some(403) => Some(Why::PutOut),
            Some(409) => Some(Why::Full),
            _ => None,
        })
    }

    /// Until the connection falls (`None`) or the room is over.
    fn talk(&self, socket: &mut Socket, inbox: &mpsc::Receiver<Order>) -> Option<Why> {
        let (mut heard, mut pinged) = (Instant::now(), Instant::now());
        // Several questions at first: the best answer sets the clock.
        let (mut ask, mut asked) = (Instant::now(), 0);
        while !self.stop.load(Ordering::Relaxed) {
            while let Ok(order) = inbox.try_recv() {
                let Some(text) = self.write(order) else { continue };
                socket.send(Message::text(text)).ok()?;
            }
            if Instant::now() >= ask {
                socket.send(Message::text(format!(r#"{{"t":"time","c":{}}}"#, now()))).ok()?;
                asked += 1;
                ask = Instant::now() + if asked < 5 { Duration::from_millis(400) } else { Self::ASK_TIME };
            }
            if pinged.elapsed() > Self::PING {
                pinged = Instant::now();
                socket.send(Message::text("ping")).ok()?;
            }
            match socket.read() {
                Ok(Message::Text(text)) => {
                    heard = Instant::now();
                    if let Ok(said) = serde_json::from_str(&text) {
                        if let Some(why) = self.hear(said) {
                            return Some(why);
                        }
                    }
                }
                Ok(Message::Close(frame)) => {
                    return match frame.map(|f| u16::from(f.code)) {
                        Some(4000) => Some(Why::Elsewhere),
                        Some(4001) => Some(Why::Ended),
                        Some(4003) => Some(Why::PutOut),
                        _ => None,
                    };
                }
                Ok(_) => heard = Instant::now(),
                Err(WsError::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                    if heard.elapsed() > Self::SILENCE {
                        return None;
                    }
                }
                Err(_) => return None,
            }
        }
        None
    }

    fn about(&self, who: &str) -> String {
        format!("KODA-ROOM-V1|{}|{who}", self.room)
    }

    fn write(&self, order: Order) -> Option<String> {
        let mine = |text: &[u8]| seal(&self.cipher, &self.about(&self.me), text).ok();
        let json = match order {
            Order::All(text) => serde_json::json!({ "t": "all", "d": mine(&text)? }),
            Order::To(who, text) => serde_json::json!({ "t": "to", "p": who, "d": mine(&text)? }),
            Order::Keep(text) => serde_json::json!({ "t": "keep", "d": seal(&self.cipher, &self.about("state"), &text).ok()? }),
            Order::Kick(who) => serde_json::json!({ "t": "kick", "p": who }),
            Order::Mods(who) => serde_json::json!({ "t": "mods", "p": who }),
            Order::Stay => serde_json::json!({ "t": "stay" }),
            Order::End => serde_json::json!({ "t": "end" }),
        };
        Some(json.to_string())
    }

    fn hear(&self, said: Heard) -> Option<Why> {
        let state = |sealed: &str| open(&self.cipher, &self.about("state"), sealed);
        let event = match said {
            Heard::Hi { leader, people, kept } => {
                Event::Here { me: self.me.clone(), leader, people, state: kept.as_deref().and_then(state) }
            }
            Heard::In { p } => Event::Came(p),
            Heard::Out { p } => Event::Left(p),
            Heard::Leader { p } => Event::Leader(p),
            // What does not open was not written by someone of the room: as if it had not come.
            Heard::Msg { p, d } => Event::Said { text: open(&self.cipher, &self.about(&p), &d)?, from: p },
            Heard::Kept { d } => Event::State(state(&d)?),
            Heard::Time { c, now: theirs } => {
                if let Ok(mut clock) = self.clock.lock() {
                    clock.heard(c, theirs / 1000.0, now());
                }
                return None;
            }
            Heard::Again => return Some(Why::Elsewhere),
            Heard::Unknown => return None,
        };
        (self.tell)(event);
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invite_goes_in_a_link_and_comes_back() {
        let invite = Invite::new().unwrap();
        for text in [invite.code(), format!(" https://example.com/j/#{}\n", invite.code())] {
            assert!(Invite::parse(&text) == Some(invite.clone()));
        }
        for bad in ["", "#", "hola", "https://example.com/j/", &invite.code()[1..]] {
            assert!(Invite::parse(bad).is_none(), "{bad}");
        }
        // The relay's name for the room gives nothing away.
        assert_ne!(invite.room(), hex(&invite.0));
        assert_eq!(invite.room().len(), 64);
    }

    #[test]
    fn only_the_room_reads_and_nobody_is_impersonated() {
        let (invite, other) = (Invite::new().unwrap(), Invite::new().unwrap());
        let sealed = seal(&invite.cipher(), "room|ana", b"hola").unwrap();
        assert_eq!(open(&invite.cipher(), "room|ana", &sealed).as_deref(), Some(&b"hola"[..]));
        assert!(open(&invite.cipher(), "room|luis", &sealed).is_none());
        assert!(open(&other.cipher(), "room|ana", &sealed).is_none());
        for bad in ["", "AAAA", "%"] {
            assert!(open(&invite.cipher(), "room|ana", bad).is_none());
        }
    }

    /// Against a real relay: `KODA_RELAY=ws://127.0.0.1:8787` (`npx wrangler dev` in `server/`).
    #[test]
    #[ignore]
    fn two_people_in_a_room() {
        let server = std::env::var("KODA_RELAY").unwrap();
        let invite = Invite::new().unwrap();
        let enter = |device: u8| {
            let (tx, rx) = mpsc::channel();
            let relay = Relay::enter(&server, &invite, &[device; 32], move |e| drop(tx.send(e)));
            (relay, rx)
        };
        let until = |rx: &mpsc::Receiver<Event>, what: &dyn Fn(&Event) -> bool| {
            let limit = Instant::now() + Duration::from_secs(12);
            loop {
                let e = rx.recv_timeout(limit.saturating_duration_since(Instant::now())).expect("nothing came");
                if what(&e) {
                    return e;
                }
            }
        };
        let (ana, at_ana) = enter(1);
        let Event::Here { me: ana_id, leader, .. } = until(&at_ana, &|e| matches!(e, Event::Here { .. })) else { unreachable!() };
        assert_eq!(ana_id, leader);
        ana.keep(b"cola".to_vec());
        std::thread::sleep(Duration::from_millis(400));
        let (luis, at_luis) = enter(2);
        let Event::Here { me: luis_id, state, people, .. } = until(&at_luis, &|e| matches!(e, Event::Here { .. })) else { unreachable!() };
        assert_eq!((state.as_deref(), people.len()), (Some(&b"cola"[..]), 2));
        until(&at_ana, &|e| *e == Event::Came(luis_id.clone()));
        let sent = Instant::now();
        luis.say(b"hola".to_vec());
        until(&at_ana, &|e| *e == Event::Said { from: luis_id.clone(), text: b"hola".to_vec() });
        println!("message in {} ms", sent.elapsed().as_millis());
        ana.say_to(&luis_id, b"a ti".to_vec());
        until(&at_luis, &|e| *e == Event::Said { from: ana_id.clone(), text: b"a ti".to_vec() });
        std::thread::sleep(Duration::from_secs(2));
        let apart = (ana.time().unwrap() - luis.time().unwrap()).abs() * 1000.0;
        println!("clocks {apart:.1} ms apart");
        assert!(apart < 60.0);
        // Ana leaves: Luis leads. She comes back and he is put out for good.
        drop(ana);
        until(&at_luis, &|e| *e == Event::Leader(luis_id.clone()));
        let (ana, at_ana) = enter(1);
        until(&at_ana, &|e| matches!(e, Event::Here { .. }));
        ana.put_out(&luis_id);
        until(&at_luis, &|e| *e == Event::Out(Why::PutOut));
        ana.end();
        until(&at_ana, &|e| *e == Event::Out(Why::Ended));
    }
}
