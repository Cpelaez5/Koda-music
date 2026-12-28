//! The mailbox on Koda's relay: fetches what friends sent and leaves what is for them. Everything
//! that passes through here is already sealed (`friends`).

use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use serde::Deserialize;
use tungstenite::{Error as WsError, Message};

use crate::relay::{dial, Socket};

#[derive(Debug, PartialEq)]
pub enum Event {
    Here,
    /// `n`: its place in the mailbox; `print`: the relay's name for the key it was written with.
    Mail { n: u64, print: String, sealed: String },
    /// The keys are allowed: an invitation can be used.
    Allowed,
    Lost,
}

pub enum Order {
    Allow(Vec<(String, u64)>),
    Deny(String),
    /// For this person's other devices.
    Note(String),
    /// Kept here: this device does not need it again.
    Got(u64),
    /// Where Google can wake this phone when Koda is closed; empty, nowhere any more.
    #[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
    Phone(String),
}

/// The open mailbox. Closes when dropped.
pub struct Post {
    orders: mpsc::Sender<Order>,
    stop: Arc<AtomicBool>,
}

#[derive(Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
enum Heard {
    Hi {},
    Mail { n: u64, k: String, d: String },
    Allowed,
    #[serde(other)]
    Unknown,
}

const TURN: Duration = Duration::from_millis(250);
const PING: Duration = Duration::from_secs(50);
const SILENCE: Duration = Duration::from_secs(120);

impl Post {
    /// `secret` opens the mailbox at `address`; `device` tells this person's devices apart.
    pub fn open(server: &str, address: &str, secret: String, device: String, tell: impl Fn(Event) + Send + 'static) -> Self {
        let (orders, inbox) = mpsc::channel();
        let stop = Arc::new(AtomicBool::new(false));
        let (url, ended) = (format!("{}/box/{address}", server.trim_end_matches('/')), stop.clone());
        std::thread::Builder::new()
            .name("koda-post".into())
            .spawn(move || {
                let mut wait = 2;
                while !ended.load(Ordering::Relaxed) {
                    let started = Instant::now();
                    if let Ok(mut socket) = dial(&url, &[("X-Koda-Box", &secret), ("X-Koda-Device", &device)], TURN) {
                        // What was asked for before is told again on arriving.
                        while inbox.try_recv().is_ok() {}
                        talk(&mut socket, &inbox, &ended, &tell);
                        let _ = socket.close(None);
                        let _ = socket.flush();
                        tell(Event::Lost);
                    }
                    if started.elapsed() > SILENCE {
                        wait = 2;
                    }
                    let until = Instant::now() + Duration::from_secs(wait);
                    while Instant::now() < until && !ended.load(Ordering::Relaxed) {
                        std::thread::sleep(TURN);
                    }
                    wait = (wait * 2).min(300);
                }
            })
            .ok();
        Self { orders, stop }
    }

    pub fn order(&self, order: Order) {
        let _ = self.orders.send(order);
    }
}

