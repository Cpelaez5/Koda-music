//! Shared lists in the app (`shared.rs` has the changes and talks to the server).
//!
//! A shared list is one more in `playlists`, with the mark of its record here. Whatever edits it
//! ends in `save_playlists`, and there it is compared with what everyone has.

use super::*;
use base64::engine::{general_purpose::URL_SAFE_NO_PAD as B64_URL, Engine};
use friends::Word;
use shared::{Change, Key, Shared, State, Trip, MARK};

const LINK: &str = "https://koda-player.pages.dev/lista#";
const FILE: &str = "shared.key";
const TICK: Duration = Duration::from_secs(5);
/// How often others' changes are looked for: with the list on screen, and otherwise.
const SEEN: Duration = Duration::from_secs(15);
const UNSEEN: Duration = Duration::from_secs(10 * 60);

/// What a copy of «Tu Koda» keeps of a list: with this it comes back from the server.
#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct Kept {
    key: Key,
    owner: Option<String>,
    given: Vec<String>,
    from: Option<String>,
    #[serde(default)]
    me: String,
}

impl Kept {
    pub(crate) fn is(&self, list: &Playlist) -> bool {
        list.id != playlists::FAVORITES && !list.name.trim().is_empty() && list.shared.as_ref() == Some(&self.me)
    }
}

#[derive(Default)]
struct Visit {
    busy: bool,
    last: Option<Instant>,
    failed: u32,
}

#[derive(Default)]
pub(crate) struct Lists {
    all: Vec<Shared>,
    visits: HashMap<String, Visit>,
    timer: Timer,
    /// The one whose sheet is open.
    open: String,
    /// An invitation that waits for a yes.
    offer: Option<Key>,
    /// Songs that are only a file of someone else, looked for on YouTube Music.
    found: HashMap<String, Option<Item>>,
    seeking: bool,
    sought: Option<Instant>,
}

fn file() -> PathBuf {
    paths::config().join(FILE)
}

/// «Lucía», «Lucía y Mateo», «Lucía y 3 más».
fn who(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [one] => one.clone(),
        [one, two] => format!("{one} y {two}"),
        [one, rest @ ..] => format!("{one} y {} más", rest.len()),
    }
}

/// What the others did, in a line. `None`: nothing worth saying.
fn news(before: &State, after: &State, me: &str) -> Option<String> {
    let had: HashSet<&str> = before.entries.iter().map(|e| e.id.as_str()).collect();
    let new: Vec<&shared::Entry> = after.entries.iter().filter(|e| !had.contains(e.id.as_str())).collect();
    let list = &after.name;
    if let Some(first) = new.first() {
        let by = Some(first.by.as_str()).filter(|b| !b.is_empty() && new.iter().all(|e| e.by == *b)).unwrap_or("Tus amigos");
        let verb = if by == "Tus amigos" { "añadieron" } else { "añadió" };
        return Some(match new.len() {
            1 => format!("{by} {verb} «{}» a «{list}»", first.song.title),
            n => format!("{by} {verb} {n} canciones a «{list}»"),
        });
    }
    let came = after.people.iter().find(|p| p.0 != me && !before.people.iter().any(|b| b.0 == p.0))?;
    Some(format!("{} entró en «{list}»", if came.1.is_empty() { "Alguien" } else { &came.1 }))
}

