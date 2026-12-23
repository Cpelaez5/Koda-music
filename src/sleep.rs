//! Sleep timer: stops the music after a while, or when the song ends. The last seconds fade out,
//! so silence does not wake anyone up.

use std::time::{Duration, Instant};

use super::*;

/// The choices, in the order the queue panel shows them. `None` minutes: at the end of the song.
const CHOICES: [(&str, Option<u64>); 6] =
    [("15 minutos", Some(15)), ("30 minutos", Some(30)), ("45 minutos", Some(45)), ("1 hora", Some(60)), ("2 horas", Some(120)), ("Al terminar la canción", None)];
const FADE: Duration = Duration::from_secs(12);

pub(crate) struct Sleep {
    choice: usize,
    /// `None`: when the song ends.
    until: Option<Instant>,
}

/// "Se apaga en 23 min".
fn left(rest: Duration) -> String {
    match rest.as_secs() {
        s if s < 60 => "Se apaga en menos de 1 min".into(),
        s => format!("Se apaga en {}", stats::duration(s as f64)),
    }
}

impl App {
    /// `choice` 0 turns it off.
    pub(crate) fn set_sleep(&mut self, choice: i32) {
        let fading = self.sleep_level() < 1.0;
        self.sleep = usize::try_from(choice - 1).ok().and_then(|i| CHOICES.get(i).map(|c| (i, c.1))).map(|(i, minutes)| Sleep {
            choice: i + 1,
            until: minutes.map(|m| Instant::now() + Duration::from_secs(m * 60)),
        });
        if fading {
            self.sleep_volume(1.0);
        }
        if self.sleep.is_some() {
            self.sleep_timer.start(TimerMode::Repeated, Duration::from_millis(500), || with_app(App::sleep_tick));
        } else {
            self.sleep_timer.stop();
        }
        // The next song is not prepared when this one is the last (and it is again otherwise).
        if let Some(index) = self.index {
            self.preload_after(index);
        }
        self.push_sleep();
    }

    pub(crate) fn sleeps_after_song(&self) -> bool {
        self.sleep.as_ref().is_some_and(|s| s.until.is_none())
    }

    pub(crate) fn push_sleep(&self) {
        let Some(ui) = self.ui() else { return };
        let off = if self.sleep.is_some() { "Cancelar" } else { "Apagar la música" };
        ui.set_sleep_options(strings(std::iter::once(off).chain(CHOICES.iter().map(|c| c.0)).map(String::from)));
        ui.set_sleep_choice(self.sleep.as_ref().map_or(0, |s| s.choice as i32));
        ui.set_sleep_text(match &self.sleep {
            None => SharedString::new(),
            Some(Sleep { until: None, .. }) => "Se apaga al terminar la canción".into(),
            Some(Sleep { until: Some(at), .. }) => left(at.saturating_duration_since(Instant::now())).into(),
        });
    }

    fn sleep_level(&self) -> f32 {
        match self.sleep.as_ref().and_then(|s| s.until) {
            Some(at) => (at.saturating_duration_since(Instant::now()).as_secs_f32() / FADE.as_secs_f32()).min(1.0),
            None => 1.0,
        }
    }

    fn sleep_volume(&self, level: f32) {
        self.engine.send(Command::Volume(self.output_volume(self.settings.volume) * self.duck_level * level));
    }

    fn sleep_tick(&mut self) {
        let level = self.sleep_level();
        if level <= 0.0 {
            self.engine.send(Command::Pause);
            self.sleep = None;
            self.sleep_timer.stop();
            // Back to the usual volume once it is quiet, for the next time.
            Timer::single_shot(Duration::from_millis(400), || with_app(|app| app.sleep_volume(1.0)));
        } else if level < 1.0 {
            self.sleep_volume(level);
        }
        self.push_sleep();
    }

    /// The song ended and the timer was waiting for that.
    pub(crate) fn sleep_now(&mut self) {
        self.sleep = None;
        self.sleep_timer.stop();
        self.push_sleep();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_says_how_long_is_left() {
        assert_eq!(left(Duration::from_secs(1380)), "Se apaga en 23 min");
        assert_eq!(left(Duration::from_secs(20)), "Se apaga en menos de 1 min");
        assert_eq!(left(Duration::from_secs(3600)), "Se apaga en 1 h");
    }
}
