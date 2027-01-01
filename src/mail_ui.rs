//! «Avisos» in the app: the bell, its panel, the system's own notices and what is looked for now
//! and then while Koda is open.

use super::*;
use friends::Word;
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
                            from: None,
                            word: None,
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
            from: None,
            word: None,
            at: stats::now(),
            read: false,
        });
    }

    pub(crate) fn mail_add(&mut self, notice: Notice) {
        if !self.mail.add(notice.clone()) {
            return;
        }
        self.mail.save();
        self.push_mail();
        // Pressed outside while Koda was closed: it was only waiting for this to arrive.
        if self.mail_pressed.take_if(|(id, at)| *id == notice.id || at.elapsed() > PRESSED).is_some_and(|(id, _)| id == notice.id) {
            return self.mail_open(&notice.id);
        }
        let s = &self.settings;
        let wanted = wanted(s, notice.kind);
        let hour = ((stats::now() as i64 + self.utc_offset).rem_euclid(86_400) / 3600) as i32;
        let quiet = s.notices_quiet && mail::quiet(hour, s.notices_from, s.notices_to);
        if !wanted || quiet || self.pals_muted(notice.from.as_deref()) {
            return;
        }
        // With Koda in front the bell is enough, and a word when it comes from someone.
        if self.in_view() {
            if notice.from.is_some() {
                self.notify(notice.title);
            }
            return;
        }
        let text = if notice.kind == Kind::Update { mail::brief(&notice.text) } else { notice.text.clone() };
        #[cfg(windows)]
        platform::toast(&notice.id, &place(&notice), &notice.title, &text, buttons(notice.kind), self.settings.notices_sound, |id, action| {
            let _ = slint::invoke_from_event_loop(move || with_app(|app| app.mail_answered(&id, &action)));
        });
        #[cfg(target_os = "android")]
        android::post_notice(&notice.id, &place(&notice), notice.kind.name(), &notice.title, &text);
    }

    fn in_view(&self) -> bool {
        #[cfg(target_os = "android")]
        return self.in_front;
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
            } else {
                self.mail_pressed = Some((id.into(), Instant::now()));
                self.mail_show();
            }
            return;
        };
        notice.read = true;
        let (kind, target, word) = (notice.kind, notice.target.clone(), notice.word.clone());
        // Entered: it has nothing more to say.
        if kind == Kind::Room && !matches!(word, Some(Word::Shared { .. })) {
            self.mail.notices.retain(|n| n.id != id);
        }
        self.mail.save();
        self.push_mail();
        if let Some(word) = word {
            // Pressed outside Koda, a page opens at once; music never starts on its own.
            return match word {
                Word::Music { .. } | Word::Room { .. } => {
                    self.uncover();
                    self.gift_action(word, "open");
                }
                _ => self.mail_show(),
            };
        }
        match (kind, target) {
            (Kind::Update, _) => {
                self.open_updates();
                if self.update_info.is_none() {
                    self.check_updates(false);
                }
            }
            (Kind::Friend, _) => self.pals_show(),
            (_, Some(target)) => {
                self.uncover();
                self.card_target_action(target, None, "open");
            }
            _ => {}
        }
    }

    fn mail_show(&mut self) {
        if let Some(ui) = self.ui() {
            ui.set_more_open(false);
            ui.set_mail_open(true);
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
            // Pressed here, on the song itself.
            "open" if self.mail.notices.iter().any(|n| n.id == id && matches!(n.word, Some(Word::Song { .. } | Word::List { .. }))) => self.mail_action(id, "play"),
            "open" if self.mail.notices.iter().any(|n| n.id == id && matches!(n.word, Some(Word::Shared { .. }))) => self.mail_action(id, "enter"),
            "reply" => self.reply_open(id),
            "open" if self.mail.notices.iter().any(|n| n.id == id && matches!(n.word, Some(Word::Reply { .. }))) => self.reply_open(id),
            "open" => self.mail_open(id),
            "remove" => {
                self.mail.notices.retain(|n| n.id != id);
                self.mail.save();
                self.push_mail();
            }
            "accept" | "refuse" => {
                if let Some(from) = self.mail.notices.iter().find(|n| n.id == id).and_then(|n| n.from.clone()) {
                    self.pals_action(&from, if action == "accept" { "accept" } else { "remove" });
                }
            }
            "play" | "enqueue" | "save" | "enter" if self.mail.notices.iter().any(|n| n.id == id && n.word.is_some()) => {
                let Some(notice) = self.mail.notices.iter_mut().find(|n| n.id == id) else { return };
                notice.read = true;
                let word = notice.word.clone();
                if notice.kind == Kind::Room {
                    self.mail.notices.retain(|n| n.id != id);
                }
                self.mail.save();
                self.push_mail();
                if let Some(word) = word {
                    self.gift_action(word, action);
                }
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
        #[cfg(windows)]
        platform::forget_toasts();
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
                let photo = n.from.as_ref().and_then(|id| self.pals_face(id));
                Mail {
                    who: match &n.from {
                        // Not a friend any more: the notice still begins with their name.
                        Some(id) => self.pals_friend(id).unwrap_or(&n.title).into(),
                        None => "".into(),
                    },
                    has_photo: photo.is_some(),
                    photo: photo.unwrap_or_default(),
                    list: matches!(n.word, Some(Word::List { .. })),
                    replies: matches!(n.word, Some(Word::Song { .. } | Word::Music { .. } | Word::List { .. } | Word::Reply { .. })),
                    reaction: match n.word {
                        Some(Word::Reply { kind: Some(kind), .. }) => kind.into(),
                        _ => -1,
                    },
                    asks: n.id.starts_with("friend:"),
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
        ui.set_notices_friends(s.notices_friends);
        ui.set_notices_rooms(s.notices_rooms);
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
        #[cfg(target_os = "android")]
        if key == "notices-allow" {
            android::open_notice_settings();
            return true;
        }
        let s = &mut self.settings;
        let field = match key {
            "notices" => &mut s.notices,
            "notices-updates" => &mut s.notices_updates,
            "notices-albums" => &mut s.notices_albums,
            "notices-friends" => &mut s.notices_friends,
            "notices-rooms" => &mut s.notices_rooms,
            "notices-sound" => &mut s.notices_sound,
            "notices-hide" => &mut s.notices_hide,
            "notices-quiet" => &mut s.notices_quiet,
            _ => return false,
        };
        *field = value;
        #[cfg(target_os = "android")]
        self.phone_tell();
        true
    }
}

/// How long a notice that was pressed waits for what it is about.
const PRESSED: Duration = Duration::from_secs(40);

pub(crate) fn wanted(s: &Settings, kind: Kind) -> bool {
    s.notices
        && match kind {
            Kind::Update => s.notices_updates,
            Kind::Album => s.notices_albums,
            Kind::Friend | Kind::Gift => s.notices_friends,
            Kind::Room => s.notices_rooms,
        }
}

/// What Android needs to show it.
#[cfg(target_os = "android")]
pub(crate) fn outside(notice: &Notice) -> serde_json::Value {
    serde_json::json!({"id": notice.id, "place": place(notice), "kind": notice.kind.name(), "title": notice.title, "text": notice.text})
}

/// Two notices with the same place are not both kept by the system: the newest version, the last
/// thing each friend sent.
fn place(notice: &Notice) -> String {
    match (&notice.kind, &notice.from) {
        (Kind::Update, _) => "update".into(),
        (kind, Some(from)) => format!("{}:{}", kind.name(), &from[..from.len().min(16)]),
        _ => notice.id.clone(),
    }
}

#[cfg(windows)]
fn buttons(kind: Kind) -> &'static [(&'static str, &'static str)] {
    match kind {
        Kind::Update => &[("Ver novedades", "open"), ("Más tarde", "later")],
        Kind::Room => &[("Entrar", "open"), ("Ahora no", "later")],
        _ => &[("Ver", "open")],
    }
}
