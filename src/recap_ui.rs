//! «Tu año en Koda» on screen: turns a `Recap` into the scenes of ui/recap.slint, plays the song
//! each one talks about, and gives back what was playing when it closes.

use std::rc::Rc;

use slint::{Image, Model, ModelRc, SharedString, VecModel};

use super::*;
use crate::recap::{self, Period, Recap};

/// One scene, ready to paint.
#[derive(Clone, Default)]
struct Scene {
    kind: &'static str,
    /// Seconds on screen; 0 waits for the user.
    lasts: f32,
    lead: String,
    figure: String,
    line: String,
    /// The song that sounds and whose cover colours the scene.
    sound: Option<Track>,
    /// Songs shown, each with a note ("23 veces").
    songs: Vec<(Track, String)>,
    /// Options without a song (true or false).
    options: Vec<&'static str>,
    answer: i32,
}

pub(crate) struct Show {
    recap: Recap,
    scenes: Vec<Scene>,
    at: usize,
    lap: usize,
    picked: i32,
    songs: Rc<VecModel<RecapSong>>,
    song_keys: Vec<String>,
    bars: Rc<VecModel<RecapBar>>,
    /// The engine's id for the fragment that sounds.
    sound: Option<TrackId>,
    /// Which song that is: a scene with the same one lets it go on.
    heard: Option<Source>,
    /// What was on before: queue index, second, and whether it was playing.
    before: Option<(usize, f64, bool)>,
    period: Period,
}

fn times(n: u32) -> String {
    count(n as usize, "vez", "veces")
}

fn scenes(recap: &Recap, track: &dyn Fn(&recap::Song) -> Track) -> Vec<Scene> {
    let mut out = Vec::new();
    let since = recap.since.as_deref().map(|s| format!(", {s}")).unwrap_or_default();
    if let Some((song, when)) = &recap.opening {
        out.push(Scene {
            kind: "song",
            lasts: 7.0,
            lead: format!("El {when}, lo primero que sonó fue"),
            figure: song.title.clone(),
            line: format!("de {}", song.artist),
            sound: Some(track(song)),
            ..Default::default()
        });
    }
    let top = recap.top.first();
    let hours = (recap.secs / 60.0 / 60.0).round();
    out.push(Scene {
        kind: "time",
        lasts: 7.0,
        lead: "Pasaste escuchando música".into(),
        figure: if hours >= 2.0 { format!("{hours:.0} horas") } else { stats::duration(recap.secs) },
        line: format!(
            "Fueron {} de {} en {}{since}.",
            count(recap.plays as usize, "reproducción", "reproducciones"),
            count(recap.songs, "canción distinta", "canciones distintas"),
            count(recap.active_days, "día", "días"),
        ),
        sound: recap.top.get(1).or(top).map(track),
        ..Default::default()
    });
    if let Some((songs, answer)) = &recap.quiz {
        out.push(Scene {
            kind: "quiz",
            figure: "¿Cuál escuchaste más?".into(),
            lead: "Toca cada fragmento para oírlo y elige.".into(),
            line: songs.get(*answer).map(|s| format!("«{}» sonó {}.", s.title, times(s.plays))).unwrap_or_default(),
            songs: songs.iter().map(|s| (track(s), times(s.plays))).collect(),
            answer: *answer as i32,
            ..Default::default()
        });
    }
    if recap.top.len() >= 3 {
        out.push(Scene {
            kind: "podium",
            lasts: 9.0,
            figure: "Lo que más sonó".into(),
            sound: top.map(track),
            songs: recap.top.iter().take(5).map(|s| (track(s), times(s.plays))).collect(),
            ..Default::default()
        });
    }
    if recap.race.len() >= 3 && recap.artists.len() >= 3 {
        out.push(Scene {
            kind: "race",
            lasts: recap.race.len() as f32 * 0.8 + 4.0,
            figure: format!("{} llegó en primer lugar", recap.artists[0].0),
            sound: recap.top.iter().find(|s| s.artist.contains(&recap.artists[0].0)).or(top).map(track),
            ..Default::default()
        });
    }
    let busiest = recap.clock.iter().enumerate().max_by(|a, b| a.1.total_cmp(b.1)).map(|(h, _)| h).unwrap_or(0);
    let parts = ["Madrugada", "Mañana", "Tarde", "Noche"];
    out.push(Scene {
        kind: "clock",
        lasts: 9.0,
        figure: format!("Tu hora fue {}", hour(busiest)),
        sound: recap.dayparts[busiest / 6].as_ref().or(top).map(track),
        songs: recap.dayparts.iter().zip(parts).filter_map(|(s, part)| s.as_ref().map(|s| (track(s), part.to_string()))).collect(),
        ..Default::default()
    });
    for fact in recap.facts.iter().take(2) {
        out.push(Scene {
            kind: "facts",
            figure: fact.text.clone(),
            lead: "¿Verdadero o falso?".into(),
            line: fact.answer.clone(),
            options: vec!["Verdadero", "Falso"],
            answer: if fact.truth { 0 } else { 1 },
            sound: recap.top.get(2).or(top).map(track),
            ..Default::default()
        });
    }
    out.push(Scene {
        kind: "persona",
        lasts: 9.0,
        lead: "Tu forma de escuchar".into(),
        figure: recap.persona.name.into(),
        line: recap.persona.line.into(),
        sound: top.map(track),
        ..Default::default()
    });
    if let Some((song, day)) = &recap.gem {
        out.push(Scene {
            kind: "song",
            lasts: 8.0,
            lead: "¿Te acuerdas de esta?".into(),
            figure: song.title.clone(),
            line: format!("{}. Sonó {} y la dejaste el {}.", song.artist, times(song.plays), recap::date(*day)),
            sound: Some(track(song)),
            ..Default::default()
        });
    }
    out.push(Scene {
        kind: "end",
        figure: format!("Así sonó tu {}", recap.label),
        line: "Guarda una lista con lo mejor, o una imagen para compartir.".into(),
        sound: top.map(track),
        songs: recap.top.iter().take(5).map(|s| (track(s), String::new())).collect(),
        ..Default::default()
    });
    out
}

