//! Lists of the community in the app (`community.rs` talks to the server).
//!
//! Each one is one more of the user's lists, that fills itself. Adding a song to it, taking one out
//! or voting goes to the server, and what everyone has comes back.

use super::*;
use slint::SharedPixelBuffer;
use community::{Act, Community, Role, Trouble, MARK};

const LINK: &str = "https://koda-player.pages.dev/comunidad#";
const FILE: &str = "community.key";
/// How often it is looked at: on screen, and otherwise.
const SEEN: Duration = Duration::from_secs(20);
const UNSEEN: Duration = Duration::from_secs(60 * 60);
const TICK: Duration = Duration::from_secs(5);
/// Songs asked to YouTube at a time.
const TITLES: usize = share::MAX_SONGS;

#[derive(Default)]
struct Visit {
    busy: bool,
    last: Option<Instant>,
    failed: u32,
}

#[derive(Default)]
pub(crate) struct Commons {
    all: Vec<Community>,
    visits: HashMap<String, Visit>,
    timer: Timer,
    /// The one whose sheet is open.
    open: String,
    /// Seen, but not followed yet.
    offer: Option<Community>,
    /// What YouTube says of each song. `None`: it no longer has it.
    titles: HashMap<String, Option<Item>>,
    seeking: bool,
    sought: Option<Instant>,
    /// The next picture the user picks is for a list. `Some`: picked.
    pub(crate) picking: bool,
    image: Option<String>,
    /// The list whose songs are about to be published.
    source: u64,
}

fn file() -> PathBuf {
    paths::config().join(FILE)
}

fn sorry(trouble: &Trouble) -> &'static str {
    match trouble {
        Trouble::None => "Esa lista ya no existe",
        Trouble::No => "No tienes permiso para hacer eso en esta lista",
        Trouble::Enough => "Ya has hecho mucho por hoy en esta lista. Sigue mañana",
        Trouble::Full => "Esta lista está llena",
        Trouble::Later => "Sin conexión con el servidor. Prueba otra vez en un momento",
    }
}

fn link_of(list: &Community) -> String {
    format!("{LINK}{}{}", list.address, share::dress(&list.name, list.heard().first().map(|s| s.id.as_str())))
}