impl App {
    pub(crate) fn lists_load(&mut self) {
        self.lists.all = vault::read_file(&file()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        // A crash between the two files, or a restored backup: what everyone has is what counts.
        for me in self.lists.all.iter().filter(|s| !s.gone && !s.waiting).map(|s| s.me.clone()).collect::<Vec<_>>() {
            self.lists_rebuild(&me);
        }
        self.lists.timer.start(TimerMode::Repeated, TICK, || with_app(App::lists_tick));
        self.push_lists();
        self.lists_tick();
    }

    fn lists_keep(&self) {
        if let Ok(json) = serde_json::to_vec(&self.lists.all) {
            vault::write_file(&file(), &json);
        }
    }

    fn lists_at(&mut self, me: &str) -> Option<&mut Shared> {
        self.lists.all.iter_mut().find(|s| s.me == me)
    }

    fn list_of(&self, playlist: u64) -> Option<&Shared> {
        let mark = self.playlists.iter().find(|p| p.id == playlist)?.shared.as_ref()?;
        self.lists.all.iter().find(|s| s.me == *mark && !s.gone)
    }

    /// The mark of the list on screen.
    fn list_here(&self) -> Option<String> {
        let View::Playlist(id) = self.view else { return None };
        self.list_of(id).map(|s| s.me.clone())
    }

    /// What goes under its title.
    pub(crate) fn list_says(&self, playlist: u64) -> Option<String> {
        let shared = self.list_of(playlist)?;
        let others: Vec<String> = shared.view().people.into_iter().filter(|p| p.0 != shared.me && !p.1.is_empty()).map(|p| p.1).collect();
        let with = if others.is_empty() { "Compartida".into() } else { format!("Con {}", who(&others)) };
        // First what is missing: on a phone the end of the line may not be seen.
        Some(match shared.hidden().len() {
            0 => with,
            n => format!("{n} más que no {} aquí  ·  {with}", if n == 1 { "está" } else { "están" }),
        })
    }

    /// Nothing in the list can be played here, though it has songs: title and explanation.
    pub(crate) fn list_void(&self, playlist: u64) -> Option<(String, String)> {
        let hidden = self.list_of(playlist)?.hidden();
        let looking = hidden.iter().any(|e| !self.lists.found.contains_key(&e.id)) && self.lists.sought.is_none_or(|s| s.elapsed() > Duration::from_secs(5 * 60));
        let (are, files, they) = match hidden.len() {
            0 => return None,
            1 => ("Tiene 1 canción".into(), "Es un archivo de otra persona", "la"),
            n => (format!("Tiene {n} canciones"), "Son archivos de otras personas", "las"),
        };
        Some(if looking {
            (are, format!("{files}. Koda {they} está buscando en YouTube Music."))
        } else {
            (are, format!("{files} y no {they} encontré en YouTube Music. Lo que añadas tú sí aparecerá aquí."))
        })
    }

    /// Before saving the lists: what changed in the shared ones goes to the others.
    pub(crate) fn lists_edited(&mut self) {
        if self.lists.all.is_empty() {
            return;
        }
        let mut all = std::mem::take(&mut self.lists.all);
        let library = self.library_map();
        let name = self.jam_name();
        let mut touched = Vec::new();
        for shared in all.iter_mut().filter(|s| !s.gone && !s.waiting) {
            let Some(list) = self.playlists.iter().find(|p| p.shared.as_ref() == Some(&shared.me)) else { continue };
            let spec = |item: &Item| self.track_to_remote_spec(&Track::from_item(item, self.settings.prefer_opus, &library));
            if shared.edited(&list.name, &list.items, &name, spec) {
                touched.push(shared.me.clone());
            }
        }
        drop(library);
        self.lists.all = all;
        if !touched.is_empty() {
            self.lists_keep();
            // Several songs one after another travel together.
            Timer::single_shot(Duration::from_millis(1200), || with_app(App::lists_tick));
        }
    }

    /// Puts in the playlist what the shared list has now.
    fn lists_rebuild(&mut self, me: &str) {
        let Some(at) = self.lists.all.iter().position(|s| s.me == me) else { return };
        let mut shared = self.lists.all.remove(at);
        let items = shared.items(|e| self.resolve_remote_spec(e.song.clone()).map(|t| t.to_item()).or_else(|| self.lists.found.get(&e.id).cloned().flatten()));
        let name = shared.view().name;
        let place = self.playlists.iter().position(|p| p.shared.as_deref() == Some(me)).or_else(|| {
            // The same list, from before it was shared, from a copy or from another time: it is not left twice.
            let free = |mark: &Option<String>| mark.as_ref().is_none_or(|m| !self.lists.all.iter().any(|s| s.me == *m && !s.gone));
            let twin = self.playlists.iter().position(|p| p.id != playlists::FAVORITES && free(&p.shared) && p.origin.is_none() && !p.items.is_empty() && p.name == name && shared.covers(&p.items))?;
            self.playlists[twin].shared = Some(me.into());
            Some(twin)
        });
        match place {
            Some(i) => {
                self.playlists[i].name = name;
                self.playlists[i].items = items;
            }
            None => {
                let id = playlists::next_id(&self.playlists);
                self.playlists.push(Playlist { community: None, brought: None, shared: Some(me.into()), unavailable: Vec::new(), pinned: None, renamed: false, id, name, items, origin: None });
            }
        }
        self.lists.all.insert(at, shared);
        self.save_playlists();
    }

    /// The songs that are a file of someone else, and not here, may be on YouTube Music. A few at
    /// a time, and each one once.
    fn lists_seek(&mut self) {
        if self.lists.seeking || self.lists.sought.is_some_and(|s| s.elapsed() < Duration::from_secs(5 * 60)) {
            return;
        }
        let missing = self.lists.all.iter().filter(|s| !s.gone && !s.waiting).find_map(|s| {
            let some: Vec<shared::Entry> = s.hidden().into_iter().filter(|e| !self.lists.found.contains_key(&e.id)).take(12).collect();
            (!some.is_empty()).then(|| (s.me.clone(), some))
        });
        let Some((me, some)) = missing else { return };
        self.lists.seeking = true;
        let songs = some.iter().map(|e| spotify::Song { title: e.song.title.clone(), artists: e.song.artist.split(", ").map(str::to_string).collect(), duration: e.song.duration }).collect();
        online::match_songs(songs, move |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.lists.seeking = false;
                    let Ok(result) = result else {
                        // YouTube asks for a pause, or there is no connection.
                        app.lists.sought = Some(Instant::now());
                        return;
                    };
                    let any = result.iter().any(Option::is_some);
                    for (entry, track) in some.into_iter().zip(result) {
                        let item = track.map(|t| Item::YouTube { id: t.id, title: entry.song.title, artist: entry.song.artist, album: t.album, duration: t.duration, thumbnail: t.thumbnail });
                        app.lists.found.insert(entry.id, item);
                    }
                    if any {
                        app.lists_rebuild(&me);
                        app.lists_keep();
                    }
                    if app.list_here().as_deref() == Some(&me) {
                        app.render();
                    }
                    app.lists_seek();
                })
            });
        });
    }

    fn lists_tick(&mut self) {
        let here = self.list_here().filter(|_| self.in_front);
        let due: Vec<String> = self
            .lists
            .all
            .iter()
            .filter(|s| !s.gone)
            .filter(|s| {
                let Some(visit) = self.lists.visits.get(&s.me) else { return true };
                let wait = match visit.failed {
                    0 if s.unsent() || s.old.is_some() => Duration::ZERO,
                    0 if here.as_ref() == Some(&s.me) => SEEN,
                    0 => UNSEEN,
                    n => Duration::from_secs(5 << n.min(6)),
                };
                !visit.busy && visit.last.is_none_or(|l| l.elapsed() >= wait)
            })
            .map(|s| s.me.clone())
            .collect();
        for me in due {
            let own = self.settings.jam_name.clone();
            if self.lists_at(&me).is_some_and(|s| s.named(&own)) {
                self.lists_keep();
            }
            self.lists_visit(&me);
        }
        self.lists_seek();
    }

    /// Opened: what is new comes now.
    pub(crate) fn lists_look(&mut self) {
        if let Some(me) = self.list_here() {
            if self.lists.visits.get(&me).is_none_or(|v| v.last.is_none_or(|l| l.elapsed() > Duration::from_secs(3))) {
                self.lists_visit(&me);
            }
        }
    }

    fn lists_visit(&mut self, me: &str) {
        let Some(shared) = self.lists_at(me).cloned() else { return };
        let visit = self.lists.visits.entry(me.into()).or_default();
        if visit.busy {
            return;
        }
        visit.busy = true;
        visit.last = Some(Instant::now());
        let (me, server) = (me.to_string(), jam_ui::server());
        std::thread::spawn(move || {
            let trip = Trip::go(server, shared);
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.lists_back(&me, trip)));
        });
    }

    fn lists_back(&mut self, me: &str, trip: Trip) {
        // A menu open on a song, or a song in the hand: the list does not change under it.
        if self.list_here().as_deref() == Some(me) {
            if let Some(ui) = self.ui().filter(|ui| ui.global::<Device>().get_holding()) {
                let visit = self.lists.visits.entry(me.into()).or_default();
                if visit.last.is_some_and(|l| l.elapsed() < Duration::from_secs(20)) {
                    let me = me.to_string();
                    return Timer::single_shot(Duration::from_millis(300), move || with_app(|app| app.lists_back(&me, trip)));
                }
                ui.global::<Device>().set_holding(false);
            }
        }
        if let Some(visit) = self.lists.visits.get_mut(me) {
            visit.busy = false;
            visit.failed = if trip.trouble.is_some() { visit.failed + 1 } else { 0 };
        }
        let fine = trip.trouble.is_none();
        let failed = self.lists.visits.get(me).map_or(0, |v| v.failed);
        let Some(shared) = self.lists_at(me) else { return };
        if shared.key != trip.shared.key {
            return;
        }
        // Its key may have changed and the friend's message with the new one be on its way.
        if trip.shared.gone && shared.from.is_some() && failed < 3 {
            return;
        }
        let (before, waited) = (shared.view(), shared.waiting);
        shared.arrived(trip);
        let (after, gone, waiting) = (shared.view(), shared.gone, shared.waiting);
        if gone {
            return self.lists_gone(me, waited);
        }
        if waiting {
            if self.lists.visits.get(me).is_some_and(|v| v.failed == 1) {
                self.notify("Sin conexión. La lista llegará en cuanto vuelva".into());
            }
            return self.lists_keep();
        }
        if waited || before != after {
            // From a copy it was already here: nothing to announce.
            let entered = waited && !self.playlists.iter().any(|p| p.shared.as_deref() == Some(me));
            self.lists_rebuild(me);
            if self.list_here().as_deref() == Some(me) || self.view == View::Playlists {
                self.render();
            }
            if entered {
                self.lists_show(me);
                self.notify(format!("Ya estás en «{}». Lo que cambies lo verán los demás", after.name));
            } else if let Some(line) = news(&before, &after, me).filter(|_| !waited) {
                self.notify(line);
            }
        }
        self.lists_keep();
        self.push_lists();
        if fine {
            self.lists_renewed(me);
        }
    }

    fn lists_show(&mut self, me: &str) {
        if let Some(id) = self.playlists.iter().find(|p| p.shared.as_deref() == Some(me)).map(|p| p.id) {
            self.uncover();
            // What the invitation was in is on top of the list, or beside it.
            if let Some(ui) = self.ui() {
                ui.set_mail_open(false);
            }
            self.go(View::Playlist(id));
        }
    }

    /// The server no longer has it. Its songs stay here, in a list like any other.
    fn lists_gone(&mut self, me: &str, waited: bool) {
        if waited && !self.playlists.iter().any(|p| p.shared.as_deref() == Some(me)) {
            self.lists.all.retain(|s| s.me != me);
            self.notify("Esa lista ya no se comparte. Pide una invitación nueva".into());
        } else if let Some(name) = self.playlists.iter().find(|p| p.shared.as_deref() == Some(me)).map(|p| p.name.clone()) {
            self.notify(format!("«{name}» ya no se comparte contigo. Sus canciones se quedan en tu lista"));
        }
        self.lists_keep();
        self.push_lists();
        self.render();
    }

    // ---- inviting -----------------------------------------------------------------------------------

    fn list_link(&self) -> Option<String> {
        let shared = self.lists.all.iter().find(|s| s.me == self.lists.open)?;
        let (code, name) = (shared.key.code(), self.settings.jam_name.trim());
        let song = self.playlists.iter().find(|p| p.shared.as_ref() == Some(&shared.me)).and_then(|p| p.items.iter().find_map(|i| i.youtube_id()));
        let code = format!("{code}{}", crate::share::dress(&shared.view().name, song));
        Some(if name.is_empty() { format!("{LINK}{code}") } else { format!("{LINK}{code}&n={}", B64_URL.encode(name)) })
    }

    /// Someone's link was opened, pasted or read by the camera: it waits for a yes.
    pub(crate) fn list_invited(&mut self, text: &str) -> bool {
        let Some(link) = text.split_whitespace().find(|w| w.contains(MARK)) else { return false };
        let Some(key) = Key::parse(link) else { return false };
        if let Some(me) = self.lists.all.iter().find(|s| s.key == key && !s.gone).map(|s| s.me.clone()) {
            self.lists_show(&me);
            self.notify("Ya estás en esta lista".into());
            return true;
        }
        self.lists.offer = Some(key);
        if let Some(ui) = self.ui() {
            let lists = ui.global::<crate::Lists>();
            lists.set_from(jam_ui::name_in(text, MARK).into());
            lists.set_offered(true);
            lists.set_open(true);
        }
        true
    }

    pub(crate) fn list_enter(&mut self, key: Key, from: Option<String>) {
        if let Some(me) = self.lists.all.iter().find(|s| s.key == key && !s.gone).map(|s| s.me.clone()) {
            return self.lists_show(&me);
        }
        let Some(mut shared) = Shared::enter(key, &self.jam_name()) else { return };
        shared.from = from;
        let me = shared.me.clone();
        self.lists.all.push(shared);
        self.lists_keep();
        self.notify("Entrando en la lista…".into());
        self.lists_visit(&me);
    }

    /// A friend's invitation. `true`: it was the new key of a list this person already had, and
    /// there is nothing to ask.
    pub(crate) fn list_word(&mut self, from: &str, word: &Word) -> bool {
        let Word::Shared { code, was: Some(was), .. } = word else { return false };
        let Some(key) = Key::parse(&format!("{MARK}{code}")) else { return true };
        let name = self.jam_name();
        // Only from whoever invited: nobody else moves this person to another list.
        let Some(shared) = self.lists.all.iter_mut().find(|s| s.key.address() == *was && s.from.as_deref() == Some(from)) else { return true };
        shared.moved(key, &name);
        let me = shared.me.clone();
        self.lists.visits.remove(&me);
        self.lists_keep();
        self.lists_visit(&me);
        true
    }

    /// Sent to these friends: they get the new key if it ever changes.
    pub(crate) fn list_given(&mut self, code: &str, to: &[String]) {
        if let Some(shared) = self.lists.all.iter_mut().find(|s| s.key.code() == code) {
            for id in to {
                if !shared.given.contains(id) {
                    shared.given.push(id.clone());
                }
            }
            self.lists_keep();
            self.push_lists();
        }
    }

    /// With a new key: whoever is not told it stays out.
    fn list_renew(&mut self, me: &str, out: Option<&str>) {
        let Some(shared) = self.lists_at(me) else { return };
        if shared.old.is_some() || shared.waiting {
            return self.notify("Espera a que termine el cambio anterior".into());
        }
        let Some(mut new) = shared.again() else { return };
        new.given.retain(|id| Some(id.as_str()) != out);
        *shared = new;
        self.lists.visits.remove(me);
        self.lists_keep();
        self.push_lists();
        self.lists_visit(me);
    }

    /// The new place is ready: the friends who stay are told, and then the old one is erased.
    fn lists_renewed(&mut self, me: &str) {
        let Some(shared) = self.lists_at(me) else { return };
        let Some((key, owner)) = shared.old.clone() else { return };
        let word = Word::Shared { code: shared.key.code(), name: shared.view().name, was: Some(key.address()), by: None };
        let to = if shared.told { Vec::new() } else { shared.given.clone() };
        shared.told = true;
        self.lists_keep();
        if !to.is_empty() {
            self.pals_tell(&to, word);
        }
        let me = me.to_string();
        std::thread::spawn(move || {
            let done = matches!(shared::erase(jam_ui::server(), &key, &owner), Ok(()) | Err(shared::Trouble::None));
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    if let Some(shared) = app.lists_at(&me).filter(|_| done) {
                        if shared.old.as_ref().is_some_and(|o| o.0 == key) {
                            shared.old = None;
                            shared.told = false;
                            app.lists_keep();
                            app.push_lists();
                        }
                    }
                })
            });
        });
    }

    /// The user deletes it here: the others keep it, and see that this person left.
    pub(crate) fn list_leave(&mut self, playlist: u64) {
        let Some(me) = self.playlists.iter().find(|p| p.id == playlist).and_then(|p| p.shared.clone()) else { return };
        let Some(at) = self.lists.all.iter().position(|s| s.me == me) else { return };
        let mut shared = self.lists.all.remove(at);
        self.lists_keep();
        if shared.gone {
            return;
        }
        let alone = shared.view().people.iter().all(|p| p.0 == me);
        shared.change(Change::Left { id: me });
        std::thread::spawn(move || match shared.owner.clone().filter(|_| alone) {
            Some(owner) => drop(shared::erase(jam_ui::server(), &shared.key, &owner)),
            None => drop(Trip::go(jam_ui::server(), shared)),
        });
    }

    /// For everyone: each one keeps the songs in a list of their own.
    fn list_stop(&mut self, me: &str) {
        let Some(shared) = self.lists_at(me) else { return };
        let (Some(owner), key) = (shared.owner.clone(), shared.key) else { return };
        let me = me.to_string();
        std::thread::spawn(move || {
            let done = matches!(shared::erase(jam_ui::server(), &key, &owner), Ok(()) | Err(shared::Trouble::None));
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    if !done {
                        return app.notify("Sin conexión. La lista sigue compartida: prueba otra vez en un momento".into());
                    }
                    app.lists.all.retain(|s| s.me != me);
                    for list in app.playlists.iter_mut().filter(|p| p.shared.as_ref() == Some(&me)) {
                        list.shared = None;
                    }
                    app.lists_keep();
                    app.save_playlists();
                    app.lists_close();
                    app.render();
                    app.notify("Ya no se comparte. Cada uno se queda con sus canciones".into());
                })
            });
        });
    }

    fn lists_close(&mut self) {
        self.lists.offer = None;
        if let Some(ui) = self.ui() {
            ui.global::<crate::Lists>().set_open(false);
        }
    }

    /// The sheet of a list: sharing it, or who is in it.
    pub(crate) fn list_sheet(&mut self, playlist: u64) {
        let Some(list) = self.playlists.iter().find(|p| p.id == playlist && p.id != playlists::FAVORITES) else {
            return self.notify("«Mis favoritos» es solo tuya. Comparte otra lista".into());
        };
        if list.origin.is_some() {
            return self.notify(format!("«{}» se actualiza desde YouTube Music. Para compartirla, guarda sus canciones en otra lista", list.name));
        }
        self.lists.open = self.list_of(playlist).map(|s| s.me.clone()).unwrap_or_default();
        let (name, some) = (list.name.clone(), !list.items.is_empty());
        self.push_lists();
        if let Some(ui) = self.ui() {
            let lists = ui.global::<crate::Lists>();
            lists.set_name(name.into());
            lists.set_id(playlist.to_string().into());
            lists.set_empty(!some);
            lists.set_offered(false);
            lists.set_sure(0);
            lists.set_open(true);
        }
    }

    fn list_start(&mut self, playlist: u64) {
        let Some(list) = self.playlists.iter().find(|p| p.id == playlist && p.origin.is_none() && p.id != playlists::FAVORITES).cloned() else { return };
        if self.list_of(playlist).is_some() {
            return;
        }
        if list.items.len() > shared::MAX_SONGS {
            return self.notify(format!("Se pueden compartir listas de hasta {} canciones", shared::MAX_SONGS));
        }
        let library = self.library_map();
        let songs: Vec<_> = list.items.iter().map(|i| (i.clone(), self.track_to_remote_spec(&Track::from_item(i, self.settings.prefer_opus, &library)))).collect();
        drop(library);
        let Some(shared) = Shared::start(&list.name, songs, &self.jam_name()) else { return };
        let me = shared.me.clone();
        // One that was shared before and no longer is.
        self.lists.all.retain(|s| Some(&s.me) != list.shared.as_ref());
        self.lists.all.push(shared);
        if let Some(list) = self.playlists.iter_mut().find(|p| p.id == playlist) {
            list.shared = Some(me.clone());
        }
        self.lists.open = me.clone();
        self.lists_keep();
        self.save_playlists();
        self.lists_visit(&me);
        self.push_lists();
        self.render();
    }

    pub(crate) fn lists_action(&mut self, id: &str, action: &str) {
        let me = self.lists.open.clone();
        match action {
            "sheet" => {
                if let View::Playlist(id) = self.view {
                    self.list_sheet(id);
                }
            }
            "start" => {
                if let Ok(id) = id.parse() {
                    self.list_start(id);
                }
            }
            "copy-of" => {
                self.lists_close();
                if let Ok(id) = id.parse() {
                    self.playlist_command(id, "recommend");
                }
            }
            "share" => {
                let Some(link) = self.list_link() else { return };
                let name = self.lists_at(&me).map(|s| s.view().name).unwrap_or_default();
                self.share_link("Lista compartida en Koda", &format!("Hagamos juntos la lista «{name}» en Koda: {link}"), &link);
            }
            "link" => {
                if let Some(link) = self.list_link() {
                    self.copy_link(&link);
                }
            }
            "friend" => {
                let Some(shared) = self.lists_at(&me) else { return };
                let word = Word::Shared { code: shared.key.code(), name: shared.view().name, was: None, by: None };
                self.lists_close();
                self.give(word);
            }
            "out" => self.list_renew(&me, Some(id)),
            "renew" => {
                self.list_renew(&me, None);
                self.notify("Invitación nueva. La anterior ya no sirve".into());
            }
            "stop" => self.list_stop(&me),
            "leave" => {
                self.lists_close();
                if let Some(id) = self.playlists.iter().find(|p| p.shared.as_ref() == Some(&me)).map(|p| p.id) {
                    self.delete_playlist_id(id);
                }
            }
            "enter" => {
                let Some(key) = self.lists.offer.take() else { return };
                self.lists_close();
                self.list_enter(key, None);
            }
            _ => self.lists_close(),
        }
    }

    pub(crate) fn push_lists(&mut self) {
        let Some(ui) = self.ui() else { return };
        let lists = ui.global::<crate::Lists>();
        let flags: Vec<bool> = self.playlists.iter().map(|p| self.list_of(p.id).is_some()).collect();
        lists.set_flags(ModelRc::new(VecModel::from(flags)));
        let Some(shared) = self.lists.all.iter().find(|s| s.me == self.lists.open && !s.gone).cloned() else {
            lists.set_on(false);
            return;
        };
        let people: Vec<String> = shared.view().people.into_iter().filter(|p| p.0 != shared.me).map(|p| if p.1.is_empty() { "Alguien".into() } else { p.1 }).collect();
        lists.set_on(true);
        lists.set_name(shared.view().name.into());
        lists.set_mine(shared.owner.is_some());
        lists.set_changing(shared.old.is_some());
        lists.set_files(match shared.files() {
            0 => String::new(),
            1 => "1 canción es un archivo: la oirá quien también la tenga, o si está en YouTube Music".into(),
            n => format!("{n} canciones son archivos: las oirá quien también las tenga, o si están en YouTube Music"),
        }.into());
        let guests: Vec<Pal> = shared
            .given
            .iter()
            .filter(|_| shared.owner.is_some())
            .filter_map(|id| {
                let name = self.pals_friend(id)?.to_string();
                let photo = self.pals_face(id);
                Some(Pal { id: id.as_str().into(), name: name.into(), has_photo: photo.is_some(), photo: photo.unwrap_or_default(), ..Default::default() })
            })
            .collect();
        let invited: Vec<String> = guests.iter().map(|g| g.name.to_string()).collect();
        lists.set_people(match (people.is_empty(), invited.is_empty()) {
            (true, true) => "Aún no ha entrado nadie más".into(),
            (true, false) => format!("Esperando a {}", who(&invited)).into(),
            _ => format!("Con {}", who(&people)).into(),
        });
        lists.set_guests(ModelRc::new(VecModel::from(guests)));
        if let Some(image) = self.list_link().and_then(|link| jam_ui::qr(&link)) {
            lists.set_code(image);
        }
    }

    // ---- the copy of «Tu Koda» -------------------------------------------------------------------------

    pub(crate) fn lists_kept(&self) -> Vec<Kept> {
        self.lists.all.iter().filter(|s| !s.gone).map(|s| Kept { key: s.key, owner: s.owner.clone(), given: s.given.clone(), from: s.from.clone(), me: s.me.clone() }).collect()
    }

    /// `copied` are the lists of the same copy: a shared one shows what it had until the server
    /// answers, and stays if nobody shares it any more. Says how many came back.
    pub(crate) fn lists_bring(&mut self, kept: Vec<Kept>, mut copied: Vec<Playlist>) -> usize {
        let name = self.jam_name();
        let mut back = 0;
        for Kept { key, owner, given, from, me } in kept.into_iter().take(200) {
            if self.lists.all.iter().any(|s| s.key == key || s.me == me) {
                continue;
            }
            if let Some(mut shared) = Shared::enter_as(key, &name, me).or_else(|| Shared::enter(key, &name)) {
                (shared.owner, shared.given, shared.from) = (owner, given, from);
                if let Some(at) = copied.iter().position(|p| p.shared.as_ref() == Some(&shared.me)) {
                    let list = copied.remove(at);
                    let items = list.items.into_iter().map(|i| self.resolve_synced_item(i)).collect();
                    let id = playlists::next_id(&self.playlists);
                    self.playlists.push(Playlist { id, items, origin: None, unavailable: Vec::new(), ..list });
                    back += 1;
                }
                self.lists.all.push(shared);
            }
        }
        self.lists_keep();
        self.save_playlists();
        self.lists_tick();
        back
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use connect::RemoteTrackSpec;

    #[test]
    fn the_news_say_who_and_what() {
        let song = |t: &str| RemoteTrackSpec { title: t.into(), ..Default::default() };
        let entry = |id: &str, by: &str| shared::Entry { id: id.into(), by: by.into(), song: song("Sol") };
        let before = State { name: "Viaje".into(), entries: vec![entry("1", "Ana")], people: vec![("a".into(), "Ana".into())], ..Default::default() };
        let mut after = before.clone();
        assert!(news(&before, &after, "a").is_none());
        after.people.push(("b".into(), "Luis".into()));
        assert_eq!(news(&before, &after, "a").unwrap(), "Luis entró en «Viaje»");
        assert!(news(&before, &after, "b").is_none(), "not oneself");
        after.entries.push(entry("2", "Luis"));
        assert_eq!(news(&before, &after, "a").unwrap(), "Luis añadió «Sol» a «Viaje»");
        after.entries.push(entry("3", "Eva"));
        assert_eq!(news(&before, &after, "a").unwrap(), "Tus amigos añadieron 2 canciones a «Viaje»");
        assert!(news(&after, &before, "a").is_none());
    }
}
