//! «Radios» in the app: the ones this person made and those they were invited to. Tuning in is
//! entering a room that is a radio (`station.rs`), so everything else is in `jam_ui.rs`.

use super::*;
use relay::{Invite, Relay};
use station::Station;

const MOST: usize = 40;

/// The code opens the radio, so all of this is kept sealed.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Radio {
    pub code: String,
    pub name: String,
    pub mine: bool,
    /// Mine: the list it plays, and what it had the last time, in case the list is gone.
    pub list: u64,
    pub pool: Vec<connect::RemoteTrackSpec>,
    /// Mine: who else decides.
    pub mods: Vec<String>,
    /// Someone else's: its first cover, to recognise it.
    pub cover: Option<String>,
}

fn file() -> PathBuf {
    paths::config().join("radios.key")
}

impl App {
    pub(crate) fn radios_load(&mut self) {
        self.radios = vault::read_file(&file()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    }

    fn radios_keep(&self) {
        if let Ok(json) = serde_json::to_vec(&self.radios) {
            vault::write_file(&file(), &json);
        }
    }

    fn radios_changed(&mut self) {
        self.radios_keep();
        if self.view == View::Playlists {
            self.render();
        }
    }

    /// Songs for a radio from a list of the user's.
    fn radio_pool(&self, list: u64) -> Option<(String, Vec<connect::RemoteTrackSpec>)> {
        let name = self.playlists.iter().find(|p| p.id == list)?.name.clone();
        let songs = self.tracks_of(&View::Playlist(list)).iter().map(|t| self.track_to_remote_spec(t)).collect();
        Some((name, station::pool(songs)))
    }

    /// «Crear una radio», in the menu of a list. A list has one: asking again tunes in to it.
    pub(crate) fn radio_make(&mut self, list: u64) {
        if let Some(code) = self.radios.iter().find(|r| r.mine && r.list == list).map(|r| r.code.clone()) {
            return self.radio_tune(&code);
        }
        let Some((name, pool)) = self.radio_pool(list) else { return };
        if pool.len() < station::MIN_POOL {
            return self.notify(format!("Una radio necesita al menos {} canciones. «{name}» tiene {}", station::MIN_POOL, pool.len()));
        }
        if self.radios.len() >= MOST {
            return self.notify("Tienes demasiadas radios. Quita alguna para crear otra".into());
        }
        let code = match Invite::new() {
            Ok(invite) => invite.code(),
            Err(error) => return self.notify(error),
        };
        self.radios.insert(0, Radio { code: code.clone(), name, mine: true, list, pool, ..Radio::default() });
        self.radios_changed();
        self.radio_tune(&code);
    }

    pub(crate) fn radio_tune(&mut self, code: &str) {
        let Some(invite) = Invite::parse(code) else { return };
        if self.jam_code().as_deref().and_then(Invite::parse).as_ref() != Some(&invite) {
            // A list that changed since, changes the radio.
            let fresh = self.radios.iter().find(|r| r.mine && r.code == code).and_then(|r| self.radio_pool(r.list));
            if let Some(radio) = self.radios.iter_mut().find(|r| r.code == code) {
                if let Some((name, pool)) = fresh.filter(|(_, pool)| pool.len() >= station::MIN_POOL) {
                    (radio.name, radio.pool) = (name, pool);
                }
                let mine = radio.mine.then(|| Station { name: radio.name.clone(), pool: radio.pool.clone(), mods: radio.mods.clone(), ..Station::default() });
                self.radios_keep();
                self.jam_enter_radio(invite, mine);
            } else {
                self.jam_enter_radio(invite, None);
            }
        }
        if let Some(ui) = self.ui() {
            ui.set_effects_open(false);
            ui.set_queue_compact(false);
            ui.set_queue_open(true);
        }
    }

    /// What was learnt of the radio that sounds. Someone else's stays in «Radios», to come back.
    pub(crate) fn radio_heard(&mut self, code: &str, name: &str, cover: Option<String>) {
        let full = self.radios.len() >= MOST;
        match self.radios.iter_mut().find(|r| r.code == code) {
            Some(radio) if radio.mine || (radio.name == name && (radio.cover.is_some() || cover.is_none())) => return,
            Some(radio) => (radio.name, radio.cover) = (name.into(), cover),
            None if full => return,
            None => self.radios.insert(0, Radio { code: code.into(), name: name.into(), cover, ..Radio::default() }),
        }
        self.radios_changed();
    }

    /// The shelf says which one sounds.
    pub(crate) fn radio_sounds(&mut self, code: &str) {
        if self.view == View::Playlists && self.radio_shown != code {
            self.push_shelf();
        }
        self.radio_shown = code.into();
    }

    pub(crate) fn radio_mods(&mut self, code: &str, mods: Vec<String>) {
        if let Some(radio) = self.radios.iter_mut().find(|r| r.mine && r.code == code) {
            radio.mods = mods;
            self.radios_keep();
        }
    }

    pub(crate) fn radio_gone(&mut self, code: &str) {
        self.radios.retain(|r| r.code != code);
        self.radios_changed();
    }

    /// The menu of a radio in «Radios».
    pub(crate) fn radio_action(&mut self, index: usize, action: &str) {
        let Some(code) = self.shelf_radios.get(index).cloned() else { return };
        let Some((name, mine)) = self.radios.iter().find(|r| r.code == code).map(|r| (r.name.clone(), r.mine)) else { return };
        if action == "remove" && mine && !self.radio_sure(&name) {
            return;
        }
        match action {
            "open" | "play" => self.radio_tune(&code),
            "copy" => {
                let link = self.radio_link(&code);
                self.copy_link(&link);
            }
            "share" => {
                let link = self.radio_link(&code);
                self.share_link("Radio de Koda", &format!("Escucha mi radio «{name}» en Koda: {link}"), &link);
            }
            "remove" if self.jam_code().as_deref().and_then(Invite::parse) == Invite::parse(&code) && self.jam.is_some() => {
                if mine { self.jam_close() } else { self.jam_leave() }
                if !mine {
                    self.radio_gone(&code);
                }
            }
            "remove" if mine => self.radio_close(code, name),
            "remove" => {
                self.radio_gone(&code);
                self.notify(format!("«{name}» quitada de tus radios"));
            }
            _ => {}
        }
    }

    /// Closing is for everyone and for good: it is asked for twice.
    pub(crate) fn radio_sure(&mut self, name: &str) -> bool {
        let sure = self.radio_asked.take().is_some_and(|(asked, at)| asked == name && at.elapsed() < Duration::from_secs(8));
        if !sure {
            self.radio_asked = Some((name.into(), std::time::Instant::now()));
            self.notify(format!("«{name}» se cerrará para todos y su enlace dejará de servir. Púlsalo otra vez para confirmar"));
        }
        sure
    }

    /// Ends one's own radio without listening to it: goes in, closes it for everyone and leaves.
    fn radio_close(&mut self, code: String, name: String) {
        let (Some(invite), Some(key)) = (Invite::parse(&code), jam_ui::device()) else { return };
        let relay = Relay::enter(jam_ui::server(), &invite, &key, move |event| {
            let (code, name) = (code.clone(), name.clone());
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match event {
                    relay::Event::Here { .. } => {
                        if let Some(relay) = &app.radio_closing {
                            relay.end();
                        }
                    }
                    relay::Event::Lost => {
                        if app.radio_closing.take().is_some() {
                            app.notify(format!("Sin conexión: «{name}» sigue abierta"));
                        }
                    }
                    relay::Event::Out(_) => {
                        app.radio_closing = None;
                        app.radio_gone(&code);
                        app.notify(format!("Radio «{name}» cerrada"));
                    }
                    _ => {}
                })
            });
        });
        self.radio_closing = Some(relay);
    }

    /// The radios, as cards of the shelf in «Listas».
    pub(crate) fn radio_cards(&mut self) -> Vec<Card> {
        let needle = self.search.to_lowercase();
        let on = self.jam_code().as_deref().and_then(Invite::parse);
        let radios: Vec<Radio> = self.radios.iter().filter(|r| r.name.to_lowercase().contains(&needle)).cloned().collect();
        let mut cards = Vec::with_capacity(radios.len());
        for radio in radios {
            // One's own looks like its list.
            let first = radio.pool.first().and_then(|s| self.resolve_remote_spec(s.clone())).map(|t| (t.art_key, t.art));
            let (key, art) = match first.or_else(|| radio.cover.clone().map(|url| (format!("radio:{url}"), ArtSource::Url(url)))) {
                Some((key, source)) => (Some(key.clone()), self.art_for(&key, &source)),
                None => (None, None),
            };
            let sounds = on.is_some() && on == Invite::parse(&radio.code);
            cards.push(Card {
                title: radio.name.into(),
                subtitle: if sounds { "Sonando ahora" } else if radio.mine { "Tu radio" } else { "Radio" }.into(),
                has_cover: art.is_some(),
                cover: art.unwrap_or_default(),
                round: false,
                kind: "radio".into(),
                on: radio.mine,
            });
            self.shelf_art.push(key);
            self.shelf_radios.push(radio.code);
        }
        cards
    }
}
