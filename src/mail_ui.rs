//! «Avisos» in the app: the bell, its panel, the system's own notices and what is looked for now
//! and then while Koda is open.

use super::*;
use mail::{Kind, Notice};

const HOUR: u64 = 3600;
const LOOK_FOR_VERSIONS: u64 = 6 * HOUR;
const LOOK_FOR_ALBUMS: u64 = 24 * HOUR;
const RETRY: u64 = HOUR / 2;
/// Artists asked about in a round, and the pause between two.
const MAX_ARTISTS: usize = 40;
const BETWEEN_ARTISTS: Duration = Duration::from_secs(4);

impl App {
    /// Called every few minutes: whatever is due is looked for, in silence.
    pub(crate) fn mail_tick(&mut self) {
        let now = stats::now();
        if self.settings.update_auto && now.saturating_sub(self.settings.update_last_check) >= LOOK_FOR_VERSIONS {
            self.check_updates(true);
        }
        if self.settings.notices_albums && now.saturating_sub(self.mail.looked) >= LOOK_FOR_ALBUMS && !self.followed.is_empty() {
            self.mail.looked = now;
            self.mail.forget_except(&self.followed.iter().filter_map(|f| f.channel.clone()).collect());
            self.mail.save();
            self.mail_asking = self.followed.iter().filter_map(|f| Some((f.name.clone(), f.channel.clone()?))).take(MAX_ARTISTS).collect();
            self.mail_ask_next();
        }
    }

    /// One artist at a time and slowly: nobody is waiting, and YouTube is not to be bothered.
    fn mail_ask_next(&mut self) {
        let Some((name, channel)) = self.mail_asking.pop() else { return };
        online::artist_now(channel.clone(), move |page| {
            let _ = slint::invoke_from_event_loop(move || {
                with_app(|app| {
                    // Without connection (Android takes it from an app nobody sees) the rest would
                    // fail too: all of them again in a while.
                    let Ok(page) = page else {
                        app.mail_asking.clear();
                        app.mail.looked = stats::now().saturating_sub(LOOK_FOR_ALBUMS - RETRY);
                        return app.mail.save();
                    };
                    let now = stats::now();
                    let fresh = app.mail.new_albums(&channel, &page.albums, mail::year(now));
                    for card in fresh {
                        let Target::Album(id) = &card.target else { continue };
                        app.mail_add(Notice {
                            id: format!("album:{id}"),
                            kind: Kind::Album,
                            title: format!("Lo nuevo de {name}"),
                            text: format!("{} · {}", card.title, card.subtitle.split(" · ").next().unwrap_or_default()),
                            image: card.thumbnail.clone(),
                            target: Some(card.target.clone()),
                            at: now,
                            read: false,
                        });
                    }
                    app.mail.save();
                    if !app.mail_asking.is_empty() {
                        Timer::single_shot(BETWEEN_ARTISTS, || with_app(App::mail_ask_next));
                    }
                })
            });
        });
    }

    pub(crate) fn mail_version(&mut self, version: &str, notes: &str) {
        self.mail_add(Notice {
            id: format!("update:{version}"),
            kind: Kind::Update,
            title: format!("Koda {version} ya está disponible"),
            text: mail::highlights(notes),
            image: None,
            target: None,
            at: stats::now(),
            read: false,
        });
    }

