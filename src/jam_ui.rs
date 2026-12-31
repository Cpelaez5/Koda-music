//! «Escuchar juntos» in the app: while in a room its queue takes the place of the user's own, what
//! they press is asked to whoever leads, and this device keeps in time with the common clock.

use super::*;
use base64::engine::{Engine, general_purpose::URL_SAFE_NO_PAD as B64_URL};
use jam::{Correction, Keeper};
use people::{Pace, Say};
use relay::{Invite, Relay, Why};
use room::{Ask, Room};

const SERVER: &str = "wss://koda-relay.koda-music.workers.dev";

/// Koda's server. Debug builds and `--features local-relay` only: `relay.txt` next to the settings may name one on this same
/// device (`ws://127.0.0.1:8787`, which `adb reverse` takes to the PC), to try a phone with no
/// network. No other address is accepted.
pub(crate) fn server() -> &'static str {
    #[cfg(any(debug_assertions, feature = "local-relay"))]
    {
        static LOCAL: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        let local = LOCAL.get_or_init(|| {
            let text = std::fs::read_to_string(paths::config().join("relay.txt")).ok()?;
            let port: u16 = text.trim().strip_prefix("ws://127.0.0.1:")?.parse().ok()?;
            Some(format!("ws://127.0.0.1:{port}"))
        });
        if let Some(local) = local {
            return local;
        }
    }
    SERVER
}
/// An invitation is a link to Koda's page, which opens the app or says how to get it. The key goes
/// after the `#`: browsers do not send that part to anyone.
const LINK: &str = "https://koda-player.pages.dev/jam#";
/// What every way of writing it has before the key: the link, `koda://jam#` and `koda-jam#`.
const MARK: &str = "jam#";

/// The user's own queue, put away until they leave.
struct Own {
    queue: Vec<Track>,
    order: Vec<usize>,
    index: Option<usize>,
    position: f64,
}

pub(crate) struct Jam {
    relay: Relay,
    invite: Invite,
    serial: u64,
    me: String,
    leader: String,
    people: Vec<String>,
    room: Room,
    /// What a new room begins with.
    first: Option<(Vec<connect::RemoteTrackSpec>, f64)>,
    /// Entered as a radio: an empty room means it is off the air, not that a room begins.
    radio: bool,
    /// One's own, to be put on the air as soon as there is a clock.
    station: Option<station::Station>,
    inside: bool,
    lost: bool,
    own: Own,
    /// The room's song this device has loaded, and whether it is ready to sound.
    loaded: Option<u64>,
    ready: bool,
    /// Couldn't be played here: silent until the next one.
    failed: bool,
    /// Silent only here (a call, the headphones came off, the sleep timer): the room goes on.
    held: bool,
    keeper: Keeper,
    ahead: Vec<f64>,
    heard: f64,
    /// Nothing measured before this counts (just started or jumped).
    settle: f64,
    speed: f64,
    /// How late this device sounds after being told to: it starts that much further on.
    lag: f64,
    /// Jumps left in this song to land on time; after them, only a little faster or slower.
    jumps: u8,
    /// The others' pictures, and how much each may still react.
    faces: HashMap<String, Image>,
    paces: HashMap<String, Pace>,
    talks: HashMap<String, Pace>,
}

/// A reaction on screen, and when it came.
pub(crate) struct Risen {
    shown: Reaction,
    since: Instant,
}

/// Reactions on screen at once, how long each lasts, and how close two equal ones must come to be
/// one with a number.
const MAX_RISEN: usize = 12;
const RISE: Duration = Duration::from_millis(2300);
const TOGETHER: Duration = Duration::from_millis(700);
/// Messages on screen at once.
const MAX_TALKS: usize = 3;

impl Jam {
    fn leads(&self) -> bool {
        self.inside && self.me == self.leader
    }

    /// May pause, skip and order. In a radio, only its maker.
    fn decides(&self) -> bool {
        self.inside && self.room.decides(&self.me, self.leads())
    }

    /// The one who can close it and say who decides.
    fn owns(&self) -> bool {
        self.inside && self.room.radio.as_ref().map_or(self.leads(), |r| r.owner == self.me)
    }

    fn is_radio(&self) -> bool {
        self.radio || self.room.radio.is_some()
    }

    /// The room or the radio, in a sentence.
    fn place(&self) -> &'static str {
        if self.is_radio() { "la radio" } else { "la sala" }
    }

    fn name(&self, who: &str) -> String {
        if who == self.me {
            return "Tú".into();
        }
        self.room.name(who).unwrap_or("Alguien").to_string()
    }
}

/// What someone pasted is an invitation.
pub(crate) fn invitation(text: &str) -> Option<Invite> {
    // Alone, or inside the whole message it came in.
    let at = text.find(MARK)?;
    Invite::parse(text[at..].split_whitespace().next()?)
}

/// Who invites, as the link says it: only a name to show, nothing proves it.
fn inviter(text: &str) -> String {
    name_in(text, MARK)
}

/// The link says it opens a radio.
pub(crate) fn is_radio(text: &str) -> bool {
    let link = text.find(MARK).and_then(|at| text[at..].split_whitespace().next()).unwrap_or(text);
    link.split('&').skip(1).any(|part| part == "r=1")
}

pub(crate) fn name_in(text: &str, mark: &str) -> String {
    let link = text.find(mark).and_then(|at| text[at..].split_whitespace().next()).unwrap_or_default();
    let name = link.split('&').find_map(|part| part.strip_prefix("n=")).filter(|n| n.len() <= 200);
    let name = name.and_then(|n| B64_URL.decode(n).ok()).and_then(|bytes| String::from_utf8(bytes).ok());
    connect::sanitize_str(&name.unwrap_or_default(), 32)
}

/// The invitation Koda was opened with, until there is a window to ask in.
static WAITING: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub(crate) fn wait_with(link: String) {
    if let Ok(mut waiting) = WAITING.lock() {
        *waiting = Some(link);
    }
}

/// This Koda's secret: the same person when it enters a room again.
pub(crate) fn device() -> Option<[u8; 32]> {
    let file = paths::config().join("jam.key");
    if let Some(key) = vault::read_file(&file).and_then(|k| k.try_into().ok()) {
        return Some(key);
    }
    let mut key = [0; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut key).ok()?;
    vault::write_file(&file, &key);
    Some(key)
}

/// The same song for whoever looks for it.
fn song_key(song: &connect::RemoteTrackSpec) -> String {
    format!("{}\n{}", song.title.to_lowercase(), song.artist.to_lowercase())
}

