//! «¿Qué está sonando?»: listens for a few seconds, asks Shazam and finds the song in YouTube
//! Music. The PC can also listen to itself (a video, a game, a call).

mod shazam;

use super::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use shazam::{Heard, Trouble, RATE};

/// Asked at these many seconds: most songs answer the first.
const ASK_AT: [usize; 4] = [3, 5, 8, 12];
/// Below this everything is silence.
const FAINT: f32 = 0.0015;

const IDLE: i32 = 0;
const LISTENING: i32 = 1;
const FOUND: i32 = 2;
const NOTHING: i32 = 3;

#[derive(Default)]
pub(crate) struct Recognizer {
    stop: Option<Arc<AtomicBool>>,
    /// Koda was playing and was paused to listen.
    paused: bool,
    found: Option<Track>,
    /// Whose cover the card shows.
    art: Option<String>,
    /// Waiting for the microphone permission (Android).
    waiting: bool,
}

/// Sound as it comes, at 16 kHz.
struct Ear {
    #[cfg(not(target_os = "android"))]
    inner: voice::Ear,
}

impl Ear {
    #[cfg(not(target_os = "android"))]
    fn open(mic: bool, name: &str) -> Result<Self, String> {
        voice::Ear::open(mic, name).map(|inner| Self { inner })
    }

    #[cfg(target_os = "android")]
    fn open(_mic: bool, _name: &str) -> Result<Self, String> {
        android::mic_start().map(|()| Self {})
    }

    fn read(&mut self, into: &mut Vec<f32>) {
        #[cfg(not(target_os = "android"))]
        self.inner.read(into);
        #[cfg(target_os = "android")]
        android::mic_read(into);
    }
}

#[cfg(target_os = "android")]
impl Drop for Ear {
    fn drop(&mut self) {
        android::mic_stop();
    }
}

/// Listens until there is an answer. `level` hears how loud it is, 0 to 1.
fn listen(mut ear: Ear, mic: bool, stop: &AtomicBool, level: impl Fn(f32)) -> Result<Heard, String> {
    let (send, answers) = std::sync::mpsc::channel::<Result<Option<Heard>, Trouble>>();
    let begun = std::time::Instant::now();
    let mut heard: Vec<f32> = Vec::with_capacity(RATE * 13);
    let (mut asked, mut answered, mut trouble) = (0, 0, None);
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(60));
        let before = heard.len();
        ear.read(&mut heard);
        let fresh = &heard[before..];
        let loud = if fresh.is_empty() { 0.0 } else { (fresh.iter().map(|s| s * s).sum::<f32>() / fresh.len() as f32).sqrt() };
        level((loud * 6.0).sqrt().min(1.0));
        if asked < ASK_AT.len() && heard.len() >= ASK_AT[asked] * RATE {
            asked += 1;
            // Silence is not worth asking about.
            if heard.iter().any(|s| s.abs() > FAINT) {
                let (send, samples) = (send.clone(), heard.clone());
                std::thread::spawn(move || drop(send.send(shazam::identify(&samples))));
            } else {
                answered += 1;
            }
        }
        while let Ok(answer) = answers.try_recv() {
            answered += 1;
            match answer {
                Ok(Some(song)) => return Ok(song),
                Ok(None) => {}
                Err(e) => trouble = Some(e),
            }
        }
        // The PC's own sound does not even arrive while nothing plays.
        let quiet = !heard.iter().any(|s| s.abs() > FAINT);
        if quiet && begun.elapsed() > Duration::from_secs(6) {
            return Err(if mic { "No oigo nada. Acerca el micrófono a la música.".into() } else { "Este equipo no está reproduciendo nada.".into() });
        }
        if answered == ASK_AT.len() || begun.elapsed() > Duration::from_secs(25) {
            break;
        }
    }
    Err(match trouble {
        Some(Trouble::Offline) => "Hace falta internet para reconocer canciones.".into(),
        Some(Trouble::Busy) => "Demasiadas preguntas seguidas. Prueba en un minuto.".into(),
        Some(Trouble::NoAnswer) => "El servicio de reconocimiento no responde ahora.".into(),
        None => "No la reconozco. Prueba con otra parte de la canción.".into(),
    })
}

