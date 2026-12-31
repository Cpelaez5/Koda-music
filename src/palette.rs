//! Ctrl+K: one field that finds a song, album, artist, list, page or action from anywhere.

use super::*;

const ROWS: usize = 9;

#[derive(Clone)]
pub(crate) enum Do {
    Go(View),
    Settings(i32),
    Play(Track),
    Surprise,
    Recognize,
    Shuffle,
    Repeat,
    BigPicture,
    MiniPlayer,
    Sleep(i32),
    Clear,
    /// The text, in YouTube Music.
    Search(String),
}

/// How well `text` answers `needle` (both already plain): 0 is not at all.
pub(crate) fn score(text: &str, needle: &str) -> u32 {
    if needle.is_empty() {
        return 0;
    }
    if text == needle {
        return 100;
    }
    if text.starts_with(needle) {
        return 80;
    }
    if text.split(|c: char| !c.is_alphanumeric()).any(|word| word.starts_with(needle)) {
        return 60;
    }
    if needle.len() >= 3 && text.contains(needle) {
        return 40;
    }
    // "tame dracula": every word somewhere.
    let mut words = needle.split_whitespace();
    if needle.contains(' ') && words.all(|w| text.contains(w)) { 50 } else { 0 }
}

/// Without accents or capitals: people type quickly here.
pub(crate) fn plain(text: &str) -> String {
    text.to_lowercase()
        .chars()
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            c => c,
        })
        .collect()
}

/// Everything that is not music: name, other words it answers to, what it does.
fn commands() -> Vec<(&'static str, &'static str, Do)> {
    let mut list = vec![
        ("Sorpréndeme", "aleatorio musica mix", Do::Surprise),
        ("¿Qué está sonando?", "shazam reconocer identificar cancion microfono escuchar", Do::Recognize),
        ("Inicio", "", Do::Go(View::Home)),
        ("Canciones", "biblioteca", Do::Go(View::Songs)),
        ("Álbumes", "biblioteca discos", Do::Go(View::Albums)),
        ("Artistas", "biblioteca", Do::Go(View::Artists)),
        ("Géneros", "biblioteca", Do::Go(View::Genres)),
        ("Carpetas", "biblioteca", Do::Go(View::Folders)),
        ("Tus listas", "playlists", Do::Go(View::Playlists)),
        ("Estadísticas", "resumen historial", Do::Go(View::Stats)),
        ("Activar o quitar aleatorio", "shuffle mezclar", Do::Shuffle),
        ("Cambiar repetición", "repeat bucle", Do::Repeat),
        ("Pantalla completa", "visualizador big picture", Do::BigPicture),
        ("Mini reproductor", "pequeno", Do::MiniPlayer),
        ("Vaciar la cola", "limpiar", Do::Clear),
        ("Apagar en 30 minutos", "temporizador dormir sleep", Do::Sleep(2)),
        ("Apagar al terminar la canción", "temporizador dormir sleep", Do::Sleep(6)),
        ("Apagar al terminar la lista", "temporizador dormir sleep cola", Do::Sleep(7)),
        ("Quitar el temporizador", "dormir sleep", Do::Sleep(0)),
    ];
    for (name, words, tab) in [
        ("Ajustes", "configuracion opciones copia de seguridad", 0),
        ("Ajustes: Perfil y cuentas", "google youtube sesion", 10),
        ("Ajustes: Sonido", "audio salida dispositivo dac bit-perfect opus", 9),
        ("Ajustes: Apariencia", "color tema", 1),
        ("Ajustes: Pantalla completa", "visualizador espectro", 5),
        ("Ajustes: Tu música", "biblioteca carpetas", 4),
        ("Ajustes: Descargas y espacio", "almacenamiento cache descargas espacio", 3),
        ("Ajustes: Control remoto", "telefono conectar", 8),
        ("Ajustes: Isla dinámica", "", 2),
        ("Ajustes: Avisos", "notificaciones silencio", 11),
        ("Ajustes: Asistente", "voz microfono", 6),
        ("Ajustes: Actualizaciones", "version", 7),
    ] {
        list.push((name, words, Do::Settings(tab)));
    }
    list
}