/// One pixel per square, with the white margin readers need.
pub(crate) fn qr(text: &str) -> Option<Image> {
    let code = qrcodegen::QrCode::encode_text(text, qrcodegen::QrCodeEcc::Medium).ok()?;
    let side = code.size() + 8;
    let mut buffer = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(side as u32, side as u32);
    for (i, pixel) in buffer.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i as i32 % side - 4, i as i32 / side - 4);
        let shade = if code.get_module(x, y) { 0 } else { 255 };
        *pixel = slint::Rgb8Pixel { r: shade, g: shade, b: shade };
    }
    Some(Image::from_rgb8(buffer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_invitation_is_found_inside_its_message() {
        let invite = Invite::new().unwrap();
        let code = format!("{LINK}{}", invite.code());
        assert!(invitation(&format!("koda-jam#{}", invite.code())).is_some());
        assert!(invitation(&format!("koda://jam#{}", invite.code())).is_some());
        assert!(invitation(&code) == Some(invite.clone()));
        assert!(invitation(&format!("Escucha conmigo:\n\n{code}\n¡Ven!")).is_some());
        assert!(invitation("koda-jam#").is_none());
        assert!(inviter(&code).is_empty());
        let named = format!("Escucha conmigo: {code}&n={} ahora", B64_URL.encode("Lucía\n"));
        assert!(invitation(&named).is_some());
        assert_eq!(inviter(&named), "Lucía");
        assert!(inviter(&format!("{code}&n=%%%")).is_empty());
        assert!(invitation("koda jam").is_none());
        let radio = format!("Escucha mi radio «Noche»: {code}&r=1&n={}", B64_URL.encode("Lucía"));
        assert!(is_radio(&radio) && is_radio(&format!("{}&r=1", invite.code())) && !is_radio(&named) && !is_radio(&code));
        assert_eq!(inviter(&radio), "Lucía");
        assert!(invitation(&radio).is_some());
    }
}

impl App {
    /// A room of one's own, beginning with what is playing.
    pub(crate) fn jam_start(&mut self) {
        let from = self.index.and_then(|i| self.order.iter().position(|&o| o == i)).unwrap_or(0);
        let songs: Vec<_> = self.order.iter().skip(from).take(100).filter_map(|&i| self.queue.get(i)).map(|t| self.track_to_remote_spec(t)).collect();
        match Invite::new() {
            Ok(invite) => self.jam_enter(invite, Some((songs, self.position))),
            Err(error) => self.notify(error),
        }
    }

    pub(crate) fn jam_join(&mut self, text: &str) {
        match invitation(text) {
            Some(invite) if is_radio(text) => self.jam_enter_radio(invite, None),
            Some(invite) => self.jam_enter(invite, None),
            None if self.pals_invited(text) || self.list_invited(text) => {}
            None => self.notify("Eso no es una invitación de Koda. Copia el enlace entero".into()),
        }
    }

    /// `mine`: what this person's own radio plays.
    pub(crate) fn jam_enter_radio(&mut self, invite: Invite, mine: Option<station::Station>) {
        self.jam_enter(invite.clone(), None);
        if let Some(jam) = self.jam.as_mut().filter(|j| j.invite == invite && !j.inside) {
            jam.radio = true;
            jam.station = mine;
        }
        self.push_jam();
    }

    pub(crate) fn jam_enter(&mut self, invite: Invite, first: Option<(Vec<connect::RemoteTrackSpec>, f64)>) {
        if self.connect_remote_active {
            return self.notify(format!("Deja de controlar {} para escuchar en grupo", self.there()));
        }
        if self.jam.as_ref().is_some_and(|j| j.invite == invite) {
            return;
        }
        self.jam_leave();
        let Some(key) = device() else { return self.notify("No se pudo entrar en la sala".into()) };
        self.jam_serial += 1;
        let serial = self.jam_serial;
        let relay = Relay::enter(server(), &invite, &key, move |event| {
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.jam_event(serial, event)));
        });
        let own = Own { queue: self.queue.clone(), order: self.order.clone(), index: self.index, position: self.position };
        self.jam = Some(Jam {
            relay,
            invite,
            serial,
            me: String::new(),
            leader: String::new(),
            people: Vec::new(),
            room: Room::default(),
            first,
            radio: false,
            station: None,
            inside: false,
            lost: false,
            own,
            loaded: None,
            ready: false,
            failed: false,
            held: false,
            keeper: Keeper::default(),
            ahead: Vec::new(),
            heard: -1.0,
            settle: 0.0,
            speed: 1.0,
            lag: 0.0,
            jumps: 2,
            faces: HashMap::new(),
            paces: HashMap::new(),
            talks: HashMap::new(),
        });
        self.stretch = None;
        self.push_stretch();
        self.jam_timer.start(TimerMode::Repeated, Duration::from_millis(40), || with_app(App::jam_tick));
        self.push_jam();
    }

    /// Out, and back to what the user had: the same song goes on if it is one of theirs,
    /// otherwise their queue waits, paused.
    pub(crate) fn jam_leave(&mut self) {
        let Some(jam) = self.jam.take() else { return };
        self.jam_timer.stop();
        let was_inside = jam.inside;
        drop(jam.relay);
        self.engine.send(Command::Rate(self.settings.rate));
        if was_inside {
            let heard = self.index.and_then(|i| self.queue.get(i)).map(|t| (t.title.clone(), t.artist.clone(), self.position, self.playing));
            self.engine.send(Command::Stop);
            self.queue = jam.own.queue;
            self.order = jam.own.order;
            self.index = None;
            self.render_queue();
            let same = heard.and_then(|(title, artist, at, playing)| {
                let row = self.order.iter().copied().find(|&i| self.queue.get(i).is_some_and(|t| t.title == title && t.artist == artist))?;
                Some((row, at, playing))
            });
            let back = same.or(jam.own.index.map(|i| (i, jam.own.position, false)));
            if let Some((row, start_at, autoplay)) = back {
                let Some(source) = self.queue.get(row).map(|t| t.source.clone()) else { return self.push_jam() };
                let id = self.new_id(row);
                self.engine.send(Command::Load { id, source, autoplay, start_at });
                self.set_current(row);
                self.render_queue();
            } else {
                self.show_nothing();
                #[cfg(any(feature = "desktop", target_os = "android"))]
                self.update_system_media();
            }
        }
        self.radio_sounds("");
        self.push_jam();
    }

    /// Whoever leads closes the room for everyone.
    pub(crate) fn jam_end(&mut self) {
        let radio = self.jam.as_ref().and_then(|j| j.room.radio.as_ref()).map(|r| r.name.clone());
        if radio.is_none_or(|name| self.radio_sure(&name)) {
            self.jam_close();
        }
    }

    pub(crate) fn jam_close(&mut self) {
        if let Some(jam) = self.jam.as_ref().filter(|j| j.owns()) {
            jam.relay.end();
        }
    }

    fn jam_event(&mut self, serial: u64, event: relay::Event) {
        use relay::Event as E;
        let named = self.jam_name();
        let Some(jam) = self.jam.as_mut().filter(|j| j.serial == serial) else { return };
        match event {
            E::Here { me, leader, people, state } => {
                let first_time = !jam.inside;
                (jam.me, jam.leader, jam.people) = (me, leader, people);
                (jam.inside, jam.lost) = (true, false);
                if let Some(room) = state.as_deref().and_then(Room::received) {
                    jam.room = room;
                }
                // Nobody has it on the air. Going in made it this person's: that is undone.
                if jam.radio && jam.station.is_none() && jam.room.radio.is_none() && jam.leads() {
                    jam.inside = !first_time;
                    return jam.relay.end();
                }
                if first_time {
                    self.index = None;
                    self.engine.send(Command::Stop);
                }
                self.jam_ask(Ask::Name(named));
                self.jam_show_face(None);
                self.jam_show();
                self.jam_learn();
            }
            E::Came(who) => {
                if !jam.people.contains(&who) {
                    jam.people.push(who.clone());
                }
                self.jam_show_face(Some(&who));
                self.jam_settle();
            }
            E::Left(who) => {
                jam.people.retain(|p| *p != who);
                jam.faces.remove(&who);
                jam.paces.remove(&who);
                let name = jam.name(&who);
                let place = jam.place();
                self.notify(format!("{name} salió de {place}"));
                self.jam_settle();
            }
            E::Leader(who) => {
                let before = std::mem::replace(&mut jam.leader, who);
                if jam.leads() && before != jam.leader {
                    // The room goes on from what this device knew.
                    let took_over = !before.is_empty();
                    self.jam_keep();
                    if took_over && !self.jam.as_ref().is_some_and(Jam::is_radio) {
                        self.notify("Ahora diriges tú la sala".into());
                    }
                }
                if self.jam.as_ref().is_some_and(|j| j.room.name(&j.me) != Some(named.as_str())) {
                    self.jam_ask(Ask::Name(named));
                }
            }
            E::Said { from, text } => {
                if let Some(say) = Say::received(&text) {
                    return self.jam_heard_say(from, say);
                }
                if !jam.leads() {
                    return;
                }
                let (Some(ask), Some(time)) = (Ask::received(&text), jam.relay.time()) else { return };
                let new_name = matches!(ask, Ask::Name(_)) && jam.room.name(&from).is_none();
                if jam.room.apply(ask, &from, false, time) {
                    jam.room.settle(&jam.people, time);
                    let name = jam.name(&from);
                    self.jam_keep();
                    self.jam_show();
                    if new_name {
                        let place = self.jam.as_ref().map_or("la sala", Jam::place);
                        self.notify(format!("{name} entró en {place}"));
                    }
                }
                return;
            }
            E::State(text) => {
                if let Some(room) = Room::received(&text).filter(|_| !jam.leads()) {
                    let before = jam.room.radio.is_some().then(|| jam.decides());
                    jam.room = room;
                    let now = jam.decides();
                    self.jam_show();
                    self.jam_learn();
                    match before {
                        Some(false) if now => self.notify("Ahora moderas esta radio: puedes saltar, ordenar y quitar canciones".into()),
                        Some(true) if !now => self.notify("Ya no moderas esta radio".into()),
                        _ => {}
                    }
                }
                return;
            }
            E::Lost => jam.lost = true,
            E::Out(why) => {
                let radio = jam.is_radio().then(|| (jam.invite.code(), jam.room.radio.is_some()));
                self.jam_leave();
                if let (Some((code, on_air)), Why::Ended) = (&radio, &why) {
                    if *on_air {
                        self.radio_gone(code);
                    }
                    return self.notify(if *on_air { "La radio se cerró" } else { "Esta radio está apagada. Sonará cuando la encienda quien la creó" }.into());
                }
                return self.notify(
                    match why {
                        Why::PutOut | Why::Full if radio.is_some() => if why == Why::Full { "La radio está llena" } else { "Te sacaron de la radio" },
                        Why::Ended => "La sala terminó",
                        Why::PutOut => "Quien dirige te sacó de la sala",
                        Why::Full => "La sala está llena",
                        Why::Elsewhere => "Entraste en la sala desde otra ventana de Koda",
                    }
                    .into(),
                );
            }
        }
        self.push_jam();
    }

    pub(crate) fn jam_name(&self) -> String {
        let own = self.settings.jam_name.trim();
        if !own.is_empty() {
            return own.to_string();
        }
        // Never the device's own name: it often carries the person's.
        if cfg!(target_os = "android") { "Alguien desde un teléfono" } else { "Alguien desde un PC" }.into()
    }

    pub(crate) fn jam_rename(&mut self, name: &str) {
        self.settings.jam_name = connect::sanitize_str(name.trim(), 32);
        if let Some(ui) = self.ui() {
            ui.set_jam_name(self.settings.jam_name.as_str().into());
        }
        self.persist_soon();
        let name = self.jam_name();
        self.jam_ask(Ask::Name(name));
        self.push_pals();
        self.pals_profile_soon();
    }

    fn jam_keep(&self) {
        if let Some(jam) = &self.jam {
            if let Ok(text) = serde_json::to_vec(&jam.room) {
                jam.relay.keep(text);
            }
        }
    }

    /// Does it if this device leads; otherwise asks whoever does.
    fn jam_ask(&mut self, ask: Ask) {
        let Some(jam) = self.jam.as_mut().filter(|j| j.inside) else { return };
        if !jam.leads() {
            if let Ok(text) = serde_json::to_vec(&ask) {
                jam.relay.say_to(&jam.leader, text);
            }
            return;
        }
        // Whoever opens a room says their name before its clock is known.
        let time = match (jam.relay.time(), &ask) {
            (Some(time), _) => time,
            (None, Ask::Name(_)) => 0.0,
            (None, _) => return,
        };
        let me = jam.me.clone();
        if jam.room.apply(ask, &me, true, time) {
            self.jam_keep();
            self.jam_show();
        }
    }

    /// Who is here changed: maybe the votes to skip are enough now.
    fn jam_settle(&mut self) {
        self.render_queue();
        let Some(jam) = self.jam.as_mut().filter(|j| j.leads()) else { return };
        let Some(time) = jam.relay.time() else { return };
        if jam.room.settle(&jam.people, time) {
            self.jam_keep();
            self.jam_show();
        }
    }

    /// Votes of the song in a place of the queue, and whether one is mine, if it can be voted.
    /// Alone there is nobody to agree with.
    pub(crate) fn jam_votes_of(&self, place: usize) -> Option<(i32, bool)> {
        let jam = self.jam.as_ref().filter(|j| j.room.rules.by_votes && j.people.len() > 1)?;
        let song = jam.room.songs.get(place)?;
        jam.room.waits(song.id)?;
        Some((song.votes.len() as i32, song.votes.contains(&jam.me)))
    }

    /// The arrow of a waiting song: votes for it, or takes the vote back.
    pub(crate) fn jam_votes(&mut self, row: usize) {
        let Some(jam) = &self.jam else { return };
        if let Some(song) = jam.room.songs.get(row) {
            let (id, up) = (song.id, !song.votes.contains(&jam.me));
            self.jam_ask(Ask::Vote { id, up });
        }
    }

    /// The same, for what only some may do.
    fn jam_control(&mut self, ask: Ask) {
        let Some(jam) = &self.jam else { return };
        if jam.is_radio() && !jam.decides() {
            return self.notify("Aquí deciden quien creó la radio y sus moderadores. Tú puedes pedir canciones".into());
        }
        if !jam.decides() {
            let name = jam.name(&jam.leader);
            let votes = jam.room.rules.by_votes && matches!(ask, Ask::Move { .. } | Ask::Play(_));
            return self.notify(if votes { "La cola va por votos: usa la flecha de la canción".into() } else { format!("La sala la dirige {name}") });
        }
        self.jam_ask(ask);
    }

    /// Who decides what plays: 0 whoever leads, 1 the votes, 2 everyone.
    /// Something about someone who is here: "mod", "unmod" or "out".
    pub(crate) fn jam_person(&mut self, who: &str, action: &str) {
        let Some(jam) = self.jam.as_ref() else { return };
        if who == jam.me || !jam.people.iter().any(|p| p == who) {
            return;
        }
        let name = jam.name(who);
        let place = jam.place();
        if action == "out" {
            jam.relay.put_out(who);
            if jam.room.radio.is_some() && jam.owns() {
                self.jam_moderate(who, false);
            }
            return self.notify(format!("{name} ya no está en {place}"));
        }
        if !jam.owns() {
            return;
        }
        let on = action == "mod";
        self.jam_moderate(who, on);
        let named = self.jam.as_ref().and_then(|j| j.room.radio.as_ref()).is_some_and(|r| r.mods.iter().any(|m| m == who));
        self.notify(match (on, named) {
            (true, true) => format!("{name} ahora modera la radio contigo"),
            (true, false) => format!("Una radio puede tener hasta {} moderadores", station::MAX_MODS),
            _ => format!("{name} ya no es moderador"),
        });
    }

    fn jam_moderate(&mut self, who: &str, on: bool) {
        self.jam_ask(Ask::Moderate { who: who.into(), on });
        let Some(jam) = self.jam.as_ref() else { return };
        let Some(mods) = jam.room.radio.as_ref().map(|r| r.mods.clone()) else { return };
        jam.relay.mods(mods.clone());
        let code = jam.invite.code();
        self.radio_mods(&code, mods);
        self.push_jam();
    }

    pub(crate) fn jam_rules(&mut self, mode: i32) {
        let Some(jam) = self.jam.as_mut().filter(|j| j.leads() && j.decides()) else { return };
        let radio = jam.room.radio.is_some();
        jam.room.rules.all_control = mode == 2 && !radio;
        jam.room.rules.by_votes = mode == 1;
        jam.room.skip_votes.clear();
        self.jam_keep();
        self.jam_show();
        self.notify(
            match mode {
                1 => "La cola va por votos",
                2 => "Todos pueden ordenar, pausar y saltar",
                _ if radio => "La cola ya no va por votos",
                _ => "Solo tú ordenas, pausas y saltas",
            }
            .into(),
        );
    }

    // ---- what the user presses. Each says whether a room took it --------------------------------

    pub(crate) fn jam_adds(&mut self, tracks: &[Track], next: bool) -> bool {
        let Some(jam) = &self.jam else { return false };
        if !jam.inside {
            let place = jam.place();
            self.notify(format!("Entrando en {place}…"));
            return true;
        }
        let songs: Vec<_> = tracks.iter().take(25).map(|t| self.track_to_remote_spec(t)).collect();
        let jumps = next && jam.decides();
        let radio = jam.is_radio() && !jumps;
        let n = if jam.room.rules.by_votes && !jumps { songs.iter().filter(|s| jam.room.waiting_like(s).is_none()).count() } else { songs.len() };
        self.jam_ask(Ask::Add { songs, next });
        self.notify(if n == 0 { "Ya estaba en la cola: tiene tu voto".into() } else if radio { format!("{} a la radio", count(n, "canción pedida", "canciones pedidas")) } else { format!("{} en la sala", count(n, "canción añadida", "canciones añadidas")) });
        true
    }

    pub(crate) fn jam_toggles(&mut self) -> bool {
        let Some(jam) = self.jam.as_mut() else { return false };
        let playing = jam.room.playing;
        // A radio waits for nobody: a pause is only one's own.
        let radio = jam.is_radio();
        let may = !radio && jam.decides();
        if std::mem::take(&mut jam.held) && (playing || !may) {
            self.push_jam();
        } else if may {
            self.jam_ask(Ask::Pause(playing));
        } else if playing {
            self.jam_hold();
            self.notify(if radio { "En pausa solo para ti. La radio sigue" } else { "En pausa solo para ti. La sala sigue" }.into());
        } else {
            self.notify("Quien dirige la sala la tiene en pausa".into());
        }
        true
    }

    /// Silence here, without stopping the others.
    pub(crate) fn jam_hold(&mut self) -> bool {
        let Some(jam) = self.jam.as_mut() else { return false };
        jam.held = true;
        self.engine.send(Command::Pause);
        self.push_jam();
        true
    }

    pub(crate) fn jam_skips(&mut self) -> bool {
        let Some(jam) = &self.jam else { return false };
        if let Some(id) = jam.room.current {
            if jam.room.rules.by_votes && !jam.decides() {
                let up = !jam.room.skip_votes.contains(&jam.me);
                self.jam_ask(Ask::VoteSkip { id, up });
                self.notify(if up { "Votaste por saltar esta canción" } else { "Quitaste tu voto para saltar" }.into());
                return true;
            }
            self.jam_control(Ask::Skip(id));
        }
        true
    }

    pub(crate) fn jam_seeks(&mut self, to: f64) -> bool {
        let Some(jam) = &self.jam else { return false };
        if jam.is_radio() {
            self.notify("La radio suena en directo: no se puede adelantar ni atrasar".into());
            return true;
        }
        self.jam_control(Ask::Seek(to));
        true
    }

    pub(crate) fn jam_plays(&mut self, row: usize) -> bool {
        let Some(jam) = &self.jam else { return false };
        if let Some(id) = jam.room.songs.get(row).map(|s| s.id) {
            self.jam_control(Ask::Play(id));
        }
        true
    }

    pub(crate) fn jam_removes(&mut self, row: usize) -> bool {
        let Some(jam) = &self.jam else { return false };
        if let Some((id, mine)) = jam.room.songs.get(row).map(|s| (s.id, s.by == jam.me)) {
            if mine { self.jam_ask(Ask::Remove(id)) } else { self.jam_control(Ask::Remove(id)) }
        }
        true
    }

    /// `to`: the row it ends up in.
    pub(crate) fn jam_moves(&mut self, from: usize, to: usize) -> bool {
        let Some(jam) = &self.jam else { return false };
        let mut ids: Vec<u64> = jam.room.songs.iter().map(|s| s.id).collect();
        if from < ids.len() && to < ids.len() && from != to {
            let id = ids.remove(from);
            let after = to.checked_sub(1).map(|i| ids[i]);
            self.jam_control(Ask::Move { id, after });
        }
        true
    }

    pub(crate) fn jam_plays_next(&mut self, row: usize) -> bool {
        let Some(jam) = &self.jam else { return false };
        let after = jam.room.current;
        if let Some(id) = jam.room.songs.get(row).map(|s| s.id).filter(|id| Some(*id) != after) {
            self.jam_control(Ask::Move { id, after });
        }
        true
    }

    /// Things that make no sense when everyone hears the same.
    pub(crate) fn jam_says_no(&mut self, what: &str) -> bool {
        if self.jam.is_some() {
            self.notify(format!("{what}: no disponible mientras escuchas en grupo"));
        }
        self.jam.is_some()
    }

    // ---- sound ----------------------------------------------------------------------------------

    /// The room's queue, as the app's own.
    fn jam_show(&mut self) {
        let Some(jam) = &self.jam else { return };
        let songs = jam.room.songs.clone();
        let now = jam.room.now();
        self.queue = songs
            .into_iter()
            .map(|s| {
                let spec = s.song;
                let found = self.jam_found.get(&song_key(&spec)).cloned().flatten();
                self.resolve_remote_spec(spec.clone()).or_else(|| found.map(|t| self.yt_track(&t))).unwrap_or_else(|| {
                    // Only on the disk of whoever added it.
                    let item = Item::Local { path: PathBuf::new(), title: spec.title, artist: spec.artist, album: spec.album, duration: spec.duration, art_key: String::new() };
                    Track::from_item(&item, self.settings.prefer_opus, &HashMap::new())
                })
            })
            .collect();
        self.order = (0..self.queue.len()).collect();
        // The ids given to the engine speak of places in the queue before this.
        self.ids.clear();
        self.index = now;
        let current = self.jam.as_ref().and_then(|j| j.room.current);
        if self.jam.as_ref().is_some_and(|j| j.loaded != current) {
            self.jam_load(current, now);
        } else if let Some(now) = now {
            self.ids.insert(self.next_id, now);
        }
        self.render_queue();
        self.push_jam();
        self.jam_seek();
    }

    /// A song that is only a file of someone else's may be on YouTube Music: it is looked for a
    /// little before its turn.
    fn jam_seek(&mut self) {
        let Some(jam) = self.jam.as_ref().filter(|_| !self.jam_seeking) else { return };
        let songs: Vec<connect::RemoteTrackSpec> = jam.room.now().map_or(&[][..], |now| &jam.room.songs[now..]).iter().take(4).map(|s| s.song.clone()).filter(|s| s.yt_id.is_none()).collect();
        let missing: Vec<_> = songs.into_iter().filter(|s| !self.jam_found.contains_key(&song_key(s)) && self.resolve_remote_spec(s.clone()).is_none()).collect();
        if missing.is_empty() {
            return;
        }
        self.jam_seeking = true;
        let asked = missing.iter().map(|s| spotify::Song { title: s.title.clone(), artists: s.artist.split(", ").map(str::to_string).collect(), duration: s.duration }).collect();
        online::match_songs(asked, move |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.jam_seeking = false;
                    let Ok(found) = result else { return };
                    let keys: Vec<String> = missing.iter().map(song_key).collect();
                    for (song, track) in missing.into_iter().zip(found) {
                        let track = track.map(|t| YtTrack { title: song.title.clone(), artist: song.artist.clone(), ..t });
                        app.jam_found.insert(song_key(&song), track);
                    }
                    // The one that should be sounding was among them.
                    if let Some(jam) = app.jam.as_mut() {
                        let now = jam.room.now().map(|n| song_key(&jam.room.songs[n].song));
                        if jam.failed && !jam.ready && now.is_some_and(|n| keys.contains(&n) && app.jam_found.get(&n).is_some_and(Option::is_some)) {
                            jam.loaded = None;
                        }
                        app.jam_show();
                    }
                })
            });
        });
    }

    /// What a radio says of itself is remembered, to come back to it.
    fn jam_learn(&mut self) {
        let Some(jam) = self.jam.as_ref() else { return };
        let Some(radio) = &jam.room.radio else { return };
        let (code, name) = (jam.invite.code(), radio.name.clone());
        let cover = jam.room.songs.iter().find_map(|s| s.song.thumbnail.clone());
        self.radio_heard(&code, &name, cover);
        self.radio_sounds(&code);
    }

    /// The song is over for everyone.
    fn jam_over(&mut self, id: u64) {
        let Some(jam) = self.jam.as_mut().filter(|j| j.leads()) else { return };
        let Some(time) = jam.relay.time() else { return };
        if jam.room.over(id, time) {
            self.jam_keep();
            self.jam_show();
        }
    }

    fn jam_load(&mut self, current: Option<u64>, now: Option<usize>) {
        let time = self.jam.as_ref().and_then(|j| j.relay.time());
        let Some(jam) = self.jam.as_mut() else { return };
        // What a radio left written may have ended hours ago: with the clock it is known.
        if jam.room.radio.is_some() && time.is_none() {
            jam.loaded = None;
            return;
        }
        jam.loaded = current;
        (jam.ready, jam.failed) = (false, false);
        jam.ahead.clear();
        jam.keeper = Keeper::default();
        jam.jumps = 2;
        let start_at = time.map_or(0.0, |t| jam.room.anchor().position_at(t)).max(0.0);
        let Some(track) = now.and_then(|n| self.queue.get(n).cloned()) else {
            self.index = None;
            return self.engine.send(Command::Stop);
        };
        let index = now.unwrap_or(0);
        self.jam_speed(1.0);
        self.set_current(index);
        if matches!(&track.source, Source::File(path) if path.as_os_str().is_empty()) {
            if let Some(jam) = self.jam.as_mut() {
                jam.failed = true;
            }
            self.engine.send(Command::Stop);
            let sought = self.jam.as_ref().and_then(|j| j.room.now().map(|n| song_key(&j.room.songs[n].song))).is_some_and(|k| self.jam_found.contains_key(&k));
            return self.notify(if sought { format!("«{}» no está disponible aquí. Vuelves a oír en la siguiente", track.title) } else { format!("Buscando «{}»…", track.title) });
        }
        let id = self.new_id(index);
        self.engine.send(Command::Load { id, source: track.source, autoplay: false, start_at });
    }

    fn jam_speed(&mut self, speed: f64) {
        if let Some(jam) = self.jam.as_mut() {
            jam.speed = speed;
            self.engine.send(Command::Rate(speed as f32));
        }
    }

    /// The engine has it ready.
    pub(crate) fn jam_ready(&mut self) {
        if let Some(jam) = self.jam.as_mut() {
            jam.ready = true;
        }
    }

    pub(crate) fn jam_failed(&mut self, message: &str) -> bool {
        let Some(jam) = self.jam.as_mut() else { return false };
        jam.failed = true;
        self.notify(format!("No suena aquí: {message}"));
        true
    }

    /// Starts, stops and moves on when the common clock says so.
    fn jam_tick(&mut self) {
        let playing = self.playing;
        let position = self.position;
        let Some(jam) = self.jam.as_mut().filter(|j| j.inside) else { return };
        let Some(time) = jam.relay.time() else { return };
        if let Some((songs, from)) = jam.first.take_if(|_| jam.me == jam.leader) {
            // Someone else's room by now, or one that was already going: theirs stays.
            if jam.room.songs.is_empty() && !songs.is_empty() {
                self.jam_ask(Ask::Add { songs, next: false });
                if from > 1.0 {
                    self.jam_ask(Ask::Seek(from));
                }
            }
            return;
        }
        if jam.leads() {
            if let Some(mut station) = jam.station.take() {
                station.owner = jam.me.clone();
                jam.room.tune(station, time);
                jam.relay.stay();
                jam.relay.mods(jam.room.radio.as_ref().map(|r| r.mods.clone()).unwrap_or_default());
                self.jam_keep();
                self.jam_show();
                return;
            }
        }
        let anchor = jam.room.anchor();
        let target = anchor.position_at(time);
        let radio = jam.room.radio.is_some();
        let length = jam.room.now().map(|n| &jam.room.songs[n].song).map_or(0.0, |s| if radio { station::length(s) } else { s.duration });
        // Whoever leads moves on even if the song did not sound here.
        if jam.leads() && anchor.playing && (jam.failed && length <= 0.0 || length > 0.0 && target > length + 1.0) {
            if let Some(id) = jam.room.current {
                return self.jam_over(id);
            }
        }
        if radio && jam.loaded.is_none() && jam.room.current.is_some() {
            return self.jam_show();
        }
        if !jam.ready || jam.failed || jam.loaded.is_none() {
            return;
        }
        if jam.held {
            if playing && jam.settle <= time {
                jam.settle = time + 0.5;
                self.engine.send(Command::Pause);
            }
            return;
        }
        let sound = anchor.playing && time >= anchor.at;
        if sound && !playing && jam.settle <= time {
            jam.settle = time + 1.5;
            jam.ahead.clear();
            self.engine.send(Command::Seek((target + jam.lag).max(0.0)));
            self.engine.send(Command::Play);
        } else if !anchor.playing && playing && jam.settle <= time {
            jam.settle = time + 0.5;
            self.engine.send(Command::Pause);
            self.engine.send(Command::Seek(target.max(0.0)));
        } else if sound && playing && (position - target).abs() > 3.0 && jam.settle <= time {
            // Someone moved it.
            jam.settle = time + 1.5;
            jam.ahead.clear();
            jam.jumps = 2;
            self.engine.send(Command::Seek((target + jam.lag).max(0.0)));
        }
    }

    /// The song is here now: a little faster or slower if that is not where the others are.
    pub(crate) fn jam_heard(&mut self, position: f64) {
        let Some(jam) = self.jam.as_mut().filter(|j| j.ready) else { return };
        let Some(time) = jam.relay.time() else { return };
        // The player says the same place several times: only its first time is true.
        if position == jam.heard || time < jam.settle {
            return;
        }
        jam.heard = position;
        jam.ahead.push(position - jam.room.anchor().position_at(time));
        if jam.ahead.len() < 9 {
            return;
        }
        let mut sorted = std::mem::take(&mut jam.ahead);
        sorted.sort_by(f64::total_cmp);
        let ahead = sorted[sorted.len() / 2];
        trace!("jam ahead {:.0} ms", ahead * 1000.0);
        if ahead.abs() > 0.12 && ahead.abs() < 1.0 && jam.jumps > 0 {
            jam.jumps -= 1;
            jam.lag = (jam.lag - ahead).clamp(-0.5, 1.5);
            jam.settle = time + 1.5;
            let to = (jam.room.anchor().position_at(time) + jam.lag).max(0.0);
            return self.engine.send(Command::Seek(to));
        }
        match jam.keeper.correct(ahead) {
            Correction::Speed(speed) if speed != jam.speed => self.jam_speed(speed),
            Correction::Speed(_) => {}
            Correction::Jump => {
                jam.settle = time + 1.5;
                let to = jam.room.anchor().position_at(time).max(0.0) + jam.lag.max(0.0);
                self.engine.send(Command::Seek(to));
            }
        }
    }

    /// The song ended here. The next one comes from whoever leads.
    pub(crate) fn jam_finished(&mut self) -> bool {
        let Some(jam) = self.jam.as_mut() else { return false };
        jam.failed = true;
        if jam.leads() {
            if let Some(id) = jam.loaded.filter(|id| jam.room.current == Some(*id)) {
                self.jam_over(id);
            }
        }
        true
    }

    // ---- what is seen ---------------------------------------------------------------------------

    /// The invitation, with the name this person chose, if any, so that the page can say who invites.
    /// The name goes after the `#` too: no server sees it.
    fn jam_link(&self) -> Option<String> {
        let jam = self.jam.as_ref()?;
        let code = self.jam_code()?;
        if jam.is_radio() {
            return Some(self.radio_link(&jam.invite.code()));
        }
        // With what sounds now: the page of the link shows its cover.
        let song = self.index.and_then(|i| self.queue.get(i)).and_then(|t| self.track_to_remote_spec(t).yt_id);
        Some(self.link_of(&format!("{code}{}", crate::share::dress("", song.as_deref()))))
    }

    fn link_of(&self, code: &str) -> String {
        let name = self.settings.jam_name.trim();
        if name.is_empty() { format!("{LINK}{code}") } else { format!("{LINK}{code}&n={}", B64_URL.encode(name)) }
    }

    pub(crate) fn radio_link(&self, code: &str) -> String {
        let invite = Invite::parse(code);
        let radio = self.radios.iter().find(|r| invite.is_some() && Invite::parse(&r.code) == invite);
        let here = self.jam.as_ref().filter(|j| Some(&j.invite) == invite.as_ref());
        let name = radio.map(|r| r.name.clone()).or_else(|| here.and_then(|j| j.room.radio.as_ref()).map(|r| r.name.clone())).unwrap_or_default();
        let song = radio
            .and_then(|r| r.pool.iter().find_map(|s| s.yt_id.clone()))
            .or_else(|| here.and(self.index).and_then(|i| self.queue.get(i)).and_then(|t| self.track_to_remote_spec(t).yt_id));
        self.link_of(&format!("{code}&r=1{}", crate::share::dress(&name, song.as_deref())))
    }

    pub(crate) fn jam_code(&self) -> Option<String> {
        self.jam.as_ref().map(|j| if j.is_radio() { format!("{}&r=1", j.invite.code()) } else { j.invite.code() })
    }

    pub(crate) fn jam_invite(&mut self) {
        if let Some(link) = self.jam_link() {
            self.copy_link(&link);
        }
    }

    pub(crate) fn copy_link(&mut self, text: &str) {
        let copied = self.copy_text(text);
        self.notify(if copied { "Invitación copiada. Mándala a quien quieras" } else { "No se pudo copiar la invitación" }.into());
    }

    pub(crate) fn copy_text(&mut self, text: &str) -> bool {
        #[cfg(target_os = "android")]
        let copied = android::copy_to_clipboard(text).is_ok();
        // A test profile leaves the clipboard alone.
        #[cfg(feature = "desktop")]
        let copied = if paths::instance().is_empty() { arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).is_ok() } else { std::fs::write(paths::config().join("link.txt"), text).is_ok() };
        #[cfg(all(not(feature = "desktop"), not(target_os = "android")))]
        let copied = { let _ = text; false };
        copied
    }

    /// An invitation came from outside: it waits for a yes, since going in tells the others a name.
    pub(crate) fn jam_invited(&mut self, text: &str) -> bool {
        if self.share_opened(text) || self.pals_invited(text) || self.list_invited(text) || self.common_invited(text) {
            return true;
        }
        let Some(invite) = invitation(text) else { return false };
        if self.jam.as_ref().is_some_and(|j| j.invite == invite) {
            self.notify("Ya estás dentro".into());
            return true;
        }
        self.jam_pending = Some((invite, is_radio(text)));
        if let Some(ui) = self.ui() {
            ui.set_jam_from(inviter(text).into());
            ui.set_jam_from_radio(is_radio(text));
            ui.set_jam_pending(true);
            ui.set_effects_open(false);
            ui.set_queue_compact(false);
            ui.set_queue_open(true);
        }
        true
    }

    /// The invitation Koda was opened with, now that there is a window.
    pub(crate) fn jam_opened_with(&mut self) {
        let link = WAITING.lock().ok().and_then(|mut w| w.take());
        if link.is_some_and(|l| !self.jam_invited(&l)) {
            self.notify("Esta invitación no está completa. Pide que te la manden otra vez".into());
        }
    }

    pub(crate) fn jam_answer(&mut self, yes: bool) {
        if let Some(ui) = self.ui() {
            ui.set_jam_pending(false);
        }
        match self.jam_pending.take().filter(|_| yes) {
            Some((invite, true)) => self.jam_enter_radio(invite, None),
            Some((invite, false)) => self.jam_enter(invite, None),
            None => {}
        }
    }

    /// The invitation for a phone's camera.
    pub(crate) fn jam_qr(&self) {
        let (Some(ui), Some(link)) = (self.ui(), self.jam_link()) else { return };
        if let Some(image) = qr(&link) {
            ui.set_jam_qr(image);
        }
    }

    /// The system's share menu, on the phone and on the computer; the clipboard if there is none.
    pub(crate) fn jam_share(&mut self) {
        let Some(link) = self.jam_link() else { return };
        let radio = self.jam.as_ref().and_then(|j| j.room.radio.as_ref()).map(|r| r.name.clone());
        let text = radio.map_or_else(|| format!("Escucha música conmigo en Koda: {link}"), |name| format!("Escucha la radio «{name}» en Koda: {link}"));
        self.share_link("Escuchar juntos en Koda", &text, &link);
    }

    pub(crate) fn share_link(&mut self, title: &str, text: &str, link: &str) {
        let _ = (title, link);
        #[cfg(target_os = "android")]
        if let Err(error) = android::share_text(text) {
            self.notify(error);
        }
        #[cfg(not(target_os = "android"))]
        if !self.ui().is_some_and(|ui| platform::share(ui.window(), title, text, link).is_ok()) {
            self.copy_link(link);
        }
    }

    pub(crate) fn push_jam(&self) {
        let Some(ui) = self.ui() else { return };
        ui.set_jam_name(self.settings.jam_name.as_str().into());
        let Some(jam) = &self.jam else {
            ui.set_jam_on(false);
            ui.global::<Live>().set_on(false);
            return;
        };
        ui.set_jam_on(true);
        ui.global::<Live>().set_on(jam.inside);
        ui.set_jam_leads(jam.decides());
        ui.set_jam_owns(jam.owns());
        ui.set_jam_radio(jam.room.radio.as_ref().map(|r| r.name.as_str()).unwrap_or_default().into());
        ui.set_jam_mode(if jam.room.rules.all_control { 2 } else { jam.room.rules.by_votes as i32 });
        let status = match (jam.inside, jam.lost) {
            (false, _) if jam.radio => "Sintonizando…".to_string(),
            (false, _) => "Entrando…".into(),
            (true, true) => "Sin conexión. Reintentando…".into(),
            (true, false) if !jam.room.skip_votes.is_empty() => {
                format!("Saltar: {} de {} votos", jam.room.skip_votes.len(), Room::enough(jam.people.len()))
            }
            (true, false) if jam.held => "En pausa solo para ti".into(),
            (true, false) if jam.failed && !jam.ready && self.jam_seeking => "Buscando esta canción…".into(),
            (true, false) if jam.failed && !jam.ready => "No tienes esta canción".into(),
            (true, false) => {
                let others: Vec<String> = jam.people.iter().filter(|p| **p != jam.me).map(|p| jam.name(p)).collect();
                match others.as_slice() {
                    [] if jam.is_radio() => "Suena aunque no haya nadie".into(),
                    [] => "Invita a alguien".into(),
                    [one] => format!("Con {one}"),
                    [one, two] => format!("Con {one} y {two}"),
                    [one, rest @ ..] => format!("Con {one} y {} más", rest.len()),
                }
            }
        };
        ui.set_jam_status(status.into());
        let mut people: Vec<Person> = jam
            .people
            .iter()
            .map(|p| {
                let photo = if *p == jam.me { self.photo.clone() } else { jam.faces.get(p).cloned() };
                let name = if *p == jam.me { self.jam_name() } else { jam.name(p) };
                let maker = jam.room.radio.as_ref().map_or(*p == jam.leader, |r| r.owner == *p);
                let helps = jam.room.radio.as_ref().is_some_and(|r| r.mods.contains(p));
                Person {
                    id: p.as_str().into(),
                    me: *p == jam.me,
                    role: if maker { 2 } else { helps as i32 },
                    can_name: jam.owns() && jam.room.radio.is_some() && !maker,
                    can_out: *p != jam.me && !maker && (jam.owns() || jam.decides() && jam.room.radio.is_some() && !helps),
                    name: name.into(),
                    has_photo: photo.is_some(),
                    photo: photo.unwrap_or_default(),
                }
            })
            .collect();
        // Who decides, first.
        people.sort_by_key(|p| -p.role);
        ui.global::<Live>().set_people(ModelRc::new(VecModel::from(people)));
        let names: Vec<String> = jam.people.iter().map(|p| jam.name(p)).collect();
        let led = if let Some(radio) = &jam.room.radio {
            if jam.owns() { "Tu radio".to_string() } else { jam.room.name(&radio.owner).map_or("Radio".into(), |n| format!("La radio de {n}")) }
        } else if jam.leads() { "Diriges tú".to_string() } else { format!("Dirige {}", jam.name(&jam.leader)) };
        ui.set_jam_people(if names.len() > 1 { format!("{led} · {}", names.join(", ")) } else { String::new() }.into());
    }

    // ---- faces and reactions --------------------------------------------------------------------

    /// This person's picture, for everyone or for who just came.
    fn jam_show_face(&self, to: Option<&str>) {
        let Some(jam) = self.jam.as_ref().filter(|j| j.inside) else { return };
        // Whoever has none only says so to those who may have seen one before.
        if self.face.is_empty() && to.is_some() {
            return;
        }
        let Ok(text) = serde_json::to_vec(&Say::Face(self.face.clone())) else { return };
        match to {
            Some(who) => jam.relay.say_to(who, text),
            None => jam.relay.say(text),
        }
    }

    fn jam_heard_say(&mut self, from: String, say: Say) {
        let Some(jam) = self.jam.as_mut().filter(|j| j.people.contains(&from)) else { return };
        match say {
            Say::Face(face) => {
                match people::read_face(&face) {
                    Some(pixels) => jam.faces.insert(from, round(pixels)),
                    None => jam.faces.remove(&from),
                };
                self.push_jam();
            }
            Say::React { kind, .. } => {
                let now = self.started.elapsed().as_secs_f64();
                if !jam.paces.entry(from.clone()).or_default().may(now) {
                    return;
                }
                let (name, photo) = (jam.room.name(&from).unwrap_or_default().to_string(), jam.faces.get(&from).cloned());
                self.rise(kind, name, photo);
            }
            Say::Text(text) => {
                let now = self.started.elapsed().as_secs_f64();
                if !jam.talks.entry(from.clone()).or_insert_with(Pace::of_words).may(now) {
                    return;
                }
                let (name, photo) = (jam.room.name(&from).unwrap_or_default().to_string(), jam.faces.get(&from).cloned());
                self.talk(text, name, photo);
            }
        }
    }

    /// The user wrote to the room.
    pub(crate) fn jam_talk(&mut self, text: &str) {
        let text = people::words(text);
        let now = self.started.elapsed().as_secs_f64();
        let Some(jam) = self.jam.as_mut().filter(|j| j.inside && !text.is_empty()) else { return };
        let me = jam.me.clone();
        if !jam.talks.entry(me).or_insert_with(Pace::of_words).may(now) {
            return self.notify("Espera un momento antes de escribir más".into());
        }
        if let Ok(said) = serde_json::to_vec(&Say::Text(text.clone())) {
            jam.relay.say(said);
        }
        self.talk(text, self.jam_name(), self.photo.clone());
    }

    /// Long enough to read it, and then it goes.
    fn talk(&mut self, text: String, name: String, photo: Option<Image>) {
        if self.settings.hide_reactions {
            return;
        }
        if self.talk_ends.len() >= MAX_TALKS {
            self.talk_ends.remove(0);
            self.talks.remove(0);
        }
        let life = 4500 + 55 * text.chars().count() as u64;
        self.reaction_id = self.reaction_id.wrapping_add(1) % 1_000_000;
        self.talks.push(Talk { id: self.reaction_id, name: name.into(), text: text.into(), has_photo: photo.is_some(), photo: photo.unwrap_or_default(), life: life as i64 });
        self.talk_ends.push(Instant::now() + Duration::from_millis(life));
        self.reactions_watch();
    }

    /// The user reacted to what sounds.
    pub(crate) fn jam_react(&mut self, kind: i32) {
        let Ok(kind) = u8::try_from(kind) else { return };
        let at = self.position.max(0.0);
        let now = self.started.elapsed().as_secs_f64();
        let Some(jam) = self.jam.as_mut().filter(|j| j.inside && kind < people::KINDS) else { return };
        let me = jam.me.clone();
        if !jam.paces.entry(me).or_default().may(now) {
            return;
        }
        if let Ok(text) = serde_json::to_vec(&Say::React { kind, at }) {
            jam.relay.say(text);
        }
        self.rise(kind, self.jam_name(), self.photo.clone());
    }

    fn rise(&mut self, kind: u8, name: String, photo: Option<Image>) {
        if self.settings.hide_reactions {
            return;
        }
        let kind = i32::from(kind);
        let alike = self.risen.iter().filter(|r| r.shown.kind == kind && r.since.elapsed() < TOGETHER).count();
        // Many of the same at once become one with a number, instead of filling the screen.
        if alike >= 3 || self.risen.len() >= MAX_RISEN {
            if let Some(row) = self.risen.iter().rposition(|r| r.shown.kind == kind) {
                self.risen[row].shown.count += 1;
                self.reactions.set_row_data(row, self.risen[row].shown.clone());
            }
            return;
        }
        self.reaction_id = self.reaction_id.wrapping_add(1) % 1_000_000;
        let shown = Reaction {
            id: self.reaction_id,
            kind,
            name: name.into(),
            has_photo: photo.is_some(),
            photo: photo.unwrap_or_default(),
            count: 1,
            side: (self.reaction_id * 37 % 100) as f32 / 100.0,
        };
        self.reactions.push(shown.clone());
        self.risen.push(Risen { shown, since: Instant::now() });
        self.reactions_watch();
    }

    fn reactions_watch(&self) {
        if !self.reaction_timer.running() {
            self.reaction_timer.start(TimerMode::Repeated, Duration::from_millis(200), || with_app(App::reactions_fall));
        }
    }

    fn reactions_fall(&mut self) {
        while self.risen.first().is_some_and(|r| r.since.elapsed() > RISE) {
            self.risen.remove(0);
            self.reactions.remove(0);
        }
        // The first may be a long one: each goes at its own time.
        for row in (0..self.talk_ends.len()).rev() {
            if self.talk_ends[row] <= Instant::now() {
                self.talk_ends.remove(row);
                self.talks.remove(row);
            }
        }
        if self.risen.is_empty() && self.talk_ends.is_empty() {
            self.reaction_timer.stop();
        }
    }

    // ---- the user's own picture -----------------------------------------------------------------

    /// Reads the picture kept on this device and shows it (here, and in the room).
    pub(crate) fn load_photo(&mut self) {
        let file = people::own_file();
        self.face = people::own_face(&file);
        self.photo = image::open(&file).ok().map(|p| round(p.resize_exact(160, 160, image::imageops::FilterType::Triangle).to_rgba8()));
        if let Some(ui) = self.ui() {
            let live = ui.global::<Live>();
            live.set_has_photo(self.photo.is_some());
            live.set_photo(self.photo.clone().unwrap_or_default());
        }
        self.jam_show_face(None);
        self.push_jam();
        self.pals_profile_soon();
    }

    pub(crate) fn choose_photo(&mut self) {
        self.commons.picking = false;
        #[cfg(target_os = "android")]
        if let Err(error) = android::pick_picture() {
            self.notify(error);
        }
        #[cfg(feature = "desktop")]
        if let Some(file) = rfd::FileDialog::new().set_title("Elige tu foto").add_filter("Imágenes", &["jpg", "jpeg", "png", "webp", "bmp", "gif"]).pick_file() {
            self.photo_chosen(file, false);
        }
    }

    /// `ours`: a copy made for this, to delete afterwards.
    pub(crate) fn photo_chosen(&mut self, file: PathBuf, ours: bool) {
        if self.commons.picking {
            return self.common_picture(file, ours);
        }
        // A phone's photo takes a moment to read.
        std::thread::spawn(move || {
            let kept = people::keep(&file, &people::own_file());
            if ours {
                let _ = std::fs::remove_file(&file);
            }
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match kept {
                    Ok(()) => app.load_photo(),
                    Err(error) => app.notify(error),
                })
            });
        });
    }

    pub(crate) fn remove_photo(&mut self) {
        let _ = std::fs::remove_file(people::own_file());
        self.load_photo();
    }

    pub(crate) fn show_reactions(&mut self, on: bool) {
        self.settings.hide_reactions = !on;
        if let Some(ui) = self.ui() {
            ui.global::<Live>().set_shown(on);
        }
        self.persist_soon();
    }
}

/// Cut to a circle here, once, instead of clipping it on every frame.
pub(crate) fn round(mut pixels: image::RgbaImage) -> Image {
    let radius = pixels.width().min(pixels.height()) as f32 / 2.0;
    let (cx, cy) = (pixels.width() as f32 / 2.0, pixels.height() as f32 / 2.0);
    for (x, y, pixel) in pixels.enumerate_pixels_mut() {
        let away = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy);
        pixel[3] = (f32::from(pixel[3]) * (radius - away + 0.5).clamp(0.0, 1.0)) as u8;
    }
    Image::from_rgba8(slint::SharedPixelBuffer::clone_from_slice(pixels.as_raw(), pixels.width(), pixels.height()))
}
