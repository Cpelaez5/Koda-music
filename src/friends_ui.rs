//! Friends in the app: the panel, what is recommended to them and what they send. What two people
//! say to each other is in `friends`; how it travels, in `post`.

use super::*;
use base64::engine::{general_purpose::URL_SAFE_NO_PAD as B64_URL, Engine};
use friends::{Book, Card, Errands, News, Parcel, Word, MARK};
use mail::{Kind, Notice};
use post::{Event, Order, Post, Refused};

const LINK: &str = "https://koda-player.pages.dev/amigo#";
/// A room nobody is in is gone after six hours.
const ROOM_FOR: u64 = 6 * 3600;
/// How long one device waits for the yes given on the other.
const ASKING: Duration = Duration::from_secs(90);

/// Another device of this person asks to have the same friends.
#[derive(Default, PartialEq)]
enum Asked {
    #[default]
    No,
    Waiting(String),
    Yes(String),
    Refused(String),
}

#[derive(Default)]
pub(crate) struct Pals {
    pub(crate) book: Book,
    post: Option<Post>,
    here: bool,
    /// The code of the invitation on show.
    link: Option<String>,
    /// Someone's invitation, waiting for a yes, and the name in it.
    offer: Option<(Card, String)>,
    /// What is about to be sent, and to whom.
    pub(crate) gift: Option<Word>,
    /// Whom the reply being written is for, and about what.
    reply: Option<(String, String)>,
    /// The cover the dialog is waiting for.
    gift_art: Option<String>,
    picked: HashSet<String>,
    mailing: bool,
    faces: HashMap<String, (u64, Image)>,
    asked: Asked,
    /// Since when this device waits for the other's yes, and what it asks with.
    asking: Option<(Instant, String)>,
    changed: Timer,
}

fn file() -> PathBuf {
    paths::config().join("friends.key")
}

fn print(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

/// "Ana", "Ana y Luis", "Ana, Luis y 3 más".
fn names(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [a] => a.clone(),
        [a, b] => format!("{a} y {b}"),
        [a, b, c] => format!("{a}, {b} y {c}"),
        [a, b, rest @ ..] => format!("{a}, {b} y {} más", rest.len()),
    }
}

fn name_of(book: &Book, id: &str) -> String {
    let friend = book.friend(id).or_else(|| book.requests.iter().chain(&book.asked).map(|p| &p.friend).find(|f| f.id == id));
    friend.map_or_else(|| "Alguien".into(), |f| f.name.clone())
}

/// How it is told. `None`: it is not something to tell.
fn notice_of(book: &Book, news: News, now: u64) -> Option<Notice> {
    let notice = |id: String, kind, from: String, title, text, word| Notice { id, kind, title, text, image: None, target: None, from: Some(from), word, at: now, read: false };
    let notice = match news {
        News::Changed => return None,
        News::Request(id) => {
            let name = name_of(book, &id);
            notice(format!("friend:{id}"), Kind::Friend, id, format!("{name} quiere que sean amigos"), "Acepta solo si le mandaste tú la invitación.".into(), None)
        }
        News::Friends(id) => {
            let name = name_of(book, &id);
            notice(format!("friends:{id}:{now}"), Kind::Friend, id, format!("{name} y tú ya son amigos"), "Escríbele algo o recomiéndale una canción.".into(), None)
        }
        News::Word { from, id, at, word } => {
            let name = name_of(book, &from);
            let (kind, title, text, image) = match &word {
                Word::Song { song, note } => (Kind::Gift, format!("{name} te recomienda «{}»", song.title), says(&song.artist, note), song.thumbnail.clone()),
                Word::Music { target, title, subtitle, image, note } => {
                    let what = match target {
                        Target::Artist(_) => "a ",
                        _ => "",
                    };
                    (Kind::Gift, format!("{name} te recomienda {what}«{title}»"), says(subtitle, note), image.clone())
                }
                Word::List { name: list, songs, note } => {
                    let count = if songs.len() == 1 { "1 canción".into() } else { format!("{} canciones", songs.len()) };
                    (Kind::Gift, format!("{name} te manda la lista «{list}»"), says(&count, note), songs.iter().find_map(|s| s.thumbnail.clone()))
                }
                Word::Reply { about, kind: Some(kind), .. } => (Kind::Friend, felt(&name, *kind, about), String::new(), None),
                Word::Reply { about, text, .. } => (Kind::Friend, if about.is_empty() { format!("{name} te escribió") } else { format!("{name} responde a «{about}»") }, text.clone(), None),
                Word::Room { .. } if at + ROOM_FOR < now => return None,
                Word::Room { .. } => (Kind::Room, format!("{name} te invita a escuchar juntos"), "Oirán lo mismo a la vez.".into(), None),
                Word::Shared { was: Some(_), .. } => return None,
                Word::Shared { name: list, .. } => (Kind::Room, format!("{name} te invita a la lista «{}»", people::words(list)), "Podrán añadir y ordenar canciones entre todos.".into(), None),
                Word::Welcome { .. } | Word::Profile { .. } => return None,
            };
            Notice { image, at, ..notice(format!("word:{id}"), kind, from, title, text, Some(word)) }
        }
    };
    Some(notice)
}

