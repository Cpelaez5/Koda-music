//! Being controlled from another Koda, and finding again the one this Koda controls. The protocol
//! is in `connect.rs`. A device has one role at a time: two that controlled each other would pass
//! the same order back and forth for ever.

use super::*;

impl App {
    /// The Koda this one controls, by its name.
    pub(crate) fn there(&self) -> String {
        self.connect_store.target.as_ref().map(|t| t.host_name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "el otro equipo".into())
    }

    /// Lets other devices control this one, or stops it.
    pub(crate) fn connect_host(&mut self, on: bool) {
        if on && self.connect_remote_active {
            self.connect_set_remote(false);
        }
        self.settings.connect_enabled = on;
        self.sync_connect_server();
        self.persist_soon();
    }

    /// Whether a new device may pair now. A PC stays at home; a phone goes to cafés: only while its
    /// PIN is on screen.
    pub(crate) fn pin_on_screen(&self) -> bool {
        if cfg!(not(target_os = "android")) {
            return true;
        }
        self.in_front && self.view == View::Settings && self.ui().is_some_and(|ui| ui.get_settings_tab() == 8)
    }

    /// Someone is using this phone from another one (or it plays, or it is in front): it stays
    /// awake for a while more.
    pub(crate) fn host_used(&mut self) {
        self.host_used_at = Instant::now();
        self.host_keep();
    }

    /// A phone that hosts must not sleep, or it stops answering. That costs battery: paused and
    /// with nobody giving orders for a while, it lets go until Koda is opened again.
    pub(crate) fn host_keep(&mut self) {
        #[cfg(target_os = "android")]
        {
            const PATIENCE: Duration = Duration::from_secs(15 * 60);
            let hosting = self.connect_server.is_some();
            if self.playing {
                self.host_used_at = Instant::now();
            }
            let awake = hosting && self.host_used_at.elapsed() < PATIENCE;
            if awake != self.host_awake {
                self.host_awake = awake;
                android::set_hosting(awake);
            }
            if awake && !self.host_timer.running() {
                self.host_timer.start(TimerMode::Repeated, Duration::from_secs(60), || with_app(App::host_keep));
            } else if !awake {
                self.host_timer.stop();
            }
        }
    }

    /// The one being controlled does not answer: a phone gets a new address now and then. Looks for
    /// the same device on the network and goes on with it where it is now.
    pub(crate) fn find_host_again(&mut self) {
        let Some(target) = self.connect_store.target.clone() else { return };
        let own = self.connect_store.host_id.clone();
        std::thread::spawn(move || {
            let Some(found) = connect::discover_hosts(&own).into_iter().find(|h| h.host_id == target.host_id) else { return };
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    let Some(target) = app.connect_store.target.as_mut().filter(|t| t.host_id == found.host_id && t.addr != found.addr) else { return };
                    target.addr = found.addr;
                    app.connect_store.save();
                    app.connect_poll_failures = 0;
                    app.push_connect();
                })
            });
        });
    }
}