impl App {
    pub(crate) fn recognize(&mut self, mic: bool) {
        self.recognize_stop();
        let mic = mic || cfg!(target_os = "android");
        if self.settings.recognize_mic != mic {
            self.settings.recognize_mic = mic;
            self.persist_soon();
        }
        let Some(ui) = self.ui() else { return };
        let card = ui.global::<Hear>();
        card.set_mic(mic);
        card.set_level(0.0);
        card.set_state(LISTENING);
        let ear = match Ear::open(mic, &self.settings.voice_mic) {
            Ok(ear) => ear,
            Err(why) => {
                self.recognizer.waiting = why == "PERMISSION";
                card.set_message(if why == "PERMISSION" { "Koda necesita el micrófono para oír la canción.".into() } else { why.into() });
                return card.set_state(NOTHING);
            }
        };
        // Or it would recognise what Koda itself plays.
        if self.playing && !self.connect_remote_active {
            self.recognizer.paused = true;
            self.toggle_play();
        }
        let stop = Arc::new(AtomicBool::new(false));
        self.recognizer.stop = Some(stop.clone());
        std::thread::spawn(move || {
            // Koda's last notes leave the speakers.
            std::thread::sleep(Duration::from_millis(250));
            let answer = listen(ear, mic, &stop, |level| {
                let _ = slint::invoke_from_event_loop(move || {
                    with_app(|app| {
                        if let Some(ui) = app.ui() {
                            ui.global::<Hear>().set_level(level);
                        }
                    })
                });
            });
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    if !stop.load(Ordering::Relaxed) {
                        app.recognized(answer, stop);
                    }
                })
            });
        });
    }

    /// The permission was given: try again what was waiting for it.
    #[cfg(target_os = "android")]
    pub(crate) fn recognize_retry(&mut self) {
        if std::mem::take(&mut self.recognizer.waiting) {
            self.recognize(true);
        }
    }

    fn recognized(&mut self, answer: Result<Heard, String>, stop: Arc<AtomicBool>) {
        let Some(ui) = self.ui() else { return };
        let card = ui.global::<Hear>();
        match answer {
            Ok(song) => {
                card.set_title(song.title.as_str().into());
                card.set_artist(song.artist.as_str().into());
                card.set_has_cover(false);
                card.set_playable(false);
                card.set_liked(false);
                card.set_searching(true);
                if let Some(url) = song.cover {
                    self.recognize_cover(format!("remote:{url}"), ArtSource::Url(url));
                }
                card.set_state(FOUND);
                // The user's own copy first: it plays at once and needs no connection.
                let own = self.match_fingerprint_path(&song.artist, &song.title, 0.0).and_then(|path| self.songs.iter().find(|s| s.path == path).map(Track::from_song));
                if let Some(track) = own {
                    card.set_artist(format!("{} · En tu música", song.artist).into());
                    return self.recognized_track(Some(track));
                }
                // The name is on screen already; the song to play, a moment later.
                std::thread::spawn(move || {
                    let named = spotify::Song { title: song.title, artists: vec![song.artist], duration: 0.0 };
                    let found = links::look_up(named, links::Kind::Song);
                    let _ = slint::invoke_from_event_loop(move || {
                        with_app(|app| {
                            if !stop.load(Ordering::Relaxed) {
                                let track = match found {
                                    Ok(links::Found::Song(track)) => Some(app.yt_track(&track)),
                                    _ => None,
                                };
                                app.recognized_track(track);
                            }
                        })
                    });
                });
            }
            Err(why) => {
                self.recognizer.stop = None;
                card.set_message(why.into());
                card.set_state(NOTHING);
                self.recognize_resume();
            }
        }
    }

    /// The song itself, from the library or YouTube Music (or not found).
    fn recognized_track(&mut self, track: Option<Track>) {
        self.recognizer.stop = None;
        let Some(ui) = self.ui() else { return };
        let card = ui.global::<Hear>();
        if let Some(track) = track {
            if self.recognizer.art.is_none() {
                self.recognize_cover(track.art_key.clone(), track.art.clone());
            }
            card.set_liked(self.is_favorite(&track));
            card.set_playable(true);
            self.recognizer.found = Some(track);
        }
        card.set_searching(false);
    }

    fn recognize_cover(&mut self, key: String, source: ArtSource) {
        let image = self.art_for(&key, &source);
        self.recognizer.art = Some(key.clone());
        self.recognizer_art(&key, image.as_ref());
    }

    /// The cover of the song found, now or when it arrives.
    pub(crate) fn recognizer_art(&self, key: &str, image: Option<&Image>) {
        if self.recognizer.art.as_deref() != Some(key) {
            return;
        }
        if let (Some(ui), Some(image)) = (self.ui(), image) {
            ui.global::<Hear>().set_cover(image.clone());
            ui.global::<Hear>().set_has_cover(true);
        }
    }

    fn recognize_stop(&mut self) {
        if let Some(stop) = self.recognizer.stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.recognizer.found = None;
        self.recognizer.waiting = false;
        self.recognizer.art = None;
    }

    fn recognize_resume(&mut self) {
        if std::mem::take(&mut self.recognizer.paused) && !self.playing {
            self.toggle_play();
        }
    }

    pub(crate) fn recognize_close(&mut self) {
        self.recognize_stop();
        if let Some(ui) = self.ui() {
            ui.global::<Hear>().set_state(IDLE);
        }
        self.recognize_resume();
    }

    pub(crate) fn recognize_action(&mut self, action: &str) {
        let Some(track) = self.recognizer.found.clone() else {
            // Not in YouTube Music under that name: look for it by hand.
            if let Some(ui) = self.ui() {
                let card = ui.global::<Hear>();
                let text = format!("{} {}", card.get_title(), card.get_artist());
                self.recognize_close();
                self.go(View::YouTube);
                self.search(text);
            }
            return;
        };
        match action {
            "like" => {
                self.toggle_favorite(&track);
                if let Some(ui) = self.ui() {
                    ui.global::<Hear>().set_liked(self.is_favorite(&track));
                }
            }
            "enqueue" => {
                self.recognize_close();
                self.append(vec![track]);
            }
            _ => {
                self.recognizer.paused = false;
                self.recognize_close();
                self.play_list(vec![track], 0, false);
            }
        }
    }
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;

    /// Names what this computer plays right now, and keeps what it heard in `KODA_KEEP`.
    #[test]
    #[ignore]
    fn hears_this_computer() {
        let mut ear = Ear::open(false, "").unwrap();
        let (begun, mut heard) = (Instant::now(), Vec::new());
        for seconds in ASK_AT {
            while heard.len() < seconds * RATE && begun.elapsed().as_secs() < 20 {
                std::thread::sleep(Duration::from_millis(60));
                ear.read(&mut heard);
            }
            println!("{seconds}s of sound at {:.1}s: {:?}", begun.elapsed().as_secs_f32(), shazam::identify(&heard));
        }
        if let Ok(file) = std::env::var("KODA_KEEP") {
            std::fs::write(file, heard.iter().flat_map(|s| s.to_le_bytes()).collect::<Vec<u8>>()).unwrap();
        }
    }
}