/// "a las 3 de la tarde".
fn hour(h: usize) -> String {
    match h {
        0 => "la medianoche".into(),
        12 => "el mediodía".into(),
        1 => "la 1 de la madrugada".into(),
        13 => "la 1 de la tarde".into(),
        2..=5 => format!("las {h} de la madrugada"),
        6..=11 => format!("las {h} de la mañana"),
        14..=19 => format!("las {} de la tarde", h - 12),
        _ => format!("las {} de la noche", h - 12),
    }
}

impl App {
    /// Which periods can be told (the buttons on Estadísticas and Inicio). Off the UI thread.
    pub(crate) fn refresh_recap_periods(&mut self) {
        if !self.settings.stats {
            self.recap_periods.clear();
            return self.push_recap_periods();
        }
        let offset = self.utc_offset;
        std::thread::spawn(move || {
            let periods = recap::periods(&stats::load(), stats::now(), offset);
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    app.recap_periods = periods;
                    app.push_recap_periods();
                })
            });
        });
    }

    fn push_recap_periods(&self) {
        if let Some(ui) = self.ui() {
            ui.set_recap_periods(strings(self.recap_periods.iter().map(|p| p.label.clone())));
            // The year is told when it ends: Inicio offers it in December and January.
            let (_, month, _) = recap::civil((stats::now() as i64 + self.utc_offset).div_euclid(86_400));
            let year = self.recap_periods.iter().position(|p| p.label.len() == 4).filter(|_| matches!(month, 12 | 1));
            ui.set_home_recap(year.map_or(-1, |i| i as i32));
        }
    }

    pub(crate) fn open_recap(&mut self, which: usize) {
        if self.jam_says_no("Tu resumen") {
            return;
        }
        let Some(period) = self.recap_periods.get(which).cloned() else { return };
        let offset = self.utc_offset;
        std::thread::spawn(move || {
            let told = recap::tell(&stats::load(), &period, stats::now(), offset, index::split_artists);
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match told {
                    Some(told) => app.start_recap(told, period),
                    None => app.notify("Aún hay pocas escuchas para contar ese período".into()),
                })
            });
        });
    }

    fn start_recap(&mut self, recap: Recap, period: Period) {
        let Some(ui) = self.ui() else { return };
        let library = self.library_map();
        let prefer_opus = self.settings.prefer_opus;
        let scenes = scenes(&recap, &|song| Track::from_item(&song.item, prefer_opus, &library));
        drop(library);
        let songs = Rc::new(VecModel::<RecapSong>::default());
        let bars = Rc::new(VecModel::<RecapBar>::default());
        ui.set_recap_songs(ModelRc::from(songs.clone()));
        ui.set_recap_bars(ModelRc::from(bars.clone()));
        ui.set_recap_label(recap.label.as_str().into());
        ui.set_recap_scenes(scenes.len() as i32);
        ui.set_recap_laps(strings(recap.race.iter().map(|l| l.label.clone())));
        let most = recap.clock.iter().copied().fold(1.0, f64::max);
        ui.set_recap_hours(ModelRc::new(VecModel::from_iter(recap.clock.iter().map(|s| (s / most) as f32))));
        let t = &recap.traits;
        let scale = |low: &str, high: &str, value: f32| RecapTrait { low: low.into(), high: high.into(), value: value.clamp(0.0, 1.0) };
        ui.set_recap_traits(ModelRc::new(VecModel::from(vec![
            scale("Lo de siempre", "Siempre algo nuevo", t.explorer),
            scale("Pocos artistas", "Muchos artistas", t.variety),
            scale("De día", "De noche", t.night),
            scale("A ratos", "Todos los días", t.steady),
        ])));
        let before = self.index.map(|i| (i, self.position, self.playing));
        self.end_listen(false);
        self.recap = Some(Show {
            recap,
            scenes,
            at: 0,
            lap: 0,
            picked: -1,
            songs,
            song_keys: Vec::new(),
            bars,
            sound: None,
            heard: None,
            before,
            period,
        });
        self.show_scene(0);
        ui.set_recap_open(true);
    }

    fn show_scene(&mut self, at: usize) {
        let Some(ui) = self.ui() else { return };
        let Some(show) = self.recap.as_mut() else { return };
        let Some(scene) = show.scenes.get(at).cloned() else { return };
        show.at = at;
        show.lap = 0;
        show.picked = -1;
        show.song_keys = scene.songs.iter().map(|(t, _)| t.art_key.clone()).collect();
        let songs = show.songs.clone();
        let mut rows = Vec::new();
        for (track, note) in &scene.songs {
            let art = self.art_for(&track.art_key, &track.art);
            rows.push(RecapSong {
                title: track.title.as_str().into(),
                artist: track.artist.as_str().into(),
                note: note.as_str().into(),
                has_cover: art.is_some(),
                cover: art.unwrap_or_default(),
            });
        }
        rows.extend(scene.options.iter().map(|o| RecapSong { title: (*o).into(), ..Default::default() }));
        songs.set_vec(rows);
        ui.set_recap_picked(-1);
        ui.set_recap_answer(scene.answer);
        ui.set_recap_lead(scene.lead.into());
        ui.set_recap_figure(scene.figure.into());
        ui.set_recap_line(scene.line.into());
        ui.set_recap_lasts((scene.lasts * 1000.0) as i64);
        ui.set_recap_kind(scene.kind.into());
        ui.set_recap_scene(at as i32);
        if scene.kind == "race" {
            self.recap_lap(0);
        }
        match scene.sound {
            Some(track) => self.recap_sound(track),
            // The quiz starts silent: the user plays the fragments.
            None => self.recap_change(None),
        }
    }

    /// Plays a stretch from the heart of a song, and colours the scene with its cover.
    fn recap_sound(&mut self, track: Track) {
        let (key, art) = (track.art_key.clone(), track.art.clone());
        self.recap_change(Some(track));
        std::thread::spawn(move || {
            let large = art::load_large(&art);
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    let current = app.recap.as_ref().and_then(|s| s.scenes.get(s.at)).and_then(|s| s.sound.as_ref()).map(|t| t.art_key.clone());
                    // (The quiz has no cover of its own: it would give the answer away.)
                    if current.as_deref() != Some(key.as_str()) {
                        return;
                    }
                    let Some(ui) = app.ui() else { return };
                    ui.set_recap_has_cover(large.is_some());
                    if let Some(large) = large {
                        let (r, g, b) = art::readable(art::vibrant_color(large.cover.as_bytes()).unwrap_or((200, 200, 208)));
                        ui.set_recap_tint(slint::Color::from_rgb_u8(r, g, b));
                        ui.set_recap_cover(Image::from_rgba8(large.cover));
                        ui.set_recap_backdrop(Image::from_rgba8(large.backdrop));
                        ui.set_recap_has_backdrop(true);
                    }
                })
            });
        });
    }

    /// From one song to another without a cut: what sounds fades away, then the next one rises.
    /// The same song simply goes on. `None` is silence.
    fn recap_change(&mut self, track: Option<Track>) {
        if self.connect_remote_active {
            return;
        }
        let Some(show) = self.recap.as_mut() else { return };
        let next = track.as_ref().map(|t| t.source.clone());
        let same = next.is_some() && next == show.heard;
        if ui_debug() {
            eprintln!("recap scene {}: {}", show.at, if same { "same song, goes on" } else if next.is_some() { "another song" } else { "silence" });
        }
        if same {
            return;
        }
        // Whatever the engine says of the song that is leaving is not news.
        show.sound = show.sound.or(Some(0));
        show.heard = next;
        self.recap_after_fade(move |app| {
            if app.recap.is_none() {
                return;
            }
            let Some(track) = track else { return app.engine.send(Command::Pause) };
            app.next_id += 1;
            let id = app.next_id;
            if let Some(show) = app.recap.as_mut() {
                show.sound = Some(id);
            }
            app.engine.send(Command::ClearPreload);
            app.engine.send(Command::Load { id, source: track.source, autoplay: true, start_at: track.duration * 0.33 });
            app.recap_rise(id);
        });
    }

    /// Fades out what sounds (if anything does) and then does `then`. The latest call wins.
    fn recap_after_fade(&mut self, then: impl FnOnce(&mut App) + 'static) {
        let wait = if self.playing || self.duck_level > 0.05 { 260 } else { 0 };
        self.rising = None;
        self.fade_music(0.0, wait.max(1));
        let mut then = Some(then);
        self.recap_timer.start(TimerMode::SingleShot, Duration::from_millis(wait + 40), move || {
            if let Some(then) = then.take() {
                with_app(|app| then(app));
            }
        });
    }

    /// The song `id` comes up from silence once it starts; if it takes too long, or fails, the
    /// volume goes back anyway.
    fn recap_rise(&mut self, id: TrackId) {
        self.rising = Some(id);
        self.recap_timer.start(TimerMode::SingleShot, Duration::from_secs(5), || with_app(|app| app.recap_risen(None)));
    }

    /// `started`: the song that began, or `None` to bring the volume back regardless.
    pub(crate) fn recap_risen(&mut self, started: Option<TrackId>) {
        if self.rising.is_some() && (started.is_none() || started == self.rising) {
            self.rising = None;
            self.recap_timer.stop();
            self.fade_music(1.0, 700);
        }
    }

    pub(crate) fn recap_step(&mut self, by: i32) {
        let Some(show) = &self.recap else { return };
        let to = show.at as i32 + by;
        if to >= 0 && (to as usize) < show.scenes.len() {
            self.show_scene(to as usize);
        }
    }

    pub(crate) fn recap_lap(&mut self, lap: usize) {
        let Some(ui) = self.ui() else { return };
        let Some(show) = self.recap.as_mut() else { return };
        let Some(now) = show.recap.race.get(lap) else { return };
        show.lap = lap;
        ui.set_recap_lap(lap as i32);
        let most = now.minutes.iter().copied().fold(1.0, f32::max);
        let mut order: Vec<usize> = (0..now.minutes.len()).collect();
        order.sort_by(|&a, &b| now.minutes[b].total_cmp(&now.minutes[a]));
        for (i, (name, _)) in show.recap.artists.iter().take(5).enumerate() {
            let minutes = now.minutes.get(i).copied().unwrap_or(0.0);
            let bar = RecapBar {
                name: name.as_str().into(),
                share: minutes / most,
                time: if minutes < 1.0 { SharedString::new() } else { stats::duration(minutes as f64 * 60.0).into() },
                place: order.iter().position(|&o| o == i).unwrap_or(i) as i32,
            };
            if i < show.bars.row_count() {
                show.bars.set_row_data(i, bar);
            } else {
                show.bars.push(bar);
            }
        }
    }

    pub(crate) fn recap_pick(&mut self, i: i32) {
        let Some(ui) = self.ui() else { return };
        let Some(show) = self.recap.as_mut().filter(|s| s.picked < 0) else { return };
        show.picked = i;
        ui.set_recap_picked(i);
        let right = show.scenes[show.at].songs.get(show.scenes[show.at].answer as usize).map(|(t, _)| t.clone());
        if let Some(track) = right {
            self.recap_sound(track);
        }
    }

    /// A song of the scene: a fragment in the quiz, or the one touched on the podium.
    pub(crate) fn recap_play(&mut self, i: usize) {
        let Some(show) = &self.recap else { return };
        if let Some((track, _)) = show.scenes[show.at].songs.get(i).cloned() {
            self.recap_sound(track);
        }
    }

    pub(crate) fn close_recap(&mut self) {
        let Some(show) = self.recap.take() else { return };
        if let Some(ui) = self.ui() {
            ui.set_recap_open(false);
        }
        if show.sound.is_none() {
            return;
        }
        self.recap_left = show.sound;
        let last = self.next_id;
        self.recap_after_fade(move |app| {
            // Something else was put on meanwhile (or the recap was opened again): that one stays.
            if app.next_id != last || app.recap.is_some() {
                return app.fade_music(1.0, 300);
            }
            match show.before.and_then(|(i, at, playing)| app.queue.get(i).cloned().map(|t| (i, at, playing, t))) {
                Some((index, at, playing, track)) => {
                    let id = app.new_id(index);
                    app.engine.send(Command::Load { id, source: track.source, autoplay: playing, start_at: at });
                    if playing { app.recap_rise(id) } else { app.fade_music(1.0, 1) }
                }
                None => {
                    app.engine.send(Command::Stop);
                    app.fade_music(1.0, 1);
                }
            }
        });
    }

    /// While the recap is open the engine plays its fragments, not the queue: its news must not
    /// move the player bar, count as listening or start the next song.
    pub(crate) fn recap_takes(&mut self, event: &Event) -> bool {
        match event {
            Event::Started { id, .. } => self.recap_risen(Some(*id)),
            Event::Error { .. } => self.recap_risen(None),
            _ => {}
        }
        let Some(show) = &self.recap else {
            // Its last fragment, still fading away.
            return match event {
                Event::Started { id, .. } | Event::Position { id, .. } | Event::Finished { id } | Event::Error { id, .. } => self.recap_left == Some(*id),
                Event::Playing(_) => false,
            };
        };
        match event {
            Event::Started { id, .. } | Event::Position { id, .. } | Event::Finished { id } | Event::Error { id, .. } => Some(*id) == show.sound || show.sound.is_some(),
            Event::Playing(_) => false,
        }
    }

    /// A small cover arrived.
    pub(crate) fn recap_art(&self, key: &str, image: &Image) {
        let Some(show) = &self.recap else { return };
        for (row, song_key) in show.song_keys.iter().enumerate() {
            if song_key == key {
                if let Some(mut song) = show.songs.row_data(row) {
                    song.cover = image.clone();
                    song.has_cover = true;
                    show.songs.set_row_data(row, song);
                }
            }
        }
    }

    pub(crate) fn recap_save_list(&mut self) {
        let Some(show) = &self.recap else { return };
        let name = format!("Lo mejor de {}", show.recap.label);
        let items = recap::best(&stats::load(), &show.period, self.utc_offset, 50);
        let total = items.len();
        // Again for the same period: refresh that list instead of adding a second one.
        match self.playlists.iter().position(|p| p.name == name && p.origin.is_none() && p.shared.is_none()) {
            Some(i) => self.playlists[i].items = items,
            None => {
                let i = self.new_playlist(items);
                self.playlists[i].name = name.clone();
                self.playlists[i].renamed = true;
            }
        }
        self.save_playlists();
        self.render();
        self.notify(format!("Lista «{name}» guardada con {}", count(total, "canción", "canciones")));
    }

    pub(crate) fn recap_save_image(&mut self) {
        let Some(show) = &self.recap else { return };
        let recap = &show.recap;
        let hours = (recap.secs / 3600.0).round();
        let poster = Poster {
            label: recap.label.clone(),
            time: if hours >= 2.0 { format!("{hours:.0} horas") } else { stats::duration(recap.secs) },
            persona: recap.persona.name.into(),
            songs: recap.top.iter().take(5).map(|s| (s.title.clone(), s.artist.clone())).collect(),
            artists: recap.artists.iter().take(5).map(|a| a.0.clone()).collect(),
        };
        let art = show.scenes.last().and_then(|s| s.sound.as_ref()).map(|t| t.art.clone());
        std::thread::spawn(move || {
            let saved = poster.save(art.as_ref());
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| match saved {
                    Ok(place) => app.notify(format!("Imagen guardada en {place}")),
                    Err(err) => app.notify(format!("No se pudo guardar la imagen: {err}")),
                })
            });
        });
    }
}