impl Drop for Post {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

/// Until the connection falls.
fn talk(socket: &mut Socket, inbox: &mpsc::Receiver<Order>, ended: &AtomicBool, tell: &impl Fn(Event)) -> Option<()> {
    let (mut heard, mut pinged) = (Instant::now(), Instant::now());
    while !ended.load(Ordering::Relaxed) {
        while let Ok(order) = inbox.try_recv() {
            let json = match order {
                Order::Allow(keys) => serde_json::json!({ "t": "allow", "k": keys }),
                Order::Deny(key) => serde_json::json!({ "t": "deny", "k": key }),
                Order::Note(sealed) => serde_json::json!({ "t": "note", "d": sealed }),
                Order::Got(n) => serde_json::json!({ "t": "got", "n": n }),
                Order::Phone(token) => serde_json::json!({ "t": "phone", "k": token }),
            };
            socket.send(Message::text(json.to_string())).ok()?;
        }
        if pinged.elapsed() > PING {
            pinged = Instant::now();
            socket.send(Message::text("ping")).ok()?;
        }
        match socket.read() {
            Ok(Message::Text(text)) => {
                heard = Instant::now();
                match serde_json::from_str(&text) {
                    Ok(Heard::Hi {}) => tell(Event::Here),
                    Ok(Heard::Mail { n, k, d }) => tell(Event::Mail { n, print: k, sealed: d }),
                    Ok(Heard::Allowed) => tell(Event::Allowed),
                    _ => {}
                }
            }
            Ok(Message::Close(_)) => return None,
            Ok(_) => heard = Instant::now(),
            Err(WsError::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {
                if heard.elapsed() > SILENCE {
                    return None;
                }
            }
            Err(_) => return None,
        }
    }
    None
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Refused {
    /// They no longer take what this person writes, or the invitation was used.
    No,
    /// Without network, or too much at once: later.
    Later,
}

/// The key the relay wakes phones with. Blocks.
#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
pub fn push_key(server: &str) -> Option<String> {
    let url = format!("{}/push", server.trim_end_matches('/').replacen("ws", "http", 1));
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    let key = agent.get(url).call().ok()?.body_mut().with_config().limit(1024).read_to_string().ok()?;
    let fine = (80..=100).contains(&key.len()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b"-_".contains(&b));
    fine.then_some(key)
}

/// What waits in the mailbox, as (who by, sealed), without keeping it: Koda will fetch it again when
/// it is opened. For a phone that was woken with Koda closed, so it takes a few seconds at most.
#[cfg_attr(not(any(test, target_os = "android")), allow(dead_code))]
pub fn peek(server: &str, address: &str, secret: &str, device: &str) -> Option<Vec<(String, String)>> {
    let started = Instant::now();
    let url = format!("{}/box/{address}", server.trim_end_matches('/'));
    let mut socket = dial(&url, &[("X-Koda-Box", secret), ("X-Koda-Device", device)], TURN).ok()?;
    let (mut here, mut heard, mut mail) = (false, Instant::now(), Vec::new());
    // It all comes in a row, right after the greeting.
    while started.elapsed() < Duration::from_secs(7) && !(here && heard.elapsed() > Duration::from_millis(700)) {
        match socket.read() {
            Ok(Message::Text(text)) => {
                heard = Instant::now();
                match serde_json::from_str(&text) {
                    Ok(Heard::Hi {}) => here = true,
                    Ok(Heard::Mail { k, d, .. }) => mail.push((k, d)),
                    _ => {}
                }
            }
            Err(WsError::Io(e)) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => {}
            Ok(_) => {}
            Err(_) => break,
        }
    }
    let _ = socket.close(None);
    let _ = socket.flush();
    here.then_some(mail)
}

/// Leaves a message in someone's mailbox. Blocks: not for the window's thread. `quiet`: it will not
/// show as a notice, so their phone is not woken for it.
pub fn leave(server: &str, address: &str, token: &str, sealed: &str, quiet: bool) -> Result<(), Refused> {
    let url = format!("{}/box/{address}", server.trim_end_matches('/').replacen("ws", "http", 1));
    let agent: ureq::Agent = ureq::Agent::config_builder().timeout_global(Some(Duration::from_secs(20))).build().into();
    match agent.post(url).header("X-Koda-Key", token).header("X-Koda-Quiet", if quiet { "1" } else { "0" }).send(sealed) {
        Ok(_) => Ok(()),
        Err(ureq::Error::StatusCode(400 | 403 | 404 | 413)) => Err(Refused::No),
        Err(_) => Err(Refused::Later),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::friends::{Book, Card, Errands, News, Word};

    /// Against a real relay: `KODA_RELAY=ws://127.0.0.1:8787` (`npx wrangler dev` in `server/`).
    #[test]
    #[ignore]
    fn two_people_through_the_relay() {
        let server = std::env::var("KODA_RELAY").unwrap();
        const NOW: u64 = 1_800_000_000;
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs().max(NOW - NOW / 2);
        let open = |book: &Book| {
            let (tx, rx) = mpsc::channel();
            let me = book.me.clone().unwrap();
            let post = Post::open(&server, &me.address(), me.box_secret(), "0123456789abcdef".into(), move |e| drop(tx.send(e)));
            assert_eq!(rx.recv_timeout(Duration::from_secs(10)), Ok(Event::Here));
            post.order(Order::Allow(book.standing(now)));
            assert_eq!(rx.recv_timeout(Duration::from_secs(5)), Ok(Event::Allowed));
            (post, rx)
        };
        let send = |errands: &Errands| errands.post.iter().map(|p| leave(&server, &p.address, &p.token, &p.sealed, p.quiet)).collect::<Vec<_>>();
        let hear = |rx: &mpsc::Receiver<Event>, book: &mut Book| loop {
            if let Event::Mail { print, sealed, .. } = rx.recv_timeout(Duration::from_secs(5)).expect("no mail") {
                return book.received(&print, &sealed, now);
            }
        };
        let (mut ana, mut luis) = (Book::default(), Book::default());
        let (card, _) = ana.invite(now).unwrap();
        let (_ana_post, at_ana) = open(&ana);
        let card = Card::parse(&format!("amigo#{}", card.code())).unwrap();
        let hello = luis.answer(&card, "Ana", "Luis", "", now).unwrap();
        let (luis_post, at_luis) = open(&luis);
        assert_eq!(send(&hello), [Ok(())]);
        // The link was for one.
        assert_eq!(send(&hello), [Err(Refused::No)]);
        let Some(News::Request(id)) = hear(&at_ana, &mut ana) else { panic!("no request") };
        let yes = ana.accept(&id, "Ana", "", now).unwrap();
        _ana_post.order(Order::Allow(yes.allow.clone()));
        assert_eq!(at_ana.recv_timeout(Duration::from_secs(5)), Ok(Event::Allowed));
        assert_eq!(send(&yes), [Ok(())]);
        assert!(matches!(hear(&at_luis, &mut luis), Some(News::Friends(_))));
        let sent = Instant::now();
        let p = luis.write(&luis.friends[0].id, Word::Room { code: crate::relay::Invite::new().unwrap().code() }, now).unwrap();
        assert_eq!(leave(&server, &p.address, &p.token, &p.sealed, p.quiet), Ok(()));
        assert!(matches!(hear(&at_ana, &mut ana), Some(News::Word { word: Word::Room { .. }, .. })));
        println!("delivered in {} ms", sent.elapsed().as_millis());
        // Woken with Koda closed: it is all there, and looking takes nothing away.
        drop(_ana_post);
        let me = ana.me.clone().unwrap();
        let look = || peek(&server, &me.address(), &me.box_secret(), "0123456789abcdef").expect("could not look");
        let (once, again) = (look(), look());
        assert_eq!((once.len(), &once), (2, &again));
        assert!(peek(&server, &me.address(), &"0".repeat(64), "0123456789abcdef").is_none());
        assert!(push_key(&server).is_some());
        // Taken away: the relay itself turns them down.
        for key in luis.remove(&luis.friends[0].id.clone(), now + 1).deny {
            luis_post.order(Order::Deny(key));
        }
        std::thread::sleep(Duration::from_millis(600));
        let p = ana.write(&ana.friends[0].id, Word::Profile { name: "Ana".into(), face: String::new() }, now).unwrap();
        assert_eq!(leave(&server, &p.address, &p.token, &p.sealed, p.quiet), Err(Refused::No));
    }
}
