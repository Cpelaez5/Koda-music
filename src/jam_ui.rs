//! «Escuchar juntos» in the app: while in a room its queue takes the place of the user's own, what
//! they press is asked to whoever leads, and this device keeps in time with the common clock.

use super::*;
use jam::{Correction, Keeper};
use relay::{Invite, Relay, Why};
use room::{Ask, Room};

const SERVER: &str = "wss://koda-relay.koda-music.workers.dev";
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
}

impl Jam {
    fn leads(&self) -> bool {
        self.inside && self.me == self.leader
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

/// This Koda's secret: the same person when it enters a room again.
fn device() -> Option<[u8; 32]> {
    let file = paths::config().join("jam.key");
    if let Some(key) = vault::read_file(&file).and_then(|k| k.try_into().ok()) {
        return Some(key);
    }
    let mut key = [0; 32];
    ring::rand::SecureRandom::fill(&ring::rand::SystemRandom::new(), &mut key).ok()?;
    vault::write_file(&file, &key);
    Some(key)
}

/// One pixel per square, with the white margin readers need.
fn qr(text: &str) -> Option<Image> {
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
        assert!(invitation(&code) == Some(invite));
        assert!(invitation(&format!("Escucha conmigo:\n\n{code}\n¡Ven!")).is_some());
        assert!(invitation("koda-jam#").is_none());
        assert!(invitation("koda jam").is_none());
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
            Some(invite) => self.jam_enter(invite, None),
            None => self.notify("Eso no es una invitación de Koda. Copia el enlace entero".into()),
        }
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
        let relay = Relay::enter(SERVER, &invite, &key, move |event| {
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
            }
        }
        self.push_jam();
    }

