//! «Tu Koda» in the app: keeps the copy up to date on its own, shows its key and brings it back
//! (`copy.rs` seals it and talks to the server).

use super::*;
use base64::engine::{general_purpose::STANDARD as B64, Engine};
use copy::{Contents, Kept, Key, Place, Refused, CODE};

/// Without the user asking, a copy is sent at most this often, and only when something changed.
const EVERY: u64 = 3 * 60 * 60;

/// What is remembered besides the key, which is kept sealed in a file of its own.
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Note {
    /// The user said that the key is somewhere safe.
    safe: bool,
    /// When the last one was sent (unix seconds), and what it looked like.
    at: u64,
    print: String,
    /// Another device keeps the copy now: this one stopped.
    other: bool,
}

#[derive(Default)]
pub(crate) struct Copies {
    key: Option<Key>,
    note: Note,
    busy: bool,
    trouble: String,
    /// The key just typed or scanned, and what there is with it.
    found: Option<(Key, Vec<Kept>)>,
    timer: Timer,
    /// Hides the key by itself.
    hide: Timer,
}

fn key_file() -> PathBuf {
    paths::config().join("copy.key")
}

fn note_file() -> PathBuf {
    paths::config().join("copy.json")
}

/// «hoy, 18:21», «ayer, 9:05», «hace 3 días».
fn moment(at: u64) -> String {
    let (now, offset) = (stats::now(), platform::utc_offset());
    let day = stats::when(at, now, offset);
    if !matches!(day.as_str(), "hoy" | "ayer") {
        return day;
    }
    let minutes = (at as i64 + offset).rem_euclid(24 * 60 * 60) / 60;
    format!("{day}, {}:{:02}", minutes / 60, minutes % 60)
}

/// Tells this device from the user's others. It says nothing about it.
fn own_name() -> Option<String> {
    Some(relay::hex(&relay::mac(&jam_ui::device()?, "koda tu koda: device"))[..16].to_string())
}

fn later<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static, then: impl FnOnce(&mut App, T) + Send + 'static) {
    std::thread::spawn(move || {
        let done = work();
        let _ = slint::invoke_from_event_loop(move || with_app(|app| then(app, done)));
    });
}

