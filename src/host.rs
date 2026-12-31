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

    /// The code another phone reads instead of typing the address and the PIN. It says nothing that
    /// is not written next to it, and is only shown where the PIN is.
    pub(crate) fn push_pair_code(&self, ui: &AppWindow, addr: Option<String>, pin: &str) {
        thread_local!(static SHOWN: std::cell::RefCell<String> = const { std::cell::RefCell::new(String::new()) });
        let text = addr.filter(|_| self.settings.connect_enabled).map(|addr| pair_code(&addr, pin)).unwrap_or_default();
        SHOWN.with_borrow_mut(|shown| {
            if *shown != text {
                let image = if text.is_empty() { None } else { jam_ui::qr(&text) };
                ui.set_connect_has_code(image.is_some());
                ui.set_connect_code(image.unwrap_or_default());
                *shown = text;
            }
        });
    }

    /// What Koda's own camera read: a device to control or an invitation. A device is only taken
    /// from here, never from a link: no web page may choose who this phone obeys.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn scanned(&mut self, text: &str) {
        match read_pair_code(text) {
            Some((addr, pin)) => self.connect_pair(addr, pin),
            None if self.copy_scanned(text) => {}
            None => self.jam_join(text),
        }
    }

    /// Whether a new device may pair now. A PC stays at home; a phone goes to cafés: only while its
    /// PIN is on screen.
    pub(crate) fn pin_on_screen(&self) -> bool {
        if cfg!(not(target_os = "android")) {
            return true;
        }
        self.in_front
            && self.ui().is_some_and(|ui| {
                self.view == View::Settings && matches!(ui.get_settings_tab(), 8 | 6) || ui.get_link_open() && ui.get_link_step() == 5
            })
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

const PAIR: &str = "koda-equipo:";

fn pair_code(addr: &str, pin: &str) -> String {
    format!("{PAIR}{addr}/{pin}")
}

/// The address (only one of a home network) and the PIN.
fn read_pair_code(text: &str) -> Option<(String, String)> {
    let (addr, pin) = text.trim().strip_prefix(PAIR)?.split_once('/')?;
    let addr = connect::normalize_addr(addr).ok()?;
    (pin.len() == 6 && pin.bytes().all(|b| b.is_ascii_digit())).then(|| (addr.to_string(), pin.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pair_code_is_read_back_and_nothing_else_is() {
        let code = pair_code("192.168.1.50:8976", "012345");
        assert_eq!(read_pair_code(&code), Some(("192.168.1.50:8976".into(), "012345".into())));
        for bad in [
            "", "koda-equipo:", "koda-equipo:192.168.1.50:8976", "192.168.1.50:8976/012345",
            "koda-equipo:8.8.8.8:8976/012345", "koda-equipo:example.com:80/012345",
            "koda-equipo:192.168.1.50:8976/01234", "koda-equipo:192.168.1.50:8976/01234a",
            "koda-equipo:192.168.1.50:8976/0123456", "koda-equipo:192.168.1.50:99999/012345",
            "https://koda-player.pages.dev/jam#koda-equipo:192.168.1.50:8976/012345",
        ] {
            assert_eq!(read_pair_code(bad), None, "{bad}");
        }
    }
}