    fn mail_add(&mut self, notice: Notice) {
        if !self.mail.add(notice.clone()) {
            return;
        }
        self.mail.save();
        self.push_mail();
        let s = &self.settings;
        let wanted = s.notices
            && match notice.kind {
                Kind::Update => s.notices_updates,
                Kind::Album => s.notices_albums,
            };
        let hour = ((stats::now() as i64 + self.utc_offset).rem_euclid(86_400) / 3600) as i32;
        let quiet = s.notices_quiet && mail::quiet(hour, s.notices_from, s.notices_to);
        // With Koda in front the bell is enough.
        if !wanted || quiet || self.in_view() {
            return;
        }
        #[cfg(windows)]
        platform::toast(&notice.id, &notice.title, &notice.text, notice.kind == Kind::Update, s.notices_sound, |id, action| {
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.mail_answered(&id, &action)));
        });
        #[cfg(target_os = "android")]
        android::post_notice(&notice.id, notice.kind.name(), &notice.title, &notice.text);
    }

    fn in_view(&self) -> bool {
        // The bridge knows whether Koda is on screen and keeps quiet then.
        #[cfg(target_os = "android")]
        return false;
        #[cfg(not(target_os = "android"))]
        self.ui().is_some_and(|ui| ui.window().is_visible() && !ui.window().is_minimized() && ui.get_focused())
    }

    /// The system's notice was pressed, or one of its buttons.
    pub(crate) fn mail_answered(&mut self, id: &str, action: &str) {
        if action == "later" {
            return;
        }
        #[cfg(not(target_os = "android"))]
        {
            self.show_main();
            if let Some(ui) = self.ui() {
                platform::bring_to_front(ui.window());
            }
        }
        self.mail_open(id);
    }

    /// Goes to what a notice is about; to the panel, if it is no longer there.
    pub(crate) fn mail_open(&mut self, id: &str) {
        let Some(notice) = self.mail.notices.iter_mut().find(|n| n.id == id) else {
            // Told by the phone while Koda was closed: the version is looked for now.
            if id.starts_with("update:") {
                self.open_updates();
                self.check_updates(false);
            }
            return;
        };
        notice.read = true;
        let (kind, target) = (notice.kind, notice.target.clone());
        self.mail.save();
        self.push_mail();
        match (kind, target) {
            (Kind::Update, _) => {
                self.open_updates();
                if self.update_info.is_none() {
                    self.check_updates(false);
                }
            }
            (_, Some(target)) => {
                self.uncover();
                self.card_target_action(target, None, "open");
            }
            _ => {}
        }
    }

    fn open_updates(&mut self) {
        self.uncover();
        if let Some(ui) = self.ui() {
            ui.set_settings_tab(7);
        }
        self.go(View::Settings);
    }

    pub(crate) fn mail_action(&mut self, id: &str, action: &str) {
        match action {
            "open" => self.mail_open(id),
            "remove" => {
                self.mail.notices.retain(|n| n.id != id);
                self.mail.save();
                self.push_mail();
            }
            _ => {
                if let Some(target) = self.mail.notices.iter().find(|n| n.id == id).and_then(|n| n.target.clone()) {
                    self.card_target_action(target, None, action);
                }
            }
        }
    }

    /// The panel closed: what was on it has been seen.
    pub(crate) fn mail_seen(&mut self) {
        if self.mail.read_all() {
            self.mail.save();
            self.push_mail();
        }
    }

    pub(crate) fn mail_clear(&mut self) {
        self.mail.notices.clear();
        self.mail.save();
        self.push_mail();
    }

    pub(crate) fn push_mail(&mut self) {
        let Some(ui) = self.ui() else { return };
        let now = stats::now();
        let notices = self.mail.notices.clone();
        let rows: Vec<Mail> = notices
            .iter()
            .map(|n| {
                let art = n.image.as_ref().and_then(|url| self.art_for(&format!("u:{url}"), &ArtSource::Url(url.clone())));
                Mail {
                    id: n.id.as_str().into(),
                    kind: n.kind.name().into(),
                    title: n.title.as_str().into(),
                    text: n.text.as_str().into(),
                    when: ago(now.saturating_sub(n.at)).into(),
                    has_cover: art.is_some(),
                    cover: art.unwrap_or_default(),
                    unread: !n.read,
                }
            })
            .collect();
        ui.set_mail(ModelRc::new(VecModel::from(rows)));
        ui.set_mail_unread(self.mail.unread() as i32);
    }

    /// A cover of a notice arrived.
    pub(crate) fn mail_art(&mut self, key: &str) {
        if key.strip_prefix("u:").is_some_and(|url| self.mail.notices.iter().any(|n| n.image.as_deref() == Some(url))) {
            self.push_mail();
        }
    }

    pub(crate) fn push_mail_settings(&self) {
        let Some(ui) = self.ui() else { return };
        let s = &self.settings;
        ui.set_notices(s.notices);
        ui.set_notices_updates(s.notices_updates);
        ui.set_notices_albums(s.notices_albums);
        ui.set_notices_sound(s.notices_sound);
        ui.set_notices_hide(s.notices_hide);
        ui.set_notices_quiet(s.notices_quiet);
        ui.set_notices_from(s.notices_from);
        ui.set_notices_to(s.notices_to);
        // The phone also looks for a new version once a day with Koda closed; off means off.
        #[cfg(target_os = "android")]
        android::notice_settings(s.notices && s.notices_updates && s.update_auto, s.notices_sound, s.notices_hide, if s.notices_quiet { (s.notices_from, s.notices_to) } else { (0, 0) });
    }

    /// True when the key was one of these.
    pub(crate) fn mail_setting(&mut self, key: &str, value: bool) -> bool {
        let s = &mut self.settings;
        let field = match key {
            "notices" => &mut s.notices,
            "notices-updates" => &mut s.notices_updates,
            "notices-albums" => &mut s.notices_albums,
            "notices-sound" => &mut s.notices_sound,
            "notices-hide" => &mut s.notices_hide,
            "notices-quiet" => &mut s.notices_quiet,
            _ => return false,
        };
        *field = value;
        true
    }
}