/// A phone woken with Koda closed: what its notices say, as JSON for Kotlin. Nothing is kept nor marked
/// as received, so opening Koda finds everything as if nobody had looked. `None`: it could not look.
#[cfg(target_os = "android")]
pub(crate) fn look() -> Option<String> {
    let settings = Settings::load();
    let mut book: Book = serde_json::from_slice(&vault::read_file(&file())?).ok()?;
    let me = book.me.clone()?;
    let mail = post::peek(jam_ui::server(), &me.address(), &me.box_secret(), &own_device()?)?;
    let now = stats::now();
    let rows = mail.iter().filter_map(|(print, sealed)| {
        let news = book.received(print, sealed, now)?;
        let notice = notice_of(&book, news, now)?;
        let muted = notice.from.as_deref().and_then(|id| book.friend(id)).is_some_and(|f| f.muted);
        (mail_ui::wanted(&settings, notice.kind) && !muted).then(|| mail_ui::outside(&notice))
    });
    serde_json::to_string(&rows.collect::<Vec<_>>()).ok()
}

/// The relay's name for this device.
fn own_device() -> Option<String> {
    Some(relay::hex(&relay::mac(&jam_ui::device()?, "KODA-DEVICE-V1"))[..16].to_string())
}

/// Where Google can wake this phone, and since when that is known.
#[cfg(target_os = "android")]
#[derive(Default, Serialize, Deserialize)]
struct Phone {
    token: String,
    at: u64,
}

#[cfg(target_os = "android")]
fn phone_file() -> PathBuf {
    paths::config().join("phone.json")
}

impl App {
    pub(crate) fn pals_load(&mut self) {
        let Some(book) = vault::read_file(&file()).and_then(|b| serde_json::from_slice(&b).ok()) else { return self.push_pals() };
        self.pals.book = book;
        self.pals.book.tidy(stats::now());
        self.pals_connect();
        self.push_pals();
        // The notices were drawn before knowing whose faces they have.
        self.push_mail();
        self.pals_profile_soon();
    }

    fn pals_save(&self) {
        if let Ok(text) = serde_json::to_vec(&self.pals.book) {
            if !vault::write_file(&file(), &text) {
                eprintln!("friends: not saved");
            }
        }
    }

