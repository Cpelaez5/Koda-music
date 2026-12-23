//! Windows' system media controls (SMTC): Koda appears in the volume / media flyout and on the
//! lock screen with its cover and buttons, and the keyboard's media keys (play/pause, next,
//! previous, stop) reach it, the way they reach VLC or a browser.

use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition, PlatformConfig, SeekDirection};
use std::time::Duration;

/// What the system asked for, handed to the app on its own thread.
#[derive(Clone, Copy, Debug)]
pub enum Action {
    Toggle,
    Play,
    Pause,
    Next,
    Previous,
    Stop,
    /// Seconds from the start.
    SeekTo(f64),
    /// Seconds forward (positive) or back.
    SeekBy(f64),
    Raise,
}

pub struct SystemMedia {
    controls: MediaControls,
    #[cfg(windows)]
    thumbs: Option<crate::taskbar::Thumbs>,
}

impl SystemMedia {
    /// Registers Koda with the system. `on_action` is called from a system thread.
    pub fn new(window: &slint::Window, on_action: impl Fn(Action) + Clone + Send + Sync + 'static) -> Result<Self, String> {
        let hwnd = crate::platform::hwnd(window).ok_or("la ventana aún no existe")?;
        let config = PlatformConfig { display_name: "Koda", dbus_name: "koda", hwnd: Some(hwnd) };
        #[cfg(windows)]
        let thumbs = crate::taskbar::Thumbs::new(hwnd, on_action.clone());
        let mut controls = MediaControls::new(config).map_err(|e| format!("{e:?}"))?;
        controls
            .attach(move |event| {
                if let Some(action) = action_for(event) {
                    on_action(action);
                }
            })
            .map_err(|e| format!("{e:?}"))?;
        Ok(Self {
            controls,
            #[cfg(windows)]
            thumbs,
        })
    }

    /// The song shown in the flyout. `cover` is a `file://` path or an http(s) URL.
    pub fn now_playing(&mut self, title: &str, artist: &str, album: &str, cover: Option<&str>, duration: f64) {
        let metadata = MediaMetadata {
            title: Some(title),
            artist: (!artist.is_empty()).then_some(artist),
            album: (!album.is_empty()).then_some(album),
            cover_url: cover,
            duration: (duration > 0.0).then(|| Duration::from_secs_f64(duration)),
        };
        if let Err(error) = self.controls.set_metadata(metadata) {
            eprintln!("[smtc] metadata: {error:?}");
        }
    }

    pub fn playback(&mut self, playing: bool, position: f64) {
        #[cfg(windows)]
        if let Some(thumbs) = &mut self.thumbs {
            thumbs.show(playing);
        }
        let progress = Some(MediaPosition(Duration::from_secs_f64(position.max(0.0))));
        let state = if playing { MediaPlayback::Playing { progress } } else { MediaPlayback::Paused { progress } };
        if let Err(error) = self.controls.set_playback(state) {
            eprintln!("[smtc] playback: {error:?}");
        }
    }
}

fn action_for(event: MediaControlEvent) -> Option<Action> {
    Some(match event {
        MediaControlEvent::Toggle => Action::Toggle,
        MediaControlEvent::Play => Action::Play,
        MediaControlEvent::Pause => Action::Pause,
        MediaControlEvent::Next => Action::Next,
        MediaControlEvent::Previous => Action::Previous,
        MediaControlEvent::Stop => Action::Stop,
        MediaControlEvent::SetPosition(MediaPosition(at)) => Action::SeekTo(at.as_secs_f64()),
        MediaControlEvent::Seek(SeekDirection::Forward) => Action::SeekBy(10.0),
        MediaControlEvent::Seek(SeekDirection::Backward) => Action::SeekBy(-10.0),
        MediaControlEvent::SeekBy(SeekDirection::Forward, by) => Action::SeekBy(by.as_secs_f64()),
        MediaControlEvent::SeekBy(SeekDirection::Backward, by) => Action::SeekBy(-by.as_secs_f64()),
        MediaControlEvent::Raise => Action::Raise,
        _ => return None,
    })
}