impl App {
    pub(crate) fn palette_search(&mut self, text: &str) {
        let needle = plain(text.trim());
        // (score, kind order, title, detail, action)
        let mut found: Vec<(u32, u8, String, String, Do)> = Vec::new();
        for (i, (name, words, action)) in commands().into_iter().enumerate() {
            let points = if needle.is_empty() { if i < 8 { 100 - i as u32 } else { 0 } } else { score(&plain(name), &needle).max(score(words, &needle) / 2) };
            if points > 0 {
                let kind = if matches!(action, Do::Go(_) | Do::Settings(_)) { "Página" } else { "Acción" };
                found.push((points, 1, name.into(), kind.into(), action));
            }
        }
        if !needle.is_empty() {
            for list in &self.playlists {
                let points = score(&plain(&list.name), &needle);
                if points > 0 {
                    found.push((points, 0, list.name.clone(), format!("Lista · {}", count(list.items.len(), "canción", "canciones")), Do::Go(View::Playlist(list.id))));
                }
            }
            for (kind, items) in &self.smart_lists {
                let points = score(&plain(kind.name()), &needle);
                if points > 0 {
                    found.push((points, 0, kind.name().into(), format!("Lista automática · {}", count(items.len(), "canción", "canciones")), Do::Go(View::Smart(*kind))));
                }
            }
            let artists: Vec<_> = self.group_list(&View::Artists).into_iter().map(|g| (g.title, "Artista", View::Artist(g.key))).collect();
            let albums: Vec<_> = self.group_list(&View::Albums).into_iter().map(|g| (g.title, "Álbum", View::Album(g.key))).collect();
            for (title, what, view) in artists.into_iter().chain(albums) {
                let points = score(&plain(&title), &needle);
                if points > 0 {
                    found.push((points, 3, title, what.into(), Do::Go(view)));
                }
            }
            for song in &self.songs {
                let title = plain(&song.title);
                let points = score(&title, &needle).max(score(&format!("{} {title}", plain(&song.artist)), &needle) * 3 / 4);
                if points > 0 {
                    found.push((points, 2, song.title.clone(), format!("Canción · {}", song.artist), Do::Play(Track::from_song(song))));
                }
            }
        }
        found.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.len().cmp(&b.2.len())));
        found.truncate(ROWS);
        if !needle.is_empty() {
            let text = text.trim().to_string();
            found.push((0, 9, format!("Buscar «{text}»"), "En YouTube Music".into(), Do::Search(text)));
        }
        let Some(ui) = self.ui() else { return };
        ui.set_palette_rows(ModelRc::new(VecModel::from(
            found.iter().map(|(_, _, title, detail, _)| PaletteRow { title: title.into(), detail: detail.into() }).collect::<Vec<_>>(),
        )));
        self.palette = found.into_iter().map(|f| f.4).collect();
    }

    pub(crate) fn palette_run(&mut self, index: usize) {
        let Some(action) = self.palette.get(index).cloned() else { return };
        let Some(ui) = self.ui() else { return };
        match action {
            Do::Go(view) => self.go(view),
            Do::Settings(tab) => {
                ui.set_settings_tab(tab);
                self.go(View::Settings);
            }
            Do::Play(track) => self.play_list(vec![track], 0, false),
            Do::Surprise => self.surprise(),
            Do::Recognize => self.recognize(self.settings.recognize_mic),
            Do::Shuffle => self.toggle_shuffle(),
            Do::Repeat => self.cycle_repeat(),
            Do::BigPicture => self.set_big_picture(true),
            Do::MiniPlayer => {
                #[cfg(feature = "desktop")]
                self.open_mini();
            }
            Do::Sleep(choice) => self.set_sleep(choice),
            Do::Clear => self.queue_clear(),
            Do::Search(text) => {
                self.go(View::YouTube);
                self.search(text);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_best_answer_comes_first() {
        let points = |text: &str, needle: &str| score(&plain(text), &plain(needle));
        assert!(points("Drácula", "dracula") > points("Drácula (Remix)", "dracula"));
        assert!(points("Drácula", "drac") > points("Conde Drácula", "drac"));
        assert!(points("Conde Drácula", "drac") > points("Hydrac", "drac"));
        assert!(points("Tame Impala Dracula", "impala dracula") > 0);
        assert_eq!(points("Dracula", "zzz"), 0);
        assert_eq!(points("Dracula", ""), 0);
        assert_eq!(points("Biblioteca", "te"), 0, "two letters in the middle of a word are noise");
    }
}