    /// The mailbox is open while there is someone who may write.
    pub(crate) fn pals_connect(&mut self) {
        let Some(me) = self.pals.book.me.clone() else { return };
        if self.pals.post.is_some() || self.pals.book.standing(stats::now()).is_empty() {
            return;
        }
        let Some(device) = own_device() else { return };
        self.pals.post = Some(Post::open(jam_ui::server(), &me.address(), me.box_secret(), device, |event| {
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.pals_event(event)));
        }));
    }

    /// The phone put Koda away in silence: nothing would arrive, and the radio can sleep.
    #[cfg(target_os = "android")]
    pub(crate) fn pals_rest(&mut self) {
        self.pals.post = None;
        self.pals.here = false;
    }

    /// Google woke the phone and Koda was still there, resting: the mail comes as always.
    #[cfg(target_os = "android")]
    pub(crate) fn pals_woken(&mut self) {
        self.pals_connect();
        Timer::single_shot(Duration::from_secs(60), || {
            with_app(|app| {
                if !app.in_front && !app.playing {
                    app.pals_rest();
                }
            })
        });
    }

    /// Tells the relay where to wake this phone, or that it must not any more. Asked for again every
    /// day, because Google changes it now and then.
    #[cfg(target_os = "android")]
    pub(crate) fn phone_tell(&mut self) {
        if !self.pals.here {
            return;
        }
        let s = &self.settings;
        if !(s.notices && (s.notices_friends || s.notices_rooms)) {
            let _ = std::fs::remove_file(phone_file());
            return self.order(Order::Phone(String::new()));
        }
        let kept: Phone = std::fs::read(phone_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        if !kept.token.is_empty() && kept.at + 86_400 > stats::now() {
            return self.order(Order::Phone(kept.token));
        }
        std::thread::spawn(|| {
            if let Some(key) = post::push_key(jam_ui::server()) {
                android::ask_phone(&key);
            }
        });
    }

    /// Google's answer.
    #[cfg(target_os = "android")]
    pub(crate) fn phone_got(&mut self, token: String) {
        if let Ok(json) = serde_json::to_vec(&Phone { token, at: stats::now() }) {
            let _ = std::fs::write(phone_file(), json);
        }
        self.phone_tell();
    }

    fn order(&self, order: Order) {
        if let (Some(post), true) = (&self.pals.post, self.pals.here) {
            post.order(order);
        }
    }

    fn pals_event(&mut self, event: Event) {
        let now = stats::now();
        match event {
            Event::Here => {
                self.pals.here = true;
                self.pals.book.tidy(now);
                self.order(Order::Allow(self.pals.book.standing(now)));
                for print in self.pals.book.denied().cloned().collect::<Vec<_>>() {
                    self.order(Order::Deny(print));
                }
                #[cfg(target_os = "android")]
                self.phone_tell();
                self.pals_flush();
                self.push_pals();
            }
            Event::Allowed => {}
            Event::Lost => {
                self.pals.here = false;
                self.push_pals();
            }
            Event::Mail { n, print, sealed } => {
                let news = self.pals.book.received(&print, &sealed, now);
                if news.is_some() {
                    self.pals_save();
                }
                self.order(Order::Got(n));
                if let Some(news) = news {
                    self.pals_news(news);
                    self.push_pals();
                }
            }
        }
    }

    pub(crate) fn pals_friend(&self, id: &str) -> Option<&str> {
        self.pals.book.friend(id).map(|f| f.name.as_str())
    }

    fn pals_name(&self, id: &str) -> String {
        name_of(&self.pals.book, id)
    }

    fn pals_news(&mut self, mut news: News) {
        if let News::Word { from, word, .. } = &mut news {
            if self.list_word(from, word) {
                return;
            }
            if let Word::Shared { by, .. } = word {
                *by = Some(from.clone());
            }
        }
        if matches!(news, News::Request(_)) {
            self.pals.link = None;
        }
        if let Some(notice) = notice_of(&self.pals.book, news, stats::now()) {
            self.mail_add(notice);
        }
    }

    /// Whoever sent it was silenced: it waits in the list without a sound.
    pub(crate) fn pals_muted(&self, id: Option<&str>) -> bool {
        id.and_then(|id| self.pals.book.friend(id)).is_some_and(|f| f.muted)
    }

    pub(crate) fn pals_face(&mut self, id: &str) -> Option<Image> {
        let book = &self.pals.book;
        let face = &book.friend(id).or_else(|| book.requests.iter().chain(&book.asked).map(|p| &p.friend).find(|f| f.id == id))?.face;
        if face.is_empty() {
            return None;
        }
        let print = print(face);
        if let Some((_, image)) = self.pals.faces.get(id).filter(|(p, _)| *p == print) {
            return Some(image.clone());
        }
        let image = jam_ui::round(people::read_face(face)?);
        self.pals.faces.insert(id.into(), (print, image.clone()));
        Some(image)
    }

    // ---- what has to be sent ----------------------------------------------------------------------

    fn pals_do(&mut self, errands: Errands) {
        self.pals.book.keep(&errands, stats::now());
        self.pals_save();
        self.pals_connect();
        if !errands.allow.is_empty() {
            self.order(Order::Allow(errands.allow));
        }
        for print in errands.deny {
            self.order(Order::Deny(print));
        }
        self.pals_flush();
        self.push_pals();
    }

    /// One at a time, off the window's thread. What cannot leave now waits.
    fn pals_flush(&mut self) {
        if self.pals.here && !self.pals.book.unsent.is_empty() {
            for sealed in std::mem::take(&mut self.pals.book.unsent) {
                self.order(Order::Note(sealed));
            }
            self.pals_save();
        }
        if self.pals.mailing {
            return;
        }
        let Some(parcel) = self.pals.book.outbox.first().cloned() else { return };
        self.pals.mailing = true;
        std::thread::spawn(move || {
            let result = post::leave(jam_ui::server(), &parcel.address, &parcel.token, &parcel.sealed, parcel.quiet);
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.pals_left(parcel, result)));
        });
    }

    fn pals_left(&mut self, parcel: Parcel, result: Result<(), Refused>) {
        self.pals.mailing = false;
        if result == Err(Refused::Later) {
            // Opening the mailbox again also tries; so does this, for whoever has a poor connection.
            return Timer::single_shot(Duration::from_secs(60), || with_app(App::pals_flush));
        }
        // Friends for a moment: the relay may not know yet that this person can write to them.
        if result == Err(Refused::No) && self.pals.book.friend(&parcel.to).is_some_and(|f| f.since + 60 > stats::now()) {
            return Timer::single_shot(Duration::from_secs(5), || with_app(App::pals_flush));
        }
        self.pals.book.outbox.retain(|p| p.sealed != parcel.sealed);
        if result == Err(Refused::No) && !parcel.quiet {
            let name = self.pals_name(&parcel.to);
            if self.pals.book.asked.iter().any(|p| p.friend.id == parcel.to) {
                let errands = self.pals.book.remove(&parcel.to, stats::now());
                self.pals_do(errands);
                self.notify(format!("La invitación de {name} ya se usó o caducó. Pídele otra"));
            } else {
                self.notify(format!("{name} no recibe lo que le mandas"));
            }
        }
        self.pals_save();
        self.pals_flush();
    }

    fn own_face() -> String {
        people::own_face(&people::own_file())
    }

    /// The name or the picture may have changed; typing it changes it many times.
    pub(crate) fn pals_profile_soon(&mut self) {
        self.pals.changed.start(TimerMode::SingleShot, Duration::from_secs(12), || with_app(App::pals_profile));
    }

    fn pals_profile(&mut self) {
        let (name, face) = (self.jam_name(), Self::own_face());
        let told = format!("{:x}", print(&format!("{name}|{face}")));
        if self.pals.book.told == told || self.pals.book.friends.is_empty() {
            return;
        }
        let ids: Vec<String> = self.pals.book.friends.iter().map(|f| f.id.clone()).collect();
        let post = ids.iter().filter_map(|id| self.pals.book.write(id, Word::Profile { name: name.clone(), face: face.clone() }, stats::now())).collect();
        self.pals.book.told = told;
        self.pals_do(Errands { post, ..Default::default() });
    }

    // ---- becoming friends -------------------------------------------------------------------------

    /// Someone's link was opened, pasted or read by the camera: it waits for a yes.
    pub(crate) fn pals_invited(&mut self, text: &str) -> bool {
        if !text.contains(MARK) {
            return false;
        }
        let Some(card) = Card::parse(text) else {
            self.notify("Esta invitación no está completa. Pide que te la manden otra vez".into());
            return true;
        };
        self.pals.offer = Some((card, jam_ui::name_in(text, MARK)));
        self.pals_show();
        true
    }

    pub(crate) fn pals_show(&mut self) {
        self.push_pals();
        if let Some(ui) = self.ui() {
            ui.set_more_open(false);
            ui.set_friends_open(true);
        }
    }

    fn pals_link(&mut self) -> Option<String> {
        if self.pals.link.is_none() {
            let (card, errands) = self.pals.book.invite(stats::now())?;
            self.pals.link = Some(card.code());
            self.pals_do(errands);
        }
        self.pals_link_text()
    }

    /// With the name as it is now: it may be written with the invitation already on show.
    fn pals_link_text(&self) -> Option<String> {
        let code = self.pals.link.as_ref()?;
        let name = self.settings.jam_name.trim();
        Some(if name.is_empty() { format!("{LINK}{code}") } else { format!("{LINK}{code}&n={}", B64_URL.encode(name)) })
    }

    pub(crate) fn pals_action(&mut self, id: &str, action: &str) {
        let now = stats::now();
        match action {
            "write" => self.write_open(id),
            "link" => {
                if self.pals_link().is_none() {
                    self.notify("No se pudo crear la invitación".into());
                }
            }
            "share-link" => {
                let Some(link) = self.pals_link() else { return };
                let text = format!("Agrégame en Koda: {link}");
                self.share_link("Agregar en Koda", &text, &link);
            }
            "copy-link" => {
                let Some(link) = self.pals_link() else { return };
                self.copy_link(&link);
            }
            "offer-yes" => {
                let Some((card, called)) = self.pals.offer.take() else { return };
                match self.pals.book.answer(&card, &called, &self.jam_name(), &Self::own_face(), now) {
                    Ok(errands) => {
                        self.pals_do(errands);
                        self.notify("Listo. Serán amigos en cuanto acepte".into());
                    }
                    Err(error) => self.notify(error.into()),
                }
            }
            "offer-no" => self.pals.offer = None,
            "accept" => {
                if let Some(errands) = self.pals.book.accept(id, &self.jam_name(), &Self::own_face(), now) {
                    self.pals_do(errands);
                    let name = self.pals_name(id);
                    self.notify(format!("{name} y tú ya son amigos"));
                }
            }
            "remove" => {
                let errands = self.pals.book.remove(id, now);
                self.pals_do(errands);
                // What they sent goes too: nobody is left to answer.
                self.mail.notices.retain(|n| n.from.as_deref() != Some(id));
                self.mail.save();
                self.push_mail();
            }
            "mute" | "unmute" => {
                let errands = self.pals.book.mute(id, action == "mute", now);
                self.pals_do(errands);
            }
            "room" => {
                if self.jam_code().is_none() {
                    self.jam_start();
                }
                if let Some(code) = self.jam_code() {
                    self.pals_send(&[id.to_string()], Word::Room { code });
                }
            }
            "same" => self.pals_ask_other(),
            "same-yes" | "same-no" => {
                if let Asked::Waiting(ticket) = std::mem::take(&mut self.pals.asked) {
                    self.pals.asked = if action == "same-yes" { Asked::Yes(ticket) } else { Asked::Refused(ticket) };
                }
            }
            _ => {}
        }
        self.push_pals();
    }

    // ---- recommending -----------------------------------------------------------------------------

    /// Opens the dialog to choose who gets it.
    pub(crate) fn give(&mut self, word: Word) {
        let image = match &word {
            Word::Song { song, .. } => song.thumbnail.clone(),
            Word::Music { image, .. } => image.clone(),
            Word::List { songs, .. } => songs.iter().find_map(|s| s.thumbnail.clone()),
            _ => None,
        };
        let (title, text) = match &word {
            Word::Song { song, .. } => (song.title.clone(), song.artist.clone()),
            Word::Music { title, subtitle, .. } => (title.clone(), subtitle.clone()),
            Word::List { name, songs, .. } => (name.clone(), format!("{} canciones", songs.len())),
            Word::Shared { name, .. } => (format!("Invitar a «{name}»"), "Quien entre podrá añadir, quitar y ordenar".into()),
            _ => (String::new(), "Quien entre oirá lo mismo que tú, a la vez".into()),
        };
        self.pals.gift_art = image.as_ref().map(|url| format!("u:{url}"));
        let cover = image.and_then(|url| self.art_for(&format!("u:{url}"), &ArtSource::Url(url)));
        let (room, plain) = (matches!(word, Word::Room { .. }), matches!(word, Word::Shared { .. }));
        self.pals.gift = Some(word);
        self.pals.picked.clear();
        self.share_new();
        // With one friend there is nothing to choose.
        if let [only] = &self.pals.book.friends[..] {
            self.pals.picked.insert(only.id.clone());
        }
        self.push_pals();
        let Some(ui) = self.ui() else { return };
        let pals = ui.global::<crate::Pals>();
        pals.set_gift_title(title.into());
        pals.set_gift_text(text.into());
        pals.set_gift_has_cover(cover.is_some());
        pals.set_gift_cover(cover.unwrap_or_default());
        pals.set_gift_room(room);
        pals.set_gift_plain(room || plain);
        pals.set_giving(true);
    }

    /// A cover that came after the dialog was opened.
    pub(crate) fn gift_art(&self, key: &str, image: &Image) {
        if self.pals.gift.is_some() && self.pals.gift_art.as_deref() == Some(key) {
            if let Some(ui) = self.ui() {
                let pals = ui.global::<crate::Pals>();
                pals.set_gift_cover(image.clone());
                pals.set_gift_has_cover(true);
            }
        }
    }

    pub(crate) fn give_track(&mut self, track: &Track) {
        let song = self.track_to_remote_spec(track);
        self.give(Word::Song { song, note: String::new() });
        // The one the lists show is already here.
        if let Some(cover) = self.art_for(&track.art_key, &track.art) {
            if let Some(ui) = self.ui() {
                let pals = ui.global::<crate::Pals>();
                pals.set_gift_cover(cover);
                pals.set_gift_has_cover(true);
            }
        }
    }

    pub(crate) fn give_target(&mut self, target: Target, card: Option<online::Card>) {
        let (title, subtitle, image) = match (&target, card) {
            (_, Some(card)) => (card.title, card.subtitle, card.thumbnail),
            (Target::Artist(id), None) => match self.artist_pages.get(id) {
                Some(page) => (page.name.clone(), "Artista".into(), page.image.clone()),
                None => return self.notify("Podrás compartirlo cuando termine de cargar".into()),
            },
            (_, None) => match self.online_lists.get(&target) {
                Some(list) => (list.name.clone(), String::new(), list.tracks.first().and_then(|t| t.thumbnail.clone())),
                None => return self.notify("Podrás compartirlo cuando termine de cargar".into()),
            },
        };
        match target {
            // A mix is made for whoever asks: what travels is its songs.
            Target::Radio(..) | Target::SongRadio(..) | Target::Shared(..) => match self.online_lists.get(&target).cloned() {
                Some(list) => {
                    let tracks: Vec<Track> = list.tracks.iter().map(|t| self.yt_track(t)).collect();
                    self.give_tracks(title, &tracks);
                }
                None => self.notify("Abre primero el mix para poder compartirlo".into()),
            },
            Target::Artist(ref id) if id.starts_with(LOCAL_ARTIST) => self.notify("Abre su página de YouTube Music para compartirlo".into()),
            target => self.give(Word::Music { target, title, subtitle, image, note: String::new() }),
        }
    }

    pub(crate) fn give_tracks(&mut self, name: String, tracks: &[Track]) {
        if tracks.is_empty() {
            return self.notify(format!("«{name}» está vacía"));
        }
        if tracks.len() > 100 {
            self.notify("Se mandarán las primeras 100 canciones".into());
        }
        let songs = tracks.iter().take(100).map(|t| self.track_to_remote_spec(t)).collect();
        self.give(Word::List { name, songs, note: String::new() });
    }

    pub(crate) fn give_room(&mut self) {
        if let Some(code) = self.jam_code() {
            self.give(Word::Room { code });
        }
    }

    pub(crate) fn give_pick(&mut self, id: &str) {
        if !self.pals.picked.remove(id) {
            self.pals.picked.insert(id.into());
        }
        self.push_pals();
    }

    pub(crate) fn give_send(&mut self, text: &str) {
        self.give_close();
        let Some(mut word) = self.pals.gift.take() else { return };
        if let Word::Song { note, .. } | Word::Music { note, .. } | Word::List { note, .. } = &mut word {
            *note = text.trim().into();
        }
        let to: Vec<String> = self.pals.picked.drain().collect();
        if let Word::Shared { code, .. } = &word {
            self.list_given(code, &to);
        }
        self.pals_send(&to, word);
    }

    pub(crate) fn give_close(&mut self) {
        if let Some(ui) = self.ui() {
            ui.global::<crate::Pals>().set_giving(false);
        }
    }

    fn pals_send(&mut self, to: &[String], word: Word) {
        let now = stats::now();
        let mut sent = Vec::new();
        let mut post = Vec::new();
        for friend in self.pals.book.friends.iter().filter(|f| to.contains(&f.id)) {
            if let Some(parcel) = self.pals.book.write(&friend.id, word.clone(), now) {
                post.push(parcel);
                sent.push(friend.name.clone());
            }
        }
        if sent.is_empty() {
            return self.notify("No se pudo enviar".into());
        }
        self.pals_do(Errands { post, ..Default::default() });
        let who = names(&sent);
        self.notify(if self.pals.here { format!("Enviado a {who}") } else { format!("Le llegará a {who} cuando haya conexión") });
    }

    /// What Koda sends by itself: nothing is said.
    pub(crate) fn pals_tell(&mut self, to: &[String], word: Word) {
        let now = stats::now();
        let mut post: Vec<Parcel> = to.iter().filter_map(|id| self.pals.book.write(id, word.clone(), now)).collect();
        post.iter_mut().for_each(|p| p.quiet = true);
        self.pals_do(Errands { post, ..Default::default() });
    }

    /// To write to a friend out of the blue: an answer to nothing, which every Koda understands.
    fn write_open(&mut self, id: &str) {
        let Some(name) = self.pals.book.friend(id).map(|f| f.name.clone()) else { return };
        self.pals.reply = Some((id.into(), String::new()));
        if let Some(ui) = self.ui() {
            let pals = ui.global::<crate::Pals>();
            pals.set_reply_title(format!("Escribir a {name}").into());
            pals.set_reply_text("Un saludo, una reacción o unas palabras.".into());
            pals.set_replying(true);
        }
    }

    /// To answer what a friend sent.
    pub(crate) fn reply_open(&mut self, notice: &str) {
        let Some(notice) = self.mail.notices.iter_mut().find(|n| n.id == notice) else { return };
        notice.read = true;
        let (Some(from), Some(word)) = (notice.from.clone(), notice.word.clone()) else { return };
        self.mail.save();
        self.push_mail();
        if self.pals.book.friend(&from).is_none() {
            return self.notify("Ya no son amigos en Koda".into());
        }
        let about = match word {
            Word::Song { song, .. } => song.title,
            Word::Music { title, .. } => title,
            Word::List { name, .. } => name,
            Word::Reply { about, text, .. } => if text.is_empty() { about } else { text },
            _ => return,
        };
        if let Some(ui) = self.ui() {
            let pals = ui.global::<crate::Pals>();
            pals.set_reply_title(format!("Responder a {}", self.pals_name(&from)).into());
            pals.set_reply_text(if about.is_empty() { String::new() } else { format!("«{about}»") }.into());
            pals.set_replying(true);
        }
        self.pals.reply = Some((from, about));
    }

    /// `kind` below zero: only words.
    pub(crate) fn reply_send(&mut self, kind: i32, text: &str) {
        let (kind, text) = (u8::try_from(kind).ok().filter(|k| *k < people::KINDS), people::words(text));
        if kind.is_none() && text.is_empty() {
            return;
        }
        if let Some(ui) = self.ui() {
            ui.global::<crate::Pals>().set_replying(false);
        }
        if let Some((to, about)) = self.pals.reply.take() {
            self.pals_send(&[to], Word::Reply { about: people::words(&about), kind, text });
        }
    }

    /// What a friend sent: opened, played, queued or kept.
    pub(crate) fn gift_action(&mut self, word: Word, action: &str) {
        match word {
            Word::Music { target, .. } => self.card_target_action(target, None, action),
            Word::Song { song, .. } => {
                let (title, artist, action) = (song.title.clone(), song.artist.clone(), action.to_string());
                if let Some(track) = self.resolve_remote_spec(song) {
                    return self.gift_play(vec![track], &action);
                }
                // From a file of theirs: the same song, on YouTube Music.
                self.notify(format!("Buscando «{title}» en YouTube Music…"));
                online::search(format!("{artist} {title}"), move |result| {
                    let _ = slint::invoke_from_event_loop(move || {
                        with_app(|app| match result.map(|found| found.tracks.into_iter().next()) {
                            Ok(Some(first)) => {
                                let track = app.yt_track(&first);
                                app.gift_play(vec![track], &action);
                            }
                            Ok(None) => app.notify(format!("No encontré «{title}» en YouTube Music")),
                            Err(error) => app.notify(format!("YouTube: {error}")),
                        })
                    });
                });
            }
            Word::List { name, songs, .. } => {
                let all = songs.len();
                let tracks: Vec<Track> = songs.into_iter().filter_map(|s| self.resolve_remote_spec(s)).collect();
                let missing = all - tracks.len();
                if tracks.is_empty() {
                    return self.notify("Son archivos de tu amigo: no se pueden oír aquí".into());
                }
                if action == "save" {
                    let id = playlists::next_id(&self.playlists);
                    self.playlists.push(Playlist { community: None, brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id, name, items: tracks.iter().map(Track::to_item).collect(), origin: None });
                    self.save_playlists();
                    self.uncover();
                    self.go(View::Playlist(id));
                } else {
                    self.gift_play(tracks, action);
                }
                if missing > 0 {
                    self.notify(format!("{missing} de {all} son archivos de tu amigo y no se pueden oír aquí"));
                }
            }
            Word::Room { code } => {
                if let Some(invite) = relay::Invite::parse(&code) {
                    if jam_ui::is_radio(&code) { self.jam_enter_radio(invite, None) } else { self.jam_enter(invite, None) }
                    if let Some(ui) = self.ui() {
                        ui.set_queue_compact(false);
                        ui.set_queue_open(true);
                    }
                }
            }
            Word::Shared { code, by, .. } => {
                if let Some(key) = crate::shared::Key::parse(&format!("{}{code}", crate::shared::MARK)) {
                    self.list_enter(key, by);
                }
            }
            Word::Welcome { .. } | Word::Profile { .. } | Word::Reply { .. } => {}
        }
    }

    fn gift_play(&mut self, tracks: Vec<Track>, action: &str) {
        match action {
            "enqueue" => self.append(tracks),
            _ => self.play_list(tracks, 0, false),
        }
    }

    // ---- the same friends on this person's devices -------------------------------------------------

    fn pals_ask_other(&mut self) {
        if self.connect_store.target.is_none() || self.pals.asking.is_some() {
            return;
        }
        let mut ticket = [0; 16];
        if ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut ticket).is_err() {
            return;
        }
        self.pals.asking = Some((Instant::now(), relay::hex(&ticket)));
        self.pals_ask_again();
    }

    fn pals_ask_again(&mut self) {
        let Some((since, ticket)) = self.pals.asking.clone() else { return };
        let Some(target) = self.connect_store.target.clone().filter(|_| since.elapsed() < ASKING) else {
            self.pals.asking = None;
            self.push_pals();
            return self.notify("Nadie aceptó en el otro dispositivo".into());
        };
        let request = connect::RpcRequest::Friends { ticket, book: Box::new(self.pals.book.for_another()) };
        std::thread::spawn(move || {
            let answer = connect::send_rpc(&target, request, Duration::from_secs(10));
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    if app.pals.asking.is_none() {
                        return;
                    }
                    let text = match answer {
                        Ok(connect::RpcResponse::FriendsWait) => return Timer::single_shot(Duration::from_secs(2), || with_app(App::pals_ask_again)),
                        Ok(connect::RpcResponse::Friends(book)) => {
                            if app.pals_join(*book) { "Listo: los mismos amigos en los dos dispositivos".into() } else { "Cada dispositivo tiene ya sus propios amigos".into() }
                        }
                        Ok(connect::RpcResponse::Error(error)) => error,
                        Ok(_) => "Actualiza Koda en el otro dispositivo".into(),
                        Err(error) => format!("No se pudo: {error}"),
                    };
                    app.pals.asking = None;
                    app.push_pals();
                    app.notify(text);
                })
            });
        });
    }

    pub(crate) fn pals_join(&mut self, other: Book) -> bool {
        let before = self.pals.book.me.clone();
        if !self.pals.book.join(other) {
            return false;
        }
        if self.pals.book.me != before {
            // Another mailbox from now on.
            self.pals.post = None;
            self.pals.here = false;
            self.pals.link = None;
        }
        self.pals_save();
        self.pals_connect();
        self.order(Order::Allow(self.pals.book.standing(stats::now())));
        self.push_pals();
        true
    }

    /// A paired device asks. Only the yes given here, for that very request, gives anything away.
    pub(crate) fn pals_asked(&mut self, ticket: String, book: Book) -> connect::RpcResponse {
        match &self.pals.asked {
            Asked::Yes(t) if *t == ticket => {
                self.pals.asked = Asked::No;
                if self.pals_join(book) {
                    self.notify("Listo: los mismos amigos en los dos dispositivos".into());
                    connect::RpcResponse::Friends(Box::new(self.pals.book.for_another()))
                } else {
                    connect::RpcResponse::Error("Cada dispositivo tiene ya sus propios amigos".into())
                }
            }
            Asked::Refused(t) if *t == ticket => {
                self.pals.asked = Asked::No;
                connect::RpcResponse::Error("No se aceptó en el otro dispositivo".into())
            }
            Asked::Waiting(t) if *t == ticket => connect::RpcResponse::FriendsWait,
            // Another one in between would get the yes meant for the first.
            Asked::Waiting(_) | Asked::Yes(_) => connect::RpcResponse::Error("Ya hay otra petición esperando. Prueba en un momento".into()),
            _ => {
                self.pals.asked = Asked::Waiting(ticket.clone());
                self.pals_show();
                Timer::single_shot(ASKING, move || {
                    with_app(|app| {
                        if matches!(&app.pals.asked, Asked::Waiting(t) | Asked::Yes(t) | Asked::Refused(t) if *t == ticket) {
                            app.pals.asked = Asked::No;
                            app.push_pals();
                        }
                    })
                });
                connect::RpcResponse::FriendsWait
            }
        }
    }

    // ---- a copy to keep ---------------------------------------------------------------------------

    pub(crate) fn pals_copy(&mut self, password: &str) {
        if password.chars().count() < 8 {
            return self.notify("Usa una contraseña de 8 caracteres o más".into());
        }
        let (book, password) = (self.pals.book.clone(), password.to_string());
        std::thread::spawn(move || {
            let copy = book.export(&password);
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    let Some(copy) = copy else { return app.notify("No se pudo hacer la copia".into()) };
                    #[cfg(target_os = "android")]
                    if let Err(error) = android::share_text(&copy) {
                        app.notify(error);
                    }
                    #[cfg(feature = "desktop")]
                    if let Some(file) = rfd::FileDialog::new().set_title("Guardar la copia de tus amigos").set_file_name("Amigos de Koda.txt").add_filter("Texto", &["txt"]).save_file() {
                        app.notify(match std::fs::write(file, copy) {
                            Ok(()) => "Copia guardada. Sin la contraseña no se puede abrir".into(),
                            Err(error) => format!("No se pudo guardar la copia: {error}"),
                        });
                    }
                    #[cfg(all(not(feature = "desktop"), not(target_os = "android")))]
                    let _ = (app, copy);
                })
            });
        });
    }

    /// `text`: the copy itself (pasted), or nothing to choose the file.
    pub(crate) fn pals_restore(&mut self, text: &str, password: &str) {
        #[allow(unused_mut)]
        let mut text = text.to_string();
        #[cfg(feature = "desktop")]
        if text.trim().is_empty() {
            let Some(file) = rfd::FileDialog::new().set_title("Copia de tus amigos").add_filter("Texto", &["txt"]).pick_file() else { return };
            text = std::fs::read_to_string(file).unwrap_or_default();
        }
        if !text.contains(friends::COPY) {
            return self.notify("Eso no es una copia de amigos de Koda".into());
        }
        let password = password.to_string();
        std::thread::spawn(move || {
            let book = Book::import(&text, &password);
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    let text = match book {
                        None => "La contraseña no es esa, o la copia está incompleta",
                        Some(book) if book.is_empty() => "Esa copia no tiene amigos",
                        Some(book) if app.pals_join(book.clone()) => "Tus amigos están de vuelta",
                        Some(_) => "Aquí ya tienes otros amigos: la copia no se puede juntar con ellos",
                    };
                    app.notify(text.into());
                })
            });
        });
    }

    // ---- what is seen -----------------------------------------------------------------------------

    pub(crate) fn push_pals(&mut self) {
        let Some(ui) = self.ui() else { return };
        let me = self.pals.book.me.clone();
        // Only what changed is touched: a row may have its menu or its numbers open.
        let rows = |list: Vec<friends::Friend>, shown: ModelRc<Pal>, app: &mut App| -> ModelRc<Pal> {
            let mut list: Vec<Pal> = list
                .into_iter()
                .map(|f| {
                    let photo = app.pals_face(&f.id);
                    Pal {
                        code: me.as_ref().map(|me| f.code(me)).unwrap_or_default().into(),
                        has_photo: photo.is_some(),
                        photo: photo.unwrap_or_default(),
                        picked: app.pals.picked.contains(&f.id),
                        muted: f.muted,
                        name: f.name.into(),
                        id: f.id.into(),
                    }
                })
                .collect();
            list.sort_by_key(|p| p.name.to_lowercase());
            if shown.row_count() != list.len() || shown.iter().zip(&list).any(|(a, b)| a.id != b.id) {
                return ModelRc::new(VecModel::from(list));
            }
            for (row, pal) in list.into_iter().enumerate() {
                if shown.row_data(row).as_ref() != Some(&pal) {
                    shown.set_row_data(row, pal);
                }
            }
            shown
        };
        let (friends, requests, mut asked) = (self.pals.book.friends.clone(), self.pals.book.requests.clone(), self.pals.book.asked.clone());
        // Friends again: one row is enough while they answer.
        asked.retain(|p| friends.iter().all(|f| f.id != p.friend.id));
        let pals = ui.global::<crate::Pals>();
        pals.set_friends(rows(friends, pals.get_friends(), self));
        pals.set_requests(rows(requests.into_iter().map(|p| p.friend).collect(), pals.get_requests(), self));
        pals.set_asked(rows(asked.into_iter().map(|p| p.friend).collect(), pals.get_asked(), self));
        pals.set_picked(self.pals.picked.len() as i32);
        pals.set_offered(self.pals.offer.is_some());
        pals.set_offer_name(self.pals.offer.as_ref().map(|(_, name)| name.as_str()).unwrap_or_default().into());
        pals.set_has_link(self.pals.link.is_some());
        if let Some(image) = self.pals_link_text().and_then(|link| jam_ui::qr(&link)) {
            pals.set_qr(image);
        }
        pals.set_online(self.pals.here || self.pals.book.me.is_none());
        pals.set_other(if self.connect_store.target.is_some() { self.there().into() } else { "".into() });
        pals.set_asking(self.pals.asking.is_some());
        pals.set_same_asked(matches!(self.pals.asked, Asked::Waiting(_)));
        // Answered here or on another device: it no longer asks.
        let waiting: HashSet<String> = self.pals.book.requests.iter().map(|p| format!("friend:{}", p.friend.id)).collect();
        let before = self.mail.notices.len();
        self.mail.notices.retain(|n| !n.id.starts_with("friend:") || waiting.contains(&n.id));
        if self.mail.notices.len() != before {
            self.mail.save();
            self.push_mail();
        }
    }
}

