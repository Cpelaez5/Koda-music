//! «Compartir» outside Koda: the same card that sends music to a friend also gives a link.

use super::*;
use crate::friends::Word;
use crate::share::{self, Gift};

/// The link of what the card is about, once its songs were found.
#[derive(Default)]
pub(crate) struct Outside {
    /// Which opening of the card this is for: an answer for another one is dropped.
    turn: u64,
    finding: bool,
    link: Option<(String, String)>,
    /// Its cover, when it had none of its own.
    art: Option<String>,
    title: (String, String),
}

impl App {
    /// The card opened with something new.
    pub(crate) fn share_new(&mut self) {
        self.outside = Outside { turn: self.outside.turn + 1, ..Outside::default() };
        self.push_outside(None);
    }

    fn push_outside(&self, code: Option<Image>) {
        let Some(ui) = self.ui() else { return };
        let pals = ui.global::<Pals>();
        pals.set_finding(self.outside.finding);
        pals.set_coded(code.is_some());
        pals.set_code(code.unwrap_or_default());
    }

    /// `how`: "share", "copy", "code" or "image".
    pub(crate) fn share_out(&mut self, how: &str) {
        if self.outside.finding {
            return;
        }
        if let Some((text, link)) = self.outside.link.clone() {
            return self.share_with(how, &text, &link);
        }
        let (name, by, songs) = match self.pals.gift.clone() {
            Some(Word::Music { target, title, .. }) => return self.share_ready(how, Gift::Page(target, title)),
            Some(Word::Song { song, .. }) => (song.title.clone(), song.artist.clone(), vec![song]),
            Some(Word::List { name, songs, .. }) => (name, String::new(), songs),
            _ => return,
        };
        let known: Vec<Option<String>> = songs.iter().map(|s| s.yt_id.clone().filter(|id| share::is_song(id))).collect();
        let missing: Vec<spotify::Song> = songs.iter().zip(&known).filter(|(_, id)| id.is_none()).map(|(s, _)| spotify::Song { title: s.title.clone(), artists: s.artist.split(", ").map(str::to_string).collect(), duration: s.duration }).collect();
        if missing.is_empty() {
            return self.share_ready(how, Gift::Songs { ids: known.into_iter().flatten().collect(), name, by });
        }
        // Files of this device: others can only hear them where they are online.
        self.outside.finding = true;
        self.push_outside(None);
        let (turn, how) = (self.outside.turn, how.to_string());
        online::match_songs(missing, move |result| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    if app.outside.turn != turn {
                        return;
                    }
                    app.outside.finding = false;
                    app.push_outside(None);
                    let found = match result {
                        Ok(found) => found,
                        Err(_) => return app.notify("No se pudo buscar en YouTube Music. Revisa tu conexión".into()),
                    };
                    app.outside.art = found.iter().flatten().find_map(|t| t.thumbnail.clone());
                    let mut found = found.into_iter();
                    let all = known.len();
                    let ids: Vec<String> = known.into_iter().filter_map(|id| id.or_else(|| found.next().flatten().map(|t| t.id))).collect();
                    match all - ids.len() {
                        0 => {}
                        _ if ids.is_empty() => return app.notify(format!("«{name}» no está en YouTube Music, así que no se puede compartir fuera")),
                        1 => app.notify("1 canción no está en YouTube Music y no irá en el enlace".into()),
                        left => app.notify(format!("{left} canciones no están en YouTube Music y no irán en el enlace")),
                    }
                    app.share_ready(&how, Gift::Songs { ids, name, by });
                })
            });
        });
    }

    fn share_ready(&mut self, how: &str, gift: Gift) {
        let Some(mut link) = gift.link() else { return self.notify("Esto no se puede compartir fuera de Koda".into()) };
        // An album or an artist is not a song: its cover goes by its own name, unless it makes the code hard to read.
        if let (Gift::Page(..), Some(Word::Music { image: Some(url), .. })) = (&gift, &self.pals.gift) {
            let art = share::dress_picture(url);
            if link.len() + art.len() <= share::MAX_QR {
                link.push_str(&art);
            }
        }
        let what = match &gift {
            Gift::Songs { name, by, .. } if !by.is_empty() => format!("«{name}», de {by}"),
            Gift::Songs { name, .. } | Gift::Page(_, name) => format!("«{name}»"),
        };
        self.outside.title = match &gift {
            Gift::Songs { ids, name, by } if by.is_empty() => (name.clone(), format!("{} canciones", ids.len())),
            Gift::Songs { name, by, .. } => (name.clone(), by.clone()),
            Gift::Page(target, name) => (name.clone(), match target { Target::Album(_) => "Álbum", Target::Artist(_) => "Artista", _ => "Lista" }.into()),
        };
        let text = format!("Escucha {what}: {link}");
        self.outside.link = Some((text.clone(), link.clone()));
        self.share_with(how, &text, &link);
    }

    fn share_with(&mut self, how: &str, text: &str, link: &str) {
        match how {
            "code" if link.len() > share::MAX_QR => self.notify("La lista es muy larga para un código. Compártela con el enlace".into()),
            "code" => self.push_outside(jam_ui::qr(link)),
            "image" => self.share_picture(text, link),
            "copy" => {
                self.give_close();
                let done = self.copy_text(link);
                self.notify(if done { "Enlace copiado" } else { "No se pudo copiar el enlace" }.into());
            }
            _ => {
                self.give_close();
                self.share_link("Compartir desde Koda", text, link);
            }
        }
    }

    /// For a status: on Android it goes to the app the user picks, on the PC to their pictures.
    fn share_picture(&mut self, text: &str, link: &str) {
        let own = match &self.pals.gift {
            Some(Word::Song { song, .. }) => song.thumbnail.clone(),
            Some(Word::Music { image, .. }) => image.clone(),
            Some(Word::List { songs, .. }) => songs.iter().find_map(|s| s.thumbnail.clone()),
            _ => None,
        };
        let art = own.or_else(|| self.outside.art.clone()).map(ArtSource::Url);
        let ((title, by), text, link) = (self.outside.title.clone(), text.to_string(), link.to_string());
        self.give_close();
        std::thread::spawn(move || {
            let (cover, backdrop) = recap_ui::cover_inside(art.as_ref());
            let done = recap_ui::paint(&share::picture(&title, &by, &link, cover.as_deref(), backdrop.as_deref())).and_then(|png| hand_over(png, &title, &text));
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match done {
                    Ok(Some(place)) => app.notify(format!("Imagen guardada en {place}")),
                    Ok(None) => {}
                    Err(error) => app.notify(format!("No se pudo crear la imagen: {error}")),
                })
            });
        });
    }

    /// Someone's link, from the browser, a code or the search box: it opens as a page, nothing sounds yet.
    pub(crate) fn share_opened(&mut self, text: &str) -> bool {
        if !share::has_link(text) {
            return false;
        }
        match share::parse(text).map(Gift::target) {
            Some(Target::Artist(id)) => self.go(View::OnlineArtist(id)),
            Some(target) => self.go(View::OnlineList(target)),
            None => self.notify("Este enlace no está completo. Pide que te lo manden otra vez".into()),
        }
        true
    }
}

#[cfg(target_os = "android")]
fn hand_over(png: Vec<u8>, _title: &str, text: &str) -> Result<Option<String>, String> {
    // Always the same file: the app that takes it reads it while its screen is open.
    let dir = paths::cache().join("compartir");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join("koda.png");
    std::fs::write(&file, png).map_err(|e| e.to_string())?;
    android::share_picture(&file, text).map(|_| None)
}

#[cfg(not(target_os = "android"))]
fn hand_over(png: Vec<u8>, title: &str, _text: &str) -> Result<Option<String>, String> {
    recap_ui::save_picture(png, &file_name(title)).map(Some)
}

/// A name any disk takes.
#[cfg_attr(target_os = "android", allow(dead_code))]
fn file_name(title: &str) -> String {
    let clean: String = title.chars().map(|c| if c.is_control() || r#"<>:"/\|?*"#.contains(c) { ' ' } else { c }).take(60).collect();
    format!("Koda {}.png", clean.split_whitespace().collect::<Vec<_>>().join(" "))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_title_never_leaves_the_folder() {
        assert_eq!(super::file_name("../../a\\b: c?"), "Koda .. .. a b c.png");
        assert_eq!(super::file_name("AC/DC"), "Koda AC DC.png");
    }
}
