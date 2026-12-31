//! The guided start: four short steps the first time Koda opens on a device. Everything it offers
//! is applied at once with the same functions as «Ajustes», and nothing in it is compulsory.

use super::*;

/// No guide: Koda was already in use here, or it was finished.
pub(crate) const DONE: i32 = -1;
const STEPS: i32 = 4;

/// Where the guide goes on: only a device without settings starts it, and closing Koda halfway
/// comes back to the same step.
pub(crate) fn first_step(had_settings: bool, kept: i32) -> i32 {
    if !had_settings { 0 } else if (0..STEPS).contains(&kept) { kept } else { DONE }
}

/// What was found in the folders of this device; empty when there is nothing to say yet.
fn found(songs: usize, scanning: bool, may_read: bool) -> String {
    match songs {
        _ if !may_read => String::new(),
        0 if scanning => "Buscando tu música…".into(),
        0 => String::new(),
        1 => "1 canción encontrada".into(),
        n => format!("{n} canciones encontradas"),
    }
}

impl App {
    pub(crate) fn start_load(&mut self) {
        let Some(ui) = self.ui() else { return };
        let start = ui.global::<Start>();
        start.on_moved(|step| with_app(|app| app.start_moved(step)));
        start.on_music(|| with_app(App::start_music_here));
        start.on_done(|notices| with_app(|app| app.start_done(&notices)));
        start.on_again(|| with_app(App::start_again));
        start.set_modest(platform::modest_device());
        start.set_step(self.settings.guide.max(0));
        start.set_open(self.settings.guide != DONE);
        self.start_push();
    }

    pub(crate) fn start_on(&self) -> bool {
        self.settings.guide != DONE
    }

    pub(crate) fn start_push(&self) {
        let Some(ui) = self.ui().filter(|_| self.start_on()) else { return };
        #[cfg(target_os = "android")]
        let may_read = android::has_audio_permission();
        #[cfg(not(target_os = "android"))]
        let may_read = true;
        ui.global::<Start>().set_found(found(self.songs.len(), self.scanning, may_read).into());
    }

    fn start_moved(&mut self, step: i32) {
        self.settings.guide = step.clamp(0, STEPS - 1);
        self.persist_soon();
    }

    fn start_music_here(&mut self) {
        #[cfg(target_os = "android")]
        if !android::has_audio_permission() {
            return android::request_permissions(true, false);
        }
        self.add_library_folder();
        self.start_push();
    }

    /// `notices`: "yes", "no", or "" when it was skipped or a copy is being brought back.
    fn start_done(&mut self, notices: &str) {
        self.settings.guide = DONE;
        if !notices.is_empty() {
            self.setting_bool("notices", notices == "yes");
        }
        self.persist_soon();
        if let Some(ui) = self.ui() {
            ui.global::<Start>().set_open(false);
        }
        // Skipped: Android asks as it always did, so that the music and the messages still arrive.
        #[cfg(target_os = "android")]
        match notices {
            "yes" => android::request_permissions(false, true),
            "no" => {}
            _ => android::request_permissions(true, true),
        }
    }

    /// From «Ajustes».
    fn start_again(&mut self) {
        self.settings.guide = 0;
        self.persist_soon();
        if let Some(ui) = self.ui() {
            ui.global::<Start>().set_step(0);
            ui.global::<Start>().set_open(true);
        }
        self.start_push();
    }

    /// Android's Back: a step back, and out of Koda from the first one.
    pub(crate) fn start_back(&mut self) -> bool {
        if self.settings.guide > 0 {
            self.start_moved(self.settings.guide - 1);
            if let Some(ui) = self.ui() {
                ui.global::<Start>().set_step(self.settings.guide);
            }
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_new_device_sees_the_guide() {
        assert_eq!(first_step(false, DONE), 0);
        assert_eq!(first_step(true, DONE), DONE);
        assert_eq!(first_step(true, 2), 2);
        for broken in [-7, 4, 99] {
            assert_eq!(first_step(true, broken), DONE);
        }
        // Settings from before the guide do not name it: whoever updates never sees it.
        let old: Settings = serde_json::from_str(r#"{"volume":40.0}"#).unwrap();
        assert_eq!(first_step(true, old.guide), DONE);
    }

    #[test]
    fn it_only_speaks_of_music_it_can_read() {
        assert_eq!(found(0, false, true), "");
        assert_eq!(found(40, false, false), "");
        assert_eq!(found(0, true, true), "Buscando tu música…");
        assert_eq!(found(1, false, true), "1 canción encontrada");
        assert_eq!(found(214, true, true), "214 canciones encontradas");
    }
}