/// What each reaction says, for a system notice and for whoever cannot see the drawing.
fn felt(name: &str, kind: u8, about: &str) -> String {
    if about.is_empty() {
        return format!("{name} te manda una reacción");
    }
    match kind {
        0 => format!("A {name} le encanta «{about}»"),
        1 => format!("Para {name}, «{about}» es puro fuego"),
        2 => format!("A {name} le enamora «{about}»"),
        3 => format!("A {name} le hizo reír «{about}»"),
        4 => format!("A {name} le sorprendió «{about}»"),
        _ => format!("A {name} le pone a bailar «{about}»"),
    }
}

/// "Artista · «lo que escribió»".
fn says(what: &str, note: &str) -> String {
    match (what.is_empty(), note.is_empty()) {
        (_, true) => what.into(),
        (true, false) => format!("«{note}»"),
        _ => format!("{what} · «{note}»"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_answers_nothing_is_told_as_a_message() {
        let told = |about: &str, kind, text: &str| {
            let word = Word::Reply { about: about.into(), kind, text: text.into() };
            let notice = notice_of(&Book::default(), News::Word { from: "x".into(), id: "1".into(), at: 5, word }, 5).unwrap();
            (notice.title, notice.text)
        };
        assert_eq!(told("", None, "Hola"), ("Alguien te escribió".into(), "Hola".into()));
        assert_eq!(told("Peaje", None, "Hola"), ("Alguien responde a «Peaje»".into(), "Hola".into()));
        assert_eq!(told("", Some(1), "").0, "Alguien te manda una reacción");
        assert_eq!(told("Peaje", Some(1), "").0, "Para Alguien, «Peaje» es puro fuego");
    }
}
