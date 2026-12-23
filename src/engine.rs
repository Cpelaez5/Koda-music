//! Two-deck playback over libVLC.
//!
//! The active deck plays; the standby deck holds the next track prerolled and paused, so a
//! handover is an unpause (gapless) or an equal-power volume ramp (crossfade) rather than an
//! open. Players are prepared on worker threads â€” opening a stream waits on the network â€” and
//! dropped on worker threads, because stopping a VLC player joins its input thread.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use std::path::PathBuf;

use crate::vlc::{self, Effects, MediaSource, Player, State};
use crate::youtube;

/// What to play. YouTube ids are resolved to a stream URL on the prepare thread.
#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    File(PathBuf),
    YouTube { id: String, prefer_opus: bool },
}

impl Source {
    fn resolve(self) -> Result<MediaSource, String> {
        Ok(match self {
            Source::File(path) => MediaSource::File(path),
            Source::YouTube { id, prefer_opus } => {
                match youtube::cached(&id, prefer_opus) {
                    Some(path) => MediaSource::File(path),
                    None => MediaSource::Stream(youtube::open(&id, prefer_opus)?),
                }
            }
        })
    }
}

/// Diagnostics to stderr when `ZUNO_DEBUG` is set.
macro_rules! debug {
    ($($arg:tt)*) => {
        if std::env::var_os("ZUNO_DEBUG").is_some() {
            eprintln!("[engine {:?}] {}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() % 100_000).unwrap_or(0), format!($($arg)*));
        }
    };
}
pub(crate) use debug;

const TICK: Duration = Duration::from_millis(100);
/// How long a pause keeps the audio output open (a quick pause resumes instantly).
const RELEASE_OUTPUT_AFTER: Duration = Duration::from_secs(10);
const FADE_STEP: Duration = Duration::from_millis(20);
const OPEN_TIMEOUT: Duration = Duration::from_secs(20);

pub type TrackId = u64;

pub enum Command {
    /// Replace what is playing.
    Load { id: TrackId, source: Source, autoplay: bool, start_at: f64 },
    /// Prepare the track that should follow the current one (gapless / crossfade target).
    Preload { id: TrackId, source: Source },
    ClearPreload,
    Play,
    Pause,
    Toggle,
    Seek(f64),
    /// 0.0â€¦2.0 (VLC allows up to 200 %).
    Volume(f32),
    Rate(f32),
    Effects(Effects),
    Device(Option<String>),
    BitPerfect(bool),
    Crossfade(Duration),
    Stop,
    Prepared { slot: Slot, generation: u64, id: TrackId, result: Result<Player, String>, start_at: f64, autoplay: bool },
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    Active,
    Standby,
}

#[derive(Clone, Debug)]
pub enum Event {
    /// A track became the active one (by load or by automatic handover).
    Started { id: TrackId, duration: f64 },
    Position { id: TrackId, position: f64, duration: f64 },
    Playing(bool),
    /// The active track finished and nothing was queued after it.
    Finished { id: TrackId },
    Error { id: TrackId, message: String },
}

struct Deck {
    id: TrackId,
    player: Player,
    duration: f64,
}

struct Fade {
    started: Instant,
    duration: Duration,
    outgoing: Deck,
}

#[derive(Clone)]
pub struct EngineHandle(Sender<Command>);

impl EngineHandle {
    pub fn send(&self, command: Command) {
        let _ = self.0.send(command);
    }
}

pub fn spawn(on_event: impl Fn(Event) + Send + 'static) -> EngineHandle {
    let (tx, rx) = mpsc::channel();
    let handle = EngineHandle(tx.clone());
    std::thread::Builder::new()
        .name("zuno-engine".into())
        .spawn(move || Engine::new(tx, Box::new(on_event)).run(rx))
        .expect("engine thread");
    handle
}

fn discard(deck: Option<Deck>) {
    if let Some(deck) = deck {
        std::thread::spawn(move || {
            let (id, started) = (deck.id, Instant::now());
            drop(deck);
            debug!("dropped player id={id} in {} ms", started.elapsed().as_millis());
        });
    }
}

struct Engine {
    commands: Sender<Command>,
    emit: Box<dyn Fn(Event) + Send>,
    active: Option<Deck>,
    standby: Option<Deck>,
    fade: Option<Fade>,
    generation: [u64; 2],
    playing: bool,
    /// Whether the user wants sound: survives a load in flight, which `playing` cannot.
    want_play: bool,
    /// When playback was paused, to let go of the audio output after `RELEASE_OUTPUT_AFTER`.
    paused_at: Option<Instant>,
    volume: f32,
    rate: f32,
    effects: Effects,
    device: Option<String>,
    bit_perfect: bool,
    crossfade: Duration,
}

impl Engine {
    fn new(commands: Sender<Command>, emit: Box<dyn Fn(Event) + Send>) -> Self {
        Self {
            commands,
            emit,
            active: None,
            standby: None,
            fade: None,
            generation: [0; 2],
            playing: false,
            want_play: false,
            paused_at: None,
            volume: 1.0,
            rate: 1.0,
            effects: Effects::default(),
            device: None,
            bit_perfect: false,
            crossfade: Duration::ZERO,
        }
    }

    fn run(mut self, rx: Receiver<Command>) {
        let mut next_tick = Instant::now() + TICK;
        loop {
            let wait = if self.fade.is_some() { FADE_STEP } else { next_tick.saturating_duration_since(Instant::now()) };
            match rx.recv_timeout(wait) {
                Ok(command) => self.handle(command),
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.advance_fade();
            if Instant::now() >= next_tick {
                self.tick();
                next_tick = Instant::now() + TICK;
            }
        }
    }

    fn prepare(&mut self, slot: Slot, id: TrackId, source: Source, start_at: f64, autoplay: bool) {
        let index = slot as usize;
        self.generation[index] += 1;
        let generation = self.generation[index];
        let (effects, device, bit_perfect, rate, back) = (
            self.effects.clone(),
            self.device.clone(),
            self.bit_perfect,
            self.rate,
            self.commands.clone(),
        );
        // A track asked to play now just starts (at full volume, no fade-in to lose); everything
        // else opens paused at 0 so it can start instantly and from its first sample later.
        let start_paused = !(slot == Slot::Active && autoplay && start_at <= 0.0);
        let volume = if start_paused { 0.0 } else { self.volume };
        std::thread::spawn(move || {
            let result = vlc::get().and_then(|vlc| {
                let source = source.resolve()?;
                let mut player = vlc.player(&source, start_paused)?;
                player.set_device(device.as_deref());
                player.set_bit_perfect(bit_perfect);
                player.apply_effects(&effects);
                player.set_rate(rate);
                player.set_volume(volume);
                player.open(start_paused, OPEN_TIMEOUT)?;
                player.apply_effects(&effects);
                Ok(player)
            });
            let _ = back.send(Command::Prepared { slot, generation, id, result, start_at, autoplay });
        });
    }

    fn handle(&mut self, command: Command) {
        match command {
            Command::Load { id, source, autoplay, start_at } => {
                debug!("load id={id} {source:?} autoplay={autoplay}");
                self.cancel_fade();
                // The user asked for something else: what was playing stops now, not when the new
                // track is ready (a YouTube track can take seconds to resolve).
                discard(self.active.take());
                self.set_playing(false);
                self.want_play = autoplay;
                self.prepare(Slot::Active, id, source, start_at, autoplay);
            }
            Command::Preload { id, source } => {
                if self.standby.as_ref().is_some_and(|deck| deck.id == id) {
                    return;
                }
                discard(self.standby.take());
                self.prepare(Slot::Standby, id, source, 0.0, false);
            }
            Command::ClearPreload => {
                self.generation[Slot::Standby as usize] += 1;
                discard(self.standby.take());
            }
            Command::Prepared { slot, generation, id, result, start_at, autoplay } => {
                debug!("prepared id={id} slot={slot:?} gen={generation}/{} ok={}", self.generation[slot as usize], result.is_ok());
                if generation != self.generation[slot as usize] {
                    if let Ok(player) = result {
                        discard(Some(Deck { id, player, duration: 0.0 }));
                    }
                    return;
                }
                let player = match result {
                    Ok(player) => player,
                    Err(message) => {
                        (self.emit)(Event::Error { id, message });
                        return;
                    }
                };
                let deck = Deck { id, duration: player.length_sec(), player };
                match slot {
                    Slot::Standby => self.standby = Some(deck),
                    Slot::Active => {
                        discard(self.active.take());
                        if start_at > 0.0 {
                            deck.player.seek(start_at);
                        }
                        (self.emit)(Event::Started { id, duration: deck.duration });
                        // Pausing while it loaded overrides the autoplay it was requested with.
                        let play = autoplay && self.want_play;
                        if !play {
                            deck.player.set_paused(true);
                        }
                        self.active = Some(deck);
                        if play {
                            self.resume();
                        } else {
                            self.set_playing(false);
                        }
                    }
                }
            }
            Command::Play => {
                self.want_play = true;
                self.resume()
            }
            Command::Pause => {
                self.want_play = false;
                self.pause()
            }
            Command::Toggle => {
                // While a track is still loading there is nothing playing to toggle: flip the intent.
                let playing = if self.active.is_some() { self.playing } else { self.want_play };
                self.want_play = !playing;
                if playing {
                    self.pause()
                } else {
                    self.resume()
                }
            }
            Command::Seek(seconds) => {
                if let Some(deck) = &self.active {
                    deck.player.seek(seconds);
                }
            }
            Command::Volume(volume) => {
                self.volume = volume.clamp(0.0, 2.0);
                if self.fade.is_none() {
                    if let Some(deck) = &self.active {
                        deck.player.set_volume(self.volume);
                    }
                }
            }
            Command::Rate(rate) => {
                self.rate = rate.clamp(0.25, 4.0);
                for deck in self.decks() {
                    deck.player.set_rate(self.rate);
                }
            }
            Command::Effects(effects) => {
                self.effects = effects.clamped();
                let effects = self.effects.clone();
                for deck in [&mut self.active, &mut self.standby].into_iter().flatten() {
                    deck.player.apply_effects(&effects);
                }
                if let Some(fade) = &mut self.fade {
                    fade.outgoing.player.apply_effects(&effects);
                }
            }
            Command::Device(device) => {
                self.device = device;
                for deck in self.decks() {
                    deck.player.set_device(self.device.as_deref());
                }
            }
            Command::BitPerfect(bp) => {
                self.bit_perfect = bp;
                for deck in self.decks() {
                    deck.player.set_bit_perfect(bp);
                }
            }
            Command::Crossfade(duration) => self.crossfade = duration,
            Command::Stop => {
                self.cancel_fade();
                self.generation = [self.generation[0] + 1, self.generation[1] + 1];
                discard(self.active.take());
                discard(self.standby.take());
                self.set_playing(false);
            }
        }
    }

    fn decks(&self) -> impl Iterator<Item = &Deck> {
        self.active.iter().chain(self.standby.iter()).chain(self.fade.iter().map(|fade| &fade.outgoing))
    }

    fn set_playing(&mut self, playing: bool) {
        if self.playing != playing {
            self.playing = playing;
            (self.emit)(Event::Playing(playing));
        }
    }

    fn resume(&mut self) {
        let Some(deck) = &self.active else { return };
        if self.fade.is_none() {
            deck.player.set_volume(self.volume);
        }
        deck.player.set_paused(false);
        if let Some(fade) = &self.fade {
            fade.outgoing.player.set_paused(false);
        }
        self.set_playing(true);
    }

    fn pause(&mut self) {
        self.paused_at = Some(Instant::now());
        if let Some(deck) = &self.active {
            deck.player.set_paused(true);
        }
        if let Some(fade) = &self.fade {
            fade.outgoing.player.set_paused(true);
        }
        self.set_playing(false);
    }

    fn cancel_fade(&mut self) {
        if let Some(fade) = self.fade.take() {
            discard(Some(fade.outgoing));
            if let Some(deck) = &self.active {
                deck.player.set_volume(self.volume);
            }
        }
    }

    /// Makes the standby the active deck. `fade` zero is a gapless cut.
    fn hand_over(&mut self, fade: Duration) -> bool {
        let Some(next) = self.standby.take() else { return false };
        self.cancel_fade();
        if fade.is_zero() {
            if let Some(cur) = &self.active {
                cur.player.close_audio_sink();
            }
        }
        next.player.set_volume(if fade.is_zero() { self.volume } else { 0.0 });
        next.player.set_paused(false);
        (self.emit)(Event::Started { id: next.id, duration: next.duration });
        let outgoing = self.active.replace(next);
        match outgoing {
            Some(outgoing) if !fade.is_zero() => {
                self.fade = Some(Fade { started: Instant::now(), duration: fade, outgoing })
            }
            outgoing => discard(outgoing),
        }
        true
    }

    fn advance_fade(&mut self) {
        let Some(fade) = &self.fade else { return };
        let progress = (fade.started.elapsed().as_secs_f32() / fade.duration.as_secs_f32().max(0.001)).min(1.0);
        let angle = progress * std::f32::consts::FRAC_PI_2;
        fade.outgoing.player.set_volume(self.volume * angle.cos());
        if let Some(deck) = &self.active {
            deck.player.set_volume(self.volume * angle.sin());
        }
        if progress >= 1.0 {
            self.cancel_fade();
        }
    }

    fn tick(&mut self) {
        // Paused a while (or the phone is controlling the PC): let go of the audio output. It costs
        // battery while it plays silence and, with the DAC in exclusive mode, keeps it from other
        // apps. Playing again reopens it (`Player::set_paused`).
        if !self.playing && self.paused_at.is_some_and(|at| at.elapsed() >= RELEASE_OUTPUT_AFTER) {
            self.paused_at = None;
            if let Some(deck) = &self.active {
                deck.player.close_audio_sink();
            }
        }
        let Some(deck) = &mut self.active else { return };
        let state = deck.player.state();
        if deck.duration <= 0.0 {
            deck.duration = deck.player.length_sec();
        }
        let (id, position, duration) = (deck.id, deck.player.time_sec(), deck.duration);

        if matches!(state, State::Ended | State::Error) {
            if !self.hand_over(Duration::ZERO) {
                discard(self.active.take());
                self.set_playing(false);
                (self.emit)(Event::Finished { id });
            }
            return;
        }

        if self.playing && !self.crossfade.is_zero() && self.fade.is_none() && self.standby.is_some() && duration > 0.0 {
            let remaining = duration - position;
            if remaining <= self.crossfade.as_secs_f64() {
                self.hand_over(Duration::from_secs_f64(remaining.max(0.2)));
                return;
            }
        }

        if self.playing {
            (self.emit)(Event::Position { id, position, duration });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Reproduces the reported sequence headlessly: local track playing, then a YouTube track.
    /// `$env:ZUNO_DEBUG=1; cargo test -- --ignored local_then_youtube --nocapture`
    #[test]
    #[ignore]
    fn local_then_youtube() {
        let local = dirs::audio_dir()
            .and_then(|d| walkdir::WalkDir::new(d).into_iter().filter_map(Result::ok).find(|e| crate::library::is_audio(e.path())))
            .map(|e| e.into_path())
            .expect("a local song");
        let engine = spawn(|event| match event {
            Event::Position { .. } => {}
            other => eprintln!("[event] {other:?}"),
        });
        engine.send(Command::Load { id: 1, source: Source::File(local), autoplay: true, start_at: 0.0 });
        std::thread::sleep(Duration::from_secs(4));
        engine.send(Command::Volume(0.8));
        engine.send(Command::Load { id: 2, source: Source::YouTube { id: "XsMpXczOIPs".into(), prefer_opus: true }, autoplay: true, start_at: 0.0 });
        std::thread::sleep(Duration::from_secs(14));
        // What the app does once a track starts: preload the next one (silent, paused).
        engine.send(Command::Preload { id: 3, source: Source::YouTube { id: "XsMpXczOIPs".into(), prefer_opus: false } });
        std::thread::sleep(Duration::from_secs(16));
    }
}