/// The picture to share, 1080 × 1920.
struct Poster {
    label: String,
    time: String,
    persona: String,
    songs: Vec<(String, String)>,
    artists: Vec<String>,
}

pub(crate) fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Cut with "…" to a number of characters that fits its column.
pub(crate) fn fit(text: &str, max: usize) -> String {
    if text.chars().count() <= max {
        return escape(text);
    }
    let cut: String = text.chars().take(max - 1).collect();
    format!("{}…", escape(cut.trim_end()))
}

impl Poster {
    fn svg(&self, cover: Option<&str>, backdrop: Option<&str>) -> String {
        let mut body = String::new();
        if let Some(data) = backdrop {
            body.push_str(&format!(r#"<image href="data:image/png;base64,{data}" x="-420" y="0" width="1920" height="1920" preserveAspectRatio="xMidYMid slice" opacity="0.8"/>"#));
        }
        body.push_str(r#"<rect width="1080" height="1920" fill="url(#shade)"/>"#);
        if let Some(data) = cover {
            body.push_str(&format!(r#"<image href="data:image/png;base64,{data}" x="80" y="200" width="560" height="560" clip-path="url(#round)"/>"#));
        }
        let mut text = |x: i32, y: i32, size: i32, weight: i32, opacity: f32, content: &str| {
            let tight = if size >= 60 { -(size as f32) * 0.03 } else { 0.0 };
            body.push_str(&format!(
                r##"<text x="{x}" y="{y}" font-family="Geist" font-size="{size}" font-weight="{weight}" letter-spacing="{tight}" fill="#ececef" fill-opacity="{opacity}">{content}</text>"##
            ));
        };
        text(80, 136, 44, 600, 1.0, &fit(&format!("Mi {} en Koda", self.label), 40));
        text(80, 940, 150, 700, 1.0, &fit(&self.time, 12));
        text(80, 1010, 44, 400, 0.8, &fit(&format!("de música. {}", self.persona), 42));
        for (x, title) in [(80, "Canciones"), (600, "Artistas")] {
            text(x, 1190, 36, 600, 0.7, title);
        }
        for (i, (title, artist)) in self.songs.iter().enumerate() {
            let y = 1264 + i as i32 * 112;
            text(80, y, 38, 600, 1.0, &fit(title, 23));
            text(80, y + 42, 30, 400, 0.7, &fit(artist, 28));
        }
        for (i, artist) in self.artists.iter().enumerate() {
            text(600, 1264 + i as i32 * 112, 38, 600, 1.0, &fit(artist, 20));
        }
        format!(
            r##"<svg xmlns="http://www.w3.org/2000/svg" width="1080" height="1920"><defs><linearGradient id="shade" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#0e0e11" stop-opacity="0.45"/><stop offset="0.5" stop-color="#0e0e11" stop-opacity="0.62"/><stop offset="1" stop-color="#0e0e11" stop-opacity="0.92"/></linearGradient><clipPath id="round"><rect x="80" y="200" width="560" height="560" rx="28"/></clipPath></defs><rect width="1080" height="1920" fill="#0e0e11"/>{body}</svg>"##
        )
    }

    fn png(&self, art: Option<&ArtSource>) -> Result<Vec<u8>, String> {
        let (cover, backdrop) = cover_inside(art);
        paint(&self.svg(cover.as_deref(), backdrop.as_deref()))
    }

    /// Saves it with the user's pictures; says where.
    fn save(&self, art: Option<&ArtSource>) -> Result<String, String> {
        save_picture(self.png(art)?, &format!("Koda {}.png", self.label))
    }
}

/// The cover and its blurred backdrop, ready to go inside an SVG.
pub(crate) fn cover_inside(art: Option<&ArtSource>) -> (Option<String>, Option<String>) {
    use base64::Engine;
    let encode = |pixels: &slint::SharedPixelBuffer<slint::Rgba8Pixel>| {
        let image = image::RgbaImage::from_raw(pixels.width(), pixels.height(), pixels.as_bytes().to_vec())?;
        let mut out = std::io::Cursor::new(Vec::new());
        image.write_to(&mut out, image::ImageFormat::Png).ok()?;
        Some(base64::engine::general_purpose::STANDARD.encode(out.into_inner()))
    };
    art.and_then(art::load_large).map_or((None, None), |l| (encode(&l.cover), encode(&l.backdrop)))
}

/// A 1080 × 1920 SVG as PNG.
pub(crate) fn paint(svg: &str) -> Result<Vec<u8>, String> {
    let mut options = resvg::usvg::Options::default();
    for font in [
        include_bytes!("../ui/fonts/Geist-Regular.ttf").as_slice(),
        include_bytes!("../ui/fonts/Geist-SemiBold.ttf"),
        include_bytes!("../ui/fonts/Geist-Bold.ttf"),
    ] {
        options.fontdb_mut().load_font_data(font.to_vec());
    }
    // For titles in alphabets Geist does not have.
    options.fontdb_mut().load_system_fonts();
    let tree = resvg::usvg::Tree::from_str(svg, &options).map_err(|e| e.to_string())?;
    let mut pixels = resvg::tiny_skia::Pixmap::new(1080, 1920).ok_or("sin memoria")?;
    resvg::render(&tree, Default::default(), &mut pixels.as_mut());
    pixels.encode_png().map_err(|e| e.to_string())
}

/// Saves it with the user's pictures; says where.
pub(crate) fn save_picture(png: Vec<u8>, name: &str) -> Result<String, String> {
    #[cfg(target_os = "android")]
    {
        let staged = paths::cache().join(name);
        std::fs::write(&staged, png).map_err(|e| e.to_string())?;
        let saved = android::save_picture(&staged, name);
        let _ = std::fs::remove_file(&staged);
        saved.map(|_| "Imágenes/Koda".into())
    }
    #[cfg(not(target_os = "android"))]
    {
        let dir = dirs::picture_dir().ok_or("no hay carpeta Imágenes")?.join("Koda");
        std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        std::fs::write(dir.join(name), png).map_err(|e| e.to_string())?;
        Ok("Imágenes\\Koda".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_poster_is_drawn_with_any_title() {
        let poster = Poster {
            label: "2026".into(),
            time: "66 horas".into(),
            persona: "Cazador de canciones".into(),
            songs: vec![("Tom & Jerry <3 con un título larguísimo".into(), "Ñandú".into()); 5],
            artists: vec!["Bad Bunny".into(); 5],
        };
        let png = poster.png(None).unwrap();
        let image = image::load_from_memory(&png).unwrap();
        assert_eq!((image.width(), image.height()), (1080, 1920));
        // Text was painted, not only the background.
        assert!(image.to_luma8().pixels().filter(|p| p.0[0] > 200).count() > 5000);
        if let Ok(to) = std::env::var("KODA_POSTER") {
            std::fs::write(to, png).unwrap();
        }
    }

    #[test]
    fn hours_are_said_as_people_say_them() {
        assert_eq!(hour(0), "la medianoche");
        assert_eq!(hour(15), "las 3 de la tarde");
        assert_eq!(hour(21), "las 9 de la noche");
    }
}