impl App {
    pub(crate) fn commons_load(&mut self) {
        self.commons.all = vault::read_file(&file()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        self.commons.timer.start(TimerMode::Repeated, TICK, || with_app(App::commons_tick));
        self.commons_tick();
    }

    fn commons_keep(&self) {
        if let Ok(json) = serde_json::to_vec(&self.commons.all) {
            vault::write_file(&file(), &json);
        }
    }

    pub(crate) fn common_of(&self, playlist: u64) -> Option<&Community> {
        let address = self.playlists.iter().find(|p| p.id == playlist)?.community.as_ref()?;
        self.commons.all.iter().find(|c| c.address == *address)
    }

    fn common_here(&self) -> Option<&Community> {
        let View::Playlist(id) = self.view else { return None };
        self.common_of(id)
    }

    fn common(&self, address: &str) -> Option<&Community> {
        self.commons.all.iter().find(|c| c.address == address)
    }

    /// What goes under its title.
    pub(crate) fn common_says(&self, playlist: u64) -> Option<String> {
        let list = self.common_of(playlist)?;
        if list.gone {
            return Some("Ya no se actualiza".into());
        }
        let waiting = if list.keeps() { list.waiting().len() } else { 0 };
        Some(match waiting {
            0 => "De la comunidad".into(),
            1 => "1 canción espera tu visto bueno".into(),
            n => format!("{n} canciones esperan tu visto bueno"),
        })
    }

    pub(crate) fn common_empty(&self, playlist: u64) -> Option<(String, String)> {
        let list = self.common_of(playlist)?;
        let some = !list.heard().is_empty();
        Some(if some { ("Cargando sus canciones…".into(), String::new()) } else { ("Aún no tiene canciones".into(), "Añade la primera: en el menú de cualquier canción, elige «Guardar en una lista» y luego esta.".into()) })
    }

    /// Its own picture, if it has one.
    pub(crate) fn common_cover(&self, playlist: u64) -> Option<(String, ArtSource)> {
        let list = self.common_of(playlist).filter(|l| !l.image.is_empty())?;
        let key = format!("comunidad:{}:{}", list.address, relay::hex(&relay::mac(&[0; 32], &list.image))[..16].to_owned());
        if art::cached_file(&key).is_none() {
            art::keep(&key, &people::read_cover(&list.image)?);
        }
        // Read from the cache; without an address it would count as having no cover.
        Some((key, ArtSource::Url("comunidad".into())))
    }

    /// Votes in favour of the song in a row, and whether one is mine.
    pub(crate) fn common_votes(&self, row: usize) -> Option<(i32, bool)> {
        let list = self.common_here().filter(|l| !l.gone)?;
        let song = self.common_song(list, row)?;
        Some((song.up.min(99_999) as i32, list.votes.get(&song.n) == Some(&1)))
    }

    /// Who added it, when it was not this person.
    pub(crate) fn common_by(&self, row: usize) -> Option<String> {
        let list = self.common_here()?;
        let song = self.common_song(list, row)?;
        let by = list.by(song);
        (song.who != list.who && !by.is_empty()).then(|| format!("añadida por {by}"))
    }

    fn common_song<'a>(&self, list: &'a Community, row: usize) -> Option<&'a community::Song> {
        let View::Playlist(id) = self.view else { return None };
        list.song(self.playlists.iter().find(|p| p.id == id)?.items.get(row)?.youtube_id()?)
    }

    // ---- fetching -----------------------------------------------------------------------------------

    /// One that came with the lists of another device of this person: it is followed here too.
    fn commons_missing(&mut self) {
        let missing: Vec<String> = self.playlists.iter().filter_map(|p| p.community.clone()).filter(|a| self.common(a).is_none()).collect();
        for address in missing {
            match Community::enter(address.clone()) {
                Some(list) => self.commons.all.push(list),
                None => self.playlists.iter_mut().filter(|p| p.community.as_ref() == Some(&address)).for_each(|p| p.community = None),
            }
        }
    }

    // ---- the copy of «Tu Koda» ----------------------------------------------------------------------

    pub(crate) fn commons_kept(&self) -> Vec<community::Kept> {
        self.commons.all.iter().filter(|c| !c.gone).map(Community::kept).collect()
    }

    /// Whoever made a list, or added songs, is still the same person in it.
    pub(crate) fn commons_bring(&mut self, kept: Vec<community::Kept>) {
        for list in kept.into_iter().take(200).filter_map(Community::back) {
            if self.playlists.iter().any(|p| p.community.as_ref() == Some(&list.address)) && !self.common(&list.address).is_some_and(Community::mine) {
                self.commons.all.retain(|c| c.address != list.address);
                self.commons.visits.remove(&list.address);
                self.commons.all.push(list);
            }
        }
        self.commons_keep();
        self.commons_tick();
    }

    fn commons_tick(&mut self) {
        self.commons_missing();
        let here = self.common_here().filter(|_| self.in_front).map(|c| c.address.clone());
        let due: Vec<String> = self
            .commons
            .all
            .iter()
            .filter(|c| !c.gone)
            .filter(|c| {
                let Some(visit) = self.commons.visits.get(&c.address) else { return true };
                let wait = match visit.failed {
                    0 if here.as_ref() == Some(&c.address) => SEEN,
                    0 => UNSEEN,
                    n => Duration::from_secs(10 << n.min(6)),
                };
                !visit.busy && visit.last.is_none_or(|l| l.elapsed() >= wait)
            })
            .map(|c| c.address.clone())
            .collect();
        for address in due {
            self.common_do(&address, None);
        }
        self.commons_seek();
    }

    pub(crate) fn commons_look(&mut self) {
        if let Some(address) = self.common_here().filter(|c| !c.gone).map(|c| c.address.clone()) {
            if self.commons.visits.get(&address).is_none_or(|v| v.last.is_none_or(|l| l.elapsed() > Duration::from_secs(3))) {
                self.common_do(&address, None);
            }
        }
    }

    /// Does something in a list, or only fetches what is new.
    fn common_do(&mut self, address: &str, act: Option<Act>) {
        let Some(mut list) = self.common(address).cloned() else { return };
        let visit = self.commons.visits.entry(address.into()).or_default();
        if visit.busy {
            // One at a time, so that no answer steps on another.
            if act.is_some() {
                let address = address.to_string();
                Timer::single_shot(Duration::from_millis(250), move || with_app(|app| app.common_do(&address, act)));
            }
            return;
        }
        visit.busy = true;
        visit.last = Some(Instant::now());
        let name = self.jam_name();
        std::thread::spawn(move || {
            let asked = act.clone();
            let done = match act {
                Some(act) => list.act(jam_ui::server(), act, &name).map(Some),
                None => list.visit(jam_ui::server()).map(|_| None),
            };
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.common_back(list, asked, done)));
        });
    }

    fn common_back(&mut self, list: Community, asked: Option<Act>, done: Result<Option<(usize, bool)>, Trouble>) {
        let address = list.address.clone();
        if let Some(visit) = self.commons.visits.get_mut(&address) {
            visit.busy = false;
            visit.failed = if done == Err(Trouble::Later) { visit.failed + 1 } else { 0 };
        }
        let name = list.name.clone();
        let Some(old) = self.commons.all.iter_mut().find(|c| c.address == address) else { return };
        let ended = list.gone && !old.gone;
        *old = list;
        self.commons_keep();
        match (&asked, &done) {
            _ if ended => self.notify(format!("«{name}» ya no existe. Sus canciones se quedan en tu lista")),
            (Some(_), Err(trouble)) => self.notify(sorry(trouble).into()),
            (Some(Act::Add(_)), Ok(Some((0, _)))) => self.notify(format!("Ya está en «{name}», o alguien la quitó")),
            (Some(Act::Add(_)), Ok(Some((n, true)))) => self.notify(format!("{} a «{name}». Se {} cuando alguien le dé el visto bueno", count(*n, "canción enviada", "canciones enviadas"), if *n == 1 { "verá" } else { "verán" })),
            (Some(Act::Add(_)), Ok(Some((n, false)))) => self.notify(format!("{} a «{name}»", count(*n, "canción añadida", "canciones añadidas"))),
            _ => {}
        }
        self.common_rebuild(&address);
        self.commons_seek();
    }

    /// Puts in the playlist what the list has now, as far as the titles are known.
    fn common_rebuild(&mut self, address: &str) {
        let Some(list) = self.common(address).cloned() else { return };
        let Some(at) = self.playlists.iter().position(|p| p.community.as_deref() == Some(address)) else { return };
        if !list.gone {
            let known: HashMap<&str, &Item> = self.playlists[at].items.iter().filter_map(|i| Some((i.youtube_id()?, i))).collect();
            let items: Vec<Item> = list.heard().into_iter().filter_map(|s| self.commons.titles.get(&s.id).cloned().flatten().or_else(|| known.get(s.id.as_str()).map(|i| (*i).clone()))).collect();
            let name = if self.playlists[at].renamed { self.playlists[at].name.clone() } else { list.name.clone() };
            if self.playlists[at].items != items || self.playlists[at].name != name {
                self.playlists[at].items = items;
                self.playlists[at].name = name;
                self.save_playlists();
            }
        }
        let here = self.common_here().is_some_and(|c| c.address == address);
        // A menu open on a song: the list does not change under it.
        let holding = self.ui().is_some_and(|ui| ui.global::<Device>().get_holding());
        if (here && !holding) || self.view == View::Playlists {
            self.render();
        }
        self.push_commons();
    }

    /// The titles of the songs that are only an id here.
    fn commons_seek(&mut self) {
        if self.commons.seeking || self.commons.sought.is_some_and(|s| s.elapsed() < Duration::from_secs(60)) {
            return;
        }
        let mut found = None;
        for list in self.commons.all.iter().filter(|c| !c.gone) {
            let Some(playlist) = self.playlists.iter().find(|p| p.community.as_ref() == Some(&list.address)) else { continue };
            let known: HashSet<&str> = playlist.items.iter().filter_map(Item::youtube_id).collect();
            let waiting = if list.keeps() { list.waiting() } else { Vec::new() };
            let ids: Vec<String> = list.heard().into_iter().chain(waiting).filter(|s| !known.contains(s.id.as_str()) && !self.commons.titles.contains_key(&s.id)).take(TITLES).map(|s| s.id.clone()).collect();
            if !ids.is_empty() {
                found = Some((list.address.clone(), ids));
                break;
            }
        }
        let Some((address, ids)) = found else { return };
        self.commons.seeking = true;
        std::thread::spawn(move || {
            let songs = share::look_up(&ids);
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.commons.seeking = false;
                    let Ok(songs) = songs else {
                        app.commons.sought = Some(Instant::now());
                        return;
                    };
                    let prefer_opus = app.settings.prefer_opus;
                    app.commons.titles.extend(ids.into_iter().map(|id| (id, None)));
                    for song in songs {
                        app.commons.titles.insert(song.id.clone(), Some(Track::from_yt(&song, prefer_opus).to_item()));
                    }
                    app.common_rebuild(&address);
                    app.commons_seek();
                })
            });
        });
    }

    // ---- following ----------------------------------------------------------------------------------

    /// Someone's link was opened: what the list is shows first.
    pub(crate) fn common_invited(&mut self, text: &str) -> bool {
        let Some(word) = text.split_whitespace().find(|w| w.contains(MARK)) else { return false };
        let Some(address) = community::parse(word) else {
            if !word.contains(LINK.trim_start_matches("https://")) && !word.contains("koda://comunidad") {
                return false;
            }
            self.notify("Este enlace no está completo. Pide que te lo manden otra vez".into());
            return true;
        };
        if let Some(id) = self.playlists.iter().find(|p| p.community.as_ref() == Some(&address)).map(|p| p.id) {
            self.common_show(id);
            return true;
        }
        let Some(mut list) = Community::enter(address) else { return false };
        self.notify("Buscando la lista…".into());
        std::thread::spawn(move || {
            let seen = list.visit(jam_ui::server());
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match seen {
                    Ok(()) => {
                        app.commons.offer = Some(list);
                        app.common_sheet_open("offer");
                    }
                    Err(trouble) => app.notify(sorry(&trouble).into()),
                })
            });
        });
        true
    }

    fn common_show(&mut self, id: u64) {
        self.uncover();
        if let Some(ui) = self.ui() {
            ui.set_mail_open(false);
        }
        self.go(View::Playlist(id));
    }

    fn common_follow(&mut self, list: Community, known: Vec<Item>) -> u64 {
        let id = playlists::next_id(&self.playlists);
        self.playlists.push(Playlist { community: Some(list.address.clone()), brought: None, shared: None, unavailable: Vec::new(), pinned: None, renamed: false, id, name: list.name.clone(), items: known, origin: None });
        let address = list.address.clone();
        self.commons.all.push(list);
        self.commons_keep();
        self.save_playlists();
        self.common_rebuild(&address);
        self.commons_seek();
        id
    }

    /// Taken out of this Koda. The others keep it, also when it is this person's.
    pub(crate) fn common_leave(&mut self, playlist: u64) {
        let Some(address) = self.playlists.iter().find(|p| p.id == playlist).and_then(|p| p.community.clone()) else { return };
        self.commons.all.retain(|c| c.address != address);
        self.commons_keep();
    }

    // ---- what is done in it -------------------------------------------------------------------------

    /// `true`: that list is of the community, and the songs are on their way.
    pub(crate) fn common_add(&mut self, tracks: &[Track], playlist: usize) -> bool {
        let Some(list) = self.playlists.get(playlist).filter(|p| p.community.is_some()) else { return false };
        let (id, name) = (list.id, list.name.clone());
        let Some(list) = self.common_of(id).filter(|c| !c.gone) else {
            self.notify(format!("«{name}» ya no se actualiza. Guarda la canción en otra lista"));
            return true;
        };
        if list.barred {
            self.notify("Quien lleva esta lista no te deja añadir canciones".into());
            return true;
        }
        let address = list.address.clone();
        let ids: Vec<String> = tracks.iter().filter_map(|t| self.common_id(t)).collect();
        let files = tracks.len() - ids.len();
        if ids.is_empty() {
            self.notify("A una lista de la comunidad solo van canciones que estén en YouTube Music".into());
            return true;
        }
        // Their titles are already known here.
        for track in tracks {
            if let (Item::YouTube { id, .. }, item) = (track.to_item(), track.to_item()) {
                self.commons.titles.insert(id, Some(item));
            }
        }
        if files > 0 {
            self.notify(format!("{} no {} en YouTube Music y se {} fuera", count(files, "canción", "canciones"), if files == 1 { "está" } else { "están" }, if files == 1 { "queda" } else { "quedan" }));
        }
        self.common_do(&address, Some(Act::Add(ids)));
        true
    }

    fn common_id(&self, track: &Track) -> Option<String> {
        match &track.source {
            Source::YouTube { id, .. } => Some(id.clone()),
            Source::File(path) => self.yt_ids.get(path).cloned(),
        }
    }

    /// `true`: it was something of a list of the community.
    pub(crate) fn common_row(&mut self, row: usize, action: &str) -> bool {
        if !matches!(action, "vote" | "vote-against" | "remove") {
            return false;
        }
        let Some(list) = self.common_here().cloned() else { return false };
        if list.gone {
            // Only a list like any other now.
            return false;
        }
        let Some(song) = self.common_song(&list, row).cloned() else { return true };
        let mine = list.votes.get(&song.n).copied().unwrap_or(0);
        let act = match action {
            "vote" => Act::Vote(song.n, if mine == 1 { 0 } else { 1 }),
            "vote-against" => {
                self.notify(if mine == -1 { "Voto quitado" } else { "Anotado. Si más gente opina igual, dejará de sonar" }.into());
                Act::Vote(song.n, if mine == -1 { 0 } else { -1 })
            }
            _ if list.may_remove(&song) => Act::Remove(song.n),
            _ => {
                self.notify("Solo la quita quien la añadió o un moderador. Puedes marcar «No encaja aquí»".into());
                return true;
            }
        };
        self.common_do(&list.address, Some(act));
        true
    }

    // ---- its sheet ----------------------------------------------------------------------------------

    /// `mode`: "offer", "make", "edit" or "list".
    /// Of the community, published by this person and still there.
    pub(crate) fn common_own(&self, playlist: u64) -> bool {
        self.common_of(playlist).is_some_and(|c| c.mine() && !c.gone)
    }

    pub(crate) fn common_edit(&mut self, playlist: u64) {
        self.common_sheet(playlist);
        if let Some(ui) = self.ui() {
            ui.global::<crate::Commons>().set_mode("edit".into());
        }
    }

    pub(crate) fn common_ask_close(&mut self, playlist: u64) {
        self.common_sheet(playlist);
        if let Some(ui) = self.ui() {
            ui.global::<crate::Commons>().set_sure(1);
        }
        self.notify("Es tuya: ciérrala antes de quitarla de Koda".into());
    }

    /// `true`: its link was handed over, which is worth more than a copy of its songs today.
    pub(crate) fn common_share(&mut self, playlist: u64) -> bool {
        let Some(address) = self.common_of(playlist).filter(|c| !c.gone).map(|c| c.address.clone()) else { return false };
        self.commons.open = address;
        self.commons_action("", "share");
        true
    }

    fn common_sheet_open(&mut self, mode: &str) {
        self.commons.image = None;
        self.push_commons();
        if let Some(ui) = self.ui() {
            let commons = ui.global::<crate::Commons>();
            commons.set_mode(mode.into());
            commons.set_sure(0);
            commons.set_open(true);
        }
    }

    fn common_close(&mut self) {
        self.commons.offer = None;
        self.commons.picking = false;
        if let Some(ui) = self.ui() {
            ui.global::<crate::Commons>().set_open(false);
        }
    }

    pub(crate) fn common_sheet(&mut self, playlist: u64) {
        if let Some(address) = self.common_of(playlist).map(|c| c.address.clone()) {
            self.commons.open = address;
            return self.common_sheet_open("list");
        }
        let Some(list) = self.playlists.iter().find(|p| p.id == playlist) else { return };
        let (name, some) = (list.name.clone(), list.items.iter().filter(|i| i.youtube_id().is_some()).count());
        let files = list.items.len() - some;
        self.commons.open.clear();
        self.commons.source = playlist;
        self.common_sheet_open("make");
        if let Some(ui) = self.ui() {
            let commons = ui.global::<crate::Commons>();
            commons.set_name(if playlist == playlists::FAVORITES { "".into() } else { name.into() });
            commons.set_about("".into());
            commons.set_asks(false);
            commons.set_has_image(false);
            commons.set_note(match (some, files) {
                (_, 0) => "".into(),
                (0, _) => "Sus canciones son archivos tuyos y no se publican. La lista empezará vacía.".into(),
                (_, 1) => "1 canción es un archivo tuyo y no se publica.".into(),
                (_, n) => slint::format!("{n} canciones son archivos tuyos y no se publican."),
            });
        }
    }

    pub(crate) fn common_picture(&mut self, file: PathBuf, ours: bool) {
        self.commons.picking = false;
        std::thread::spawn(move || {
            let image = people::cover(&file);
            if ours {
                let _ = std::fs::remove_file(&file);
            }
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match image {
                    Ok(image) => {
                        if let (Some(ui), Some(picture)) = (app.ui(), people::read_cover(&image)) {
                            let commons = ui.global::<crate::Commons>();
                            commons.set_image(Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&picture, picture.width(), picture.height())));
                            commons.set_has_image(true);
                        }
                        app.commons.image = Some(image);
                    }
                    Err(error) => app.notify(error),
                })
            });
        });
    }

    pub(crate) fn commons_action(&mut self, id: &str, action: &str) {
        let address = self.commons.open.clone();
        match action {
            "sheet" => {
                if let View::Playlist(id) = self.view {
                    self.common_sheet(id);
                }
            }
            "follow" => {
                let Some(list) = self.commons.offer.take() else { return };
                self.common_close();
                let name = list.name.clone();
                let id = self.common_follow(list, Vec::new());
                self.common_show(id);
                self.notify(format!("Sigues «{name}». Está en tus listas"));
            }
            "image" => {
                self.commons.picking = true;
                #[cfg(target_os = "android")]
                if let Err(error) = android::pick_picture() {
                    self.commons.picking = false;
                    self.notify(error);
                }
                #[cfg(feature = "desktop")]
                match rfd::FileDialog::new().set_title("Elige la imagen de la lista").add_filter("Imágenes", &["jpg", "jpeg", "png", "webp", "bmp", "gif"]).pick_file() {
                    Some(file) => self.common_picture(file, false),
                    None => self.commons.picking = false,
                }
            }
            "no-image" => {
                self.commons.image = Some(String::new());
                if let Some(ui) = self.ui() {
                    ui.global::<crate::Commons>().set_has_image(false);
                }
            }
            "save" => self.common_save(),
            "share" | "link" | "friend" => {
                let Some(list) = self.common(&address) else { return };
                let (link, name) = (link_of(list), list.name.clone());
                if action == "link" {
                    return self.copy_link(&link);
                }
                self.share_link("Lista de la comunidad en Koda", &format!("«{name}», una lista de Koda que hacemos entre todos: {link}"), &link);
            }
            "allow" | "remove" => {
                if let Ok(n) = id.parse() {
                    self.common_do(&address, Some(if action == "allow" { Act::Allow(n) } else { Act::Remove(n) }));
                }
            }
            "bar" | "unbar" => self.common_do(&address, Some(Act::Bar(id.into(), action == "bar"))),
            "mod" | "unmod" => self.common_do(&address, Some(Act::Moderator(id.into(), action == "mod"))),
            "erase" => self.common_erase(&address),
            _ => self.common_close(),
        }
    }

    /// What the form says: a new list, or changes to one.
    fn common_save(&mut self) {
        let Some(ui) = self.ui() else { return };
        let form = ui.global::<crate::Commons>();
        let (name, about, asks) = (form.get_name().trim().to_string(), form.get_about().trim().to_string(), form.get_asks());
        if name.is_empty() {
            return self.notify("Ponle un nombre a la lista".into());
        }
        if form.get_busy() {
            return;
        }
        let making = self.commons.open.is_empty();
        let list = if making { Community::start() } else { self.common(&self.commons.open).cloned() };
        let Some(mut list) = list else { return };
        let image = if making { Some(self.commons.image.clone().unwrap_or_default()) } else { self.commons.image.clone() };
        let known: Vec<Item> = if making { self.playlists.iter().find(|p| p.id == self.commons.source).map(|p| p.items.iter().filter(|i| i.youtube_id().is_some()).cloned().collect()).unwrap_or_default() } else { Vec::new() };
        let ids: Vec<String> = known.iter().filter_map(|i| i.youtube_id().map(str::to_string)).collect();
        let me = self.jam_name();
        form.set_busy(true);
        std::thread::spawn(move || {
            let mut done = list.describe(jam_ui::server(), &name, &about, image.as_deref(), asks);
            if done.is_ok() && !ids.is_empty() {
                done = list.act(jam_ui::server(), Act::Add(ids), &me).map(|_| ());
            }
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.common_saved(list, known, making, done)));
        });
    }

    fn common_saved(&mut self, list: Community, known: Vec<Item>, making: bool, done: Result<(), Trouble>) {
        if let Some(ui) = self.ui() {
            ui.global::<crate::Commons>().set_busy(false);
        }
        // Made, though not every song got there: it is there and can be fed later.
        let there = done.is_ok() || (making && !list.name.is_empty());
        if let Err(trouble) = &done {
            self.notify(sorry(trouble).into());
        }
        if !there {
            return;
        }
        let address = list.address.clone();
        if making {
            // Nothing would be lost: the user's list becomes this one instead of being there twice.
            let source = self.commons.source;
            let whole = |p: &Playlist| p.id == source && p.id != playlists::FAVORITES && p.origin.is_none() && p.shared.is_none() && p.items.len() == known.len();
            let id = match self.playlists.iter().position(whole) {
                Some(at) => {
                    self.playlists[at].community = Some(address.clone());
                    self.playlists[at].renamed = false;
                    self.commons.all.push(list);
                    self.commons_keep();
                    self.common_rebuild(&address);
                    self.save_playlists();
                    source
                }
                None => self.common_follow(list, known),
            };
            self.common_show(id);
        } else if let Some(old) = self.commons.all.iter_mut().find(|c| c.address == address) {
            *old = list;
            self.commons_keep();
            if let Some(p) = self.playlists.iter_mut().find(|p| p.community.as_ref() == Some(&address)) {
                p.renamed = false;
            }
            self.common_rebuild(&address);
        }
        self.commons.open = address;
        self.common_sheet_open("list");
    }

    /// For everyone: each one keeps the songs it had.
    fn common_erase(&mut self, address: &str) {
        let Some(list) = self.common(address).cloned() else { return };
        self.common_close();
        std::thread::spawn(move || {
            let done = list.erase(jam_ui::server());
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match done {
                    Ok(()) | Err(Trouble::None) => {
                        app.commons.all.retain(|c| c.address != list.address);
                        for p in app.playlists.iter_mut().filter(|p| p.community.as_ref() == Some(&list.address)) {
                            p.community = None;
                        }
                        app.commons_keep();
                        app.save_playlists();
                        app.render();
                        app.notify("Ya no es de la comunidad. Sus canciones se quedan en tu lista".into());
                    }
                    Err(trouble) => app.notify(sorry(&trouble).into()),
                })
            });
        });
    }

    pub(crate) fn push_commons(&mut self) {
        let Some(ui) = self.ui() else { return };
        let commons = ui.global::<crate::Commons>();
        let flags: Vec<bool> = self.playlists.iter().map(|p| self.common_of(p.id).is_some_and(|c| !c.gone)).collect();
        commons.set_flags(ModelRc::new(VecModel::from(flags)));
        let Some(list) = self.commons.offer.clone().or_else(|| self.common(&self.commons.open).cloned()) else { return };
        // While it is being written, what comes from outside does not step on it.
        if !(commons.get_open() && commons.get_mode() == "edit") {
            commons.set_name(list.name.clone().into());
            commons.set_about(list.about.clone().into());
            commons.set_asks(list.asks);
            let picture = people::read_cover(&list.image);
            commons.set_has_image(picture.is_some());
            commons.set_image(picture.map(|p| Image::from_rgba8(SharedPixelBuffer::clone_from_slice(&p, p.width(), p.height()))).unwrap_or_default());
        }
        let songs = list.heard().len();
        let hands: HashSet<&str> = list.heard().iter().map(|s| s.who.as_str()).collect();
        commons.set_facts(match (songs, hands.len()) {
            (0, _) => "Aún no tiene canciones".into(),
            (_, 1) => slint::format!("{}, de 1 persona", count(songs, "canción", "canciones")),
            (_, n) => slint::format!("{}, de {n} personas", count(songs, "canción", "canciones")),
        });
        commons.set_mine(list.role == Role::Owner);
        commons.set_keeps(list.keeps());
        let title = |id: &str| match self.commons.titles.get(id) {
            Some(Some(Item::YouTube { title, artist, .. })) => format!("{title}, de {artist}"),
            Some(_) => "Ya no está en YouTube".into(),
            None => "Cargando…".into(),
        };
        let asked: Vec<CommonSong> = if list.keeps() { list.waiting().into_iter().take(50).map(|s| CommonSong { id: s.n.to_string().into(), title: title(&s.id).into(), by: list.by(s).into() }).collect() } else { Vec::new() };
        commons.set_asked(ModelRc::new(VecModel::from(asked)));
        let mut people: Vec<CommonPerson> = if list.keeps() {
            list.people
                .iter()
                .filter(|(who, _)| **who != list.who && **who != list.chief)
                .map(|(who, p)| CommonPerson { id: who.as_str().into(), name: if p.name.is_empty() { "Alguien".into() } else { p.name.as_str().into() }, moderator: p.moderator, barred: p.barred, songs: list.heard().iter().chain(&list.waiting()).filter(|s| s.who == *who).count() as i32 })
                .collect()
        } else {
            Vec::new()
        };
        people.sort_by(|a, b| (b.moderator, b.songs, &a.name).cmp(&(a.moderator, a.songs, &b.name)));
        people.truncate(50);
        commons.set_people(ModelRc::new(VecModel::from(people)));
        if let Some(code) = jam_ui::qr(&link_of(&list)) {
            commons.set_code(code);
        }
    }
}