impl App {
    pub(crate) fn copy_load(&mut self) {
        self.copies.key = vault::read_file(&key_file()).and_then(|b| Key::from_bytes(&b));
        self.copies.note = std::fs::read(note_file()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        self.push_copy();
        if self.copies.key.is_some() {
            self.copy_watch();
        }
    }

    fn copy_watch(&mut self) {
        self.copies.timer.start(TimerMode::Repeated, Duration::from_secs(15 * 60), || {
            with_app(|app| {
                let note = &app.copies.note;
                if !note.other && stats::now().saturating_sub(note.at) >= EVERY {
                    app.copy_send(false, false);
                }
            });
        });
    }

    fn copy_note(&self) {
        if let Ok(json) = serde_json::to_vec(&self.copies.note) {
            let _ = std::fs::write(note_file(), json);
        }
    }

    pub(crate) fn push_copy(&self) {
        let Some(ui) = self.ui() else { return };
        let (safe, copies) = (ui.global::<Safe>(), &self.copies);
        safe.set_on(copies.key.is_some());
        safe.set_other(copies.note.other);
        safe.set_kept(copies.note.safe);
        safe.set_busy(copies.busy);
        safe.set_trouble(copies.trouble.as_str().into());
        safe.set_status(
            match copies.note.at {
                0 => "Guardando la primera copia…".to_string(),
                at => format!("Última copia: {}", moment(at)),
            }
            .into(),
        );
        let found: Vec<SharedString> = copies
            .found
            .iter()
            .flat_map(|(_, kept)| kept)
            .map(|k| moment(k.at / 1000).into())
            .collect();
        safe.set_found(ModelRc::new(VecModel::from(found)));
    }

    /// The first time: a new key and the first copy.
    pub(crate) fn copy_start(&mut self) {
        if self.copies.key.is_some() {
            return;
        }
        let Some(key) = Key::new().filter(|k| vault::write_file(&key_file(), k.bytes())) else {
            return self.notify("Este equipo no pudo guardar la clave de forma segura".into());
        };
        self.copies.key = Some(key);
        self.copies.note = Note::default();
        self.copy_note();
        self.copy_watch();
        self.copy_show(true);
        self.copy_send(true, true);
    }

    /// The words and the code, only while they are looked at.
    pub(crate) fn copy_show(&mut self, on: bool) {
        let Some(ui) = self.ui() else { return };
        let safe = ui.global::<Safe>();
        let key = self.copies.key.as_ref().filter(|_| on);
        let words: Vec<SharedString> = key.map(|k| k.words().into_iter().map(Into::into).collect()).unwrap_or_default();
        safe.set_words(ModelRc::new(VecModel::from(words)));
        safe.set_code(key.and_then(|k| jam_ui::qr(&k.code())).unwrap_or_default());
        safe.set_shown(key.is_some());
        if key.is_none() {
            return self.copies.hide.stop();
        }
        // Not for long, and never still there when coming back to the page.
        let since = Instant::now();
        self.copies.hide.start(TimerMode::Repeated, Duration::from_millis(500), move || {
            with_app(|app| {
                let here = app.view == View::Settings && app.ui().is_some_and(|ui| ui.get_settings_tab() == 10);
                if !here || since.elapsed() > Duration::from_secs(120) {
                    app.copy_show(false);
                }
            });
        });
    }

    pub(crate) fn copy_safe(&mut self) {
        self.copies.note.safe = true;
        self.copy_note();
        self.copy_show(false);
        self.push_copy();
    }

    /// `asked`: the user did, so it goes even if nothing changed and it says how it went. `take`:
    /// from now on it is this device that keeps the copy.
    pub(crate) fn copy_send(&mut self, asked: bool, take: bool) {
        let (Some(key), Some(device), false) = (self.copies.key.clone(), own_name(), self.copies.busy) else { return };
        self.copies.busy = true;
        self.copies.trouble.clear();
        self.push_copy();
        self.settings.save();
        let commons = self.commons_kept();
        let (lists, friends, last, server) = (self.lists_kept(), self.pals.book.for_another(), self.copies.note.print.clone(), jam_ui::server());
        later(
            move || {
                let photo = std::fs::read(people::own_file()).ok().map(|b| B64.encode(b));
                let contents = Contents { files: backup::text(&paths::config())?, friends, device: connect::default_device_name(), photo, lists, commons };
                let print = relay::hex(&relay::mac(key.bytes(), &serde_json::to_string(&contents).map_err(|e| e.to_string())?));
                if print == last && !asked {
                    return Ok(print);
                }
                let sealed = copy::pack(&key, &contents)?;
                Place::of(server, &key).write(&sealed, &device, take).map(|()| print).map_err(|why| match why {
                    Refused::Other => String::new(),
                    Refused::TooBig => "Tu Koda es demasiado grande para la copia".into(),
                    _ => "Sin conexión: la copia se enviará más tarde".into(),
                })
            },
            move |app, done: Result<String, String>| {
                app.copies.busy = false;
                // It was switched off meanwhile.
                if app.copies.key.is_none() {
                    return app.push_copy();
                }
                match done {
                    Ok(print) => {
                        app.copies.note = Note { at: stats::now(), print, other: false, ..app.copies.note.clone() };
                        app.copy_note();
                    }
                    Err(why) if why.is_empty() => {
                        app.copies.note.other = true;
                        app.copy_note();
                    }
                    Err(why) => app.copies.trouble = why,
                }
                app.push_copy();
            },
        );
    }

    /// Erases the copy from the server and forgets the key. If the server does not answer, nothing changes.
    pub(crate) fn copy_stop(&mut self) {
        let (Some(key), false) = (self.copies.key.clone(), self.copies.busy) else { return };
        let ours = !self.copies.note.other;
        self.copies.busy = true;
        self.push_copy();
        let server = jam_ui::server();
        later(
            // What another device keeps is not this one's to erase.
            move || if ours { Place::of(server, &key).erase() } else { Ok(()) },
            move |app, done| {
                app.copies.busy = false;
                match done {
                    Ok(()) | Err(Refused::None) => {
                        let _ = std::fs::remove_file(key_file());
                        let _ = std::fs::remove_file(note_file());
                        app.copies = Copies::default();
                        app.copy_show(false);
                        app.notify(if ours { "La copia se borró del servidor" } else { "Este equipo ya no usa esa copia" }.into());
                    }
                    Err(_) => app.notify("Sin conexión: la copia sigue en el servidor. Prueba más tarde".into()),
                }
                app.push_copy();
            },
        );
    }

    /// Looks for the copies of the key typed or scanned.
    pub(crate) fn copy_find(&mut self, text: &str) {
        if self.copies.busy {
            return;
        }
        let key = match Key::read(text) {
            Ok(key) => key,
            Err(why) => {
                self.copies.trouble = why;
                return self.push_copy();
            }
        };
        self.copies.busy = true;
        self.copies.trouble.clear();
        self.push_copy();
        let server = jam_ui::server();
        later(
            move || {
                let kept = Place::of(server, &key).list();
                (key, kept)
            },
            |app, (key, kept)| {
                app.copies.busy = false;
                match kept {
                    Ok(kept) => app.copies.found = Some((key, kept)),
                    Err(Refused::None) => app.copies.trouble = "Con esa clave no hay ninguna copia".into(),
                    Err(_) => app.copies.trouble = "Sin conexión. Prueba otra vez en un momento".into(),
                }
                app.push_copy();
            },
        );
    }

    pub(crate) fn copy_forget_found(&mut self) {
        self.copies.found = None;
        self.copies.trouble.clear();
        self.push_copy();
    }

    /// Brings one back. What this device already has stays: the two are put together.
    pub(crate) fn copy_restore(&mut self, which: usize) {
        let Some((key, kept)) = self.copies.found.as_ref().filter(|_| !self.copies.busy) else { return };
        let (Some(one), key, server) = (kept.get(which).cloned(), key.clone(), jam_ui::server()) else { return };
        self.copies.busy = true;
        self.push_copy();
        later(
            move || {
                let contents = Place::of(server, &key).read(one.n).map_err(|_| "Sin conexión. Prueba otra vez en un momento")?;
                copy::unpack(&key, &contents).map(|c| (key, c)).ok_or("Esa copia está dañada. Prueba con otra")
            },
            |app, done| {
                app.copies.busy = false;
                match done {
                    Ok((key, contents)) => app.copy_bring(key, contents),
                    Err(why) => app.copies.trouble = why.into(),
                }
                app.push_copy();
            },
        );
    }

    fn copy_bring(&mut self, key: Key, contents: Contents) {
        let config = paths::config();
        let read = |name: &str| backup::part(&contents.files, name).unwrap_or_default();
        let mut bundle = connect::SyncBundle {
            playlists: serde_json::from_str(&read("playlists.json")).unwrap_or_default(),
            followed: serde_json::from_str(&read("artists.json")).unwrap_or_default(),
            listens: read("history.jsonl").lines().filter_map(|l| serde_json::from_str(l).ok()).collect(),
        };
        bundle = connect::sanitize_bundle(bundle);
        // The name first: the lists and the friends are told it.
        if let Some(name) = serde_json::from_str::<serde_json::Value>(&read("settings.json")).ok().and_then(|s| Some(s.get("jam_name")?.as_str()?.to_string())) {
            if self.settings.jam_name.trim().is_empty() {
                self.jam_rename(&name);
            }
        }
        // Those shared with friends come back as such, not as one more list of the same name.
        let (shared, own): (Vec<_>, Vec<_>) = std::mem::take(&mut bundle.playlists).into_iter().partition(|p| contents.lists.iter().any(|l| l.is(p)));
        bundle.playlists = own;
        let mut counts = self.merge_sync_bundle(bundle);
        counts.playlists += self.lists_bring(contents.lists, shared);
        self.commons_bring(contents.commons);
        let friends = self.pals_join(contents.friends);
        if let Some(photo) = contents.photo.filter(|_| !people::own_file().exists()).and_then(|p| B64.decode(p).ok()) {
            // Through the same door as any other picture: it is decoded and written again.
            let file = config.join("foto-de-la-copia.tmp");
            if std::fs::write(&file, photo).is_ok() {
                self.photo_chosen(file, true);
            }
        }
        let settings = backup::prepare_settings(&config, &contents.files);

        // From now on it is this device that keeps the copy.
        if vault::write_file(&key_file(), key.bytes()) {
            self.copies.key = Some(key);
            self.copies.note = Note { safe: true, ..Default::default() };
            self.copy_note();
            self.copy_watch();
            self.copy_send(true, true);
        }
        self.copies.found = None;
        self.render();
        let mut said = format!("Tu Koda está de vuelta: {} y {}", count(counts.playlists, "lista", "listas"), count(counts.listens, "escucha", "escuchas"));
        if settings {
            said.push_str(". Los ajustes vuelven al abrir Koda otra vez");
        }
        if !friends {
            said.push_str(". Aquí ya tenías otros amigos y se quedan los de aquí");
        }
        self.notify(said);
    }

    /// Whether what the camera read was a key, and then it is looked for. Only while bringing a
    /// copy back: with someone else's key this Koda would keep its copy where they can read it.
    pub(crate) fn copy_scanned(&mut self, text: &str) -> bool {
        let ours = text.trim().starts_with(CODE);
        if ours && self.view == View::Settings && self.ui().is_some_and(|ui| ui.get_settings_tab() == 10 && ui.global::<Safe>().get_bringing()) {
            self.copy_find(text);
        } else if ours {
            self.notify("Eso es la clave de una copia. Para usarla: Ajustes › Perfil y cuentas › Recuperar mi Koda".into());
        }
        ours
    }
}