    /// Whoever leads closes the room for everyone.
    pub(crate) fn jam_end(&mut self) {
        if let Some(jam) = self.jam.as_ref().filter(|j| j.leads()) {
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
                if first_time {
                    self.index = None;
                    self.engine.send(Command::Stop);
                }
                self.jam_ask(Ask::Name(named));
                self.jam_show();
            }
            E::Came(who) => {
                if !jam.people.contains(&who) {
                    jam.people.push(who);
                }
            }
            E::Left(who) => {
                jam.people.retain(|p| *p != who);
                let name = jam.name(&who);
                self.notify(format!("{name} salió de la sala"));
            }
            E::Leader(who) => {
                let before = std::mem::replace(&mut jam.leader, who);
                if jam.leads() && before != jam.leader {
                    // The room goes on from what this device knew.
                    let took_over = !before.is_empty();
                    self.jam_keep();
                    if took_over {
                        self.notify("Ahora diriges tú la sala".into());
                    }
                }
                if self.jam.as_ref().is_some_and(|j| j.room.name(&j.me) != Some(named.as_str())) {
                    self.jam_ask(Ask::Name(named));
                }
            }
            E::Said { from, text } => {
                if !jam.leads() {
                    return;
                }
                let (Some(ask), Some(time)) = (Ask::received(&text), jam.relay.time()) else { return };
                let new_name = matches!(ask, Ask::Name(_)) && jam.room.name(&from).is_none();
                if jam.room.apply(ask, &from, false, time) {
                    let name = jam.name(&from);
                    self.jam_keep();
                    self.jam_show();
                    if new_name {
                        self.notify(format!("{name} entró en la sala"));
                    }
                }
                return;
            }
            E::State(text) => {
                if let Some(room) = Room::received(&text).filter(|_| !jam.leads()) {
                    jam.room = room;
                    self.jam_show();
                }
                return;
            }
            E::Lost => jam.lost = true,
            E::Out(why) => {
                self.jam_leave();
                return self.notify(
                    match why {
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

    fn jam_name(&self) -> String {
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

    /// The same, for what only some may do.
    fn jam_control(&mut self, ask: Ask) {
        let Some(jam) = &self.jam else { return };
        if !jam.leads() && !jam.room.rules.all_control {
            let name = jam.name(&jam.leader);
            return self.notify(format!("La sala la dirige {name}"));
        }
        self.jam_ask(ask);
    }

    pub(crate) fn jam_rules(&mut self, all_control: bool) {
        let Some(jam) = self.jam.as_mut().filter(|j| j.leads()) else { return };
        jam.room.rules.all_control = all_control;
        self.jam_keep();
        self.push_jam();
    }

    // ---- what the user presses. Each says whether a room took it --------------------------------

    pub(crate) fn jam_adds(&mut self, tracks: &[Track], next: bool) -> bool {
        let Some(jam) = &self.jam else { return false };
        if !jam.inside {
            self.notify("Entrando en la sala…".into());
            return true;
        }
        let songs: Vec<_> = tracks.iter().take(25).map(|t| self.track_to_remote_spec(t)).collect();
        let n = songs.len();
        self.jam_ask(Ask::Add { songs, next });
        self.notify(format!("{} en la sala", count(n, "canción añadida", "canciones añadidas")));
        true
    }

    pub(crate) fn jam_toggles(&mut self) -> bool {
        let Some(jam) = self.jam.as_mut() else { return false };
        let playing = jam.room.playing;
        let may = jam.leads() || jam.room.rules.all_control;
        if std::mem::take(&mut jam.held) && (playing || !may) {
            self.push_jam();
        } else if may {
            self.jam_ask(Ask::Pause(playing));
        } else if playing {
            self.jam_hold();
            self.notify("En pausa solo para ti. La sala sigue".into());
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
        let Some(current) = self.jam.as_ref().map(|j| j.room.current) else { return false };
        if let Some(id) = current {
            self.jam_control(Ask::Skip(id));
        }
        true
    }

    pub(crate) fn jam_seeks(&mut self, to: f64) -> bool {
        if self.jam.is_none() {
            return false;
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
                self.resolve_remote_spec(spec.clone()).unwrap_or_else(|| {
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
    }

    fn jam_load(&mut self, current: Option<u64>, now: Option<usize>) {
        let time = self.jam.as_ref().and_then(|j| j.relay.time());
        let Some(jam) = self.jam.as_mut() else { return };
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
            return self.notify(format!("«{}» no está en este equipo. Vuelves a oír la sala en la siguiente", track.title));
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
        let anchor = jam.room.anchor();
        let target = anchor.position_at(time);
        let length = jam.room.now().map_or(0.0, |n| jam.room.songs[n].song.duration);
        // Whoever leads moves on even if the song did not sound here.
        if jam.leads() && anchor.playing && (jam.failed && length <= 0.0 || length > 0.0 && target > length + 1.0) {
            if let Some(id) = jam.room.current {
                return self.jam_ask(Ask::Skip(id));
            }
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
                self.jam_ask(Ask::Skip(id));
            }
        }
        true
    }

    // ---- what is seen ---------------------------------------------------------------------------

    pub(crate) fn jam_invite(&mut self) {
        let Some(text) = self.jam.as_ref().map(|j| format!("{LINK}{}", j.invite.code())) else { return };
        #[cfg(target_os = "android")]
        let copied = android::copy_to_clipboard(&text).is_ok();
        #[cfg(feature = "desktop")]
        let copied = arboard::Clipboard::new().and_then(|mut c| c.set_text(text)).is_ok();
        #[cfg(all(not(feature = "desktop"), not(target_os = "android")))]
        let copied = { let _ = text; false };
        self.notify(if copied { "Invitación copiada. Mándala a quien quieras" } else { "No se pudo copiar la invitación" }.into());
    }

    /// An invitation came from outside: it waits for a yes, since going in tells the others a name.
    pub(crate) fn jam_invited(&mut self, text: &str) -> bool {
        let Some(invite) = invitation(text) else { return false };
        self.jam_pending = Some(invite);
        if let Some(ui) = self.ui() {
            ui.set_jam_pending(true);
            ui.set_effects_open(false);
            ui.set_queue_compact(false);
            ui.set_queue_open(true);
        }
        true
    }

    pub(crate) fn jam_answer(&mut self, yes: bool) {
        if let Some(ui) = self.ui() {
            ui.set_jam_pending(false);
        }
        if let Some(invite) = self.jam_pending.take().filter(|_| yes) {
            self.jam_enter(invite, None);
        }
    }

    /// The invitation for a phone's camera.
    pub(crate) fn jam_qr(&self) {
        let (Some(ui), Some(jam)) = (self.ui(), &self.jam) else { return };
        if let Some(image) = qr(&format!("{LINK}{}", jam.invite.code())) {
            ui.set_jam_qr(image);
        }
    }

    /// The system's share menu, on the phone and on the computer; the clipboard if there is none.
    pub(crate) fn jam_share(&mut self) {
        let Some(link) = self.jam.as_ref().map(|j| format!("{LINK}{}", j.invite.code())) else { return };
        let text = format!("Escucha música conmigo en Koda: {link}");
        #[cfg(target_os = "android")]
        if let Err(error) = android::share_text(&text) {
            self.notify(error);
        }
        #[cfg(not(target_os = "android"))]
        if !self.ui().is_some_and(|ui| platform::share(ui.window(), "Escuchar juntos en Koda", &text, &link).is_ok()) {
            self.jam_invite();
        }
    }

    pub(crate) fn push_jam(&self) {
        let Some(ui) = self.ui() else { return };
        ui.set_jam_name(self.settings.jam_name.as_str().into());
        let Some(jam) = &self.jam else {
            ui.set_jam_on(false);
            return;
        };
        ui.set_jam_on(true);
        ui.set_jam_leads(jam.leads());
        ui.set_jam_all_control(jam.room.rules.all_control);
        let status = match (jam.inside, jam.lost) {
            (false, _) => "Entrando…".to_string(),
            (true, true) => "Sin conexión. Reintentando…".into(),
            (true, false) if jam.held => "En pausa solo para ti".into(),
            (true, false) => match jam.people.len().max(1) {
                1 => "Solo tú, de momento".into(),
                n => format!("{n} personas · {}", if jam.leads() { "diriges tú".into() } else { format!("dirige {}", jam.name(&jam.leader)) }),
            },
        };
        ui.set_jam_status(status.into());
        let names: Vec<String> = jam.people.iter().map(|p| jam.name(p)).collect();
        ui.set_jam_people(if names.len() > 1 { names.join(", ") } else { String::new() }.into());
    }
}
