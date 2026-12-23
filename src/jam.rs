//! Listening together: everyone plays the song from their own source and only data travels (which
//! song, at which second). Here is what decides how to stay together and whose song comes next; it
//! knows nothing about the network or the window. The plan is in `docs/PLAN-JAM-RADIO.md`.

use std::collections::VecDeque;

/// How far another device's clock is from this one, from questions and answers. The fastest answer
/// is the one that says it best: a slow one spent its time in the network, nobody knows which way.
#[derive(Default)]
pub struct ClockOffset {
    /// (how long the answer took, difference), in seconds.
    samples: VecDeque<(f64, f64)>,
}

impl ClockOffset {
    const KEPT: usize = 10;

    /// Asked at `sent` and answered at `received` (this clock); the other one said `theirs`.
    pub fn heard(&mut self, sent: f64, theirs: f64, received: f64) {
        let took = received - sent;
        if !(0.0..5.0).contains(&took) || !theirs.is_finite() {
            return;
        }
        if self.samples.len() == Self::KEPT {
            self.samples.pop_front();
        }
        self.samples.push_back((took, theirs - (sent + took / 2.0)));
    }

    /// The other device's time when this one's is `now`. `None` before the first answer.
    pub fn theirs(&self, now: f64) -> Option<f64> {
        self.samples.iter().min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, difference)| now + difference)
    }
}

/// Where the song is, said once and true until something changes: at the host's time `at` it was
/// at `position`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub at: f64,
    pub position: f64,
    pub playing: bool,
}

impl Anchor {
    pub fn position_at(&self, host_now: f64) -> f64 {
        if self.playing { self.position + (host_now - self.at) } else { self.position }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Correction {
    /// Play at this speed (1.0: as it is).
    Speed(f64),
    /// Too far to catch up unnoticed.
    Jump,
}

/// Keeps this device with the others.
#[derive(Default)]
pub struct Keeper {
    correcting: bool,
}

impl Keeper {
    /// Nobody hears less than this.
    const START: f64 = 0.040;
    /// Once at it, goes on until here: otherwise it would come and go around the limit.
    const DONE: f64 = 0.012;
    const JUMP: f64 = 1.0;
    /// One per cent: neither the tempo nor the pitch gives it away.
    const NUDGE: f64 = 0.01;

    /// `ahead`: how many seconds this device is in front of where it should be.
    pub fn correct(&mut self, ahead: f64) -> Correction {
        let far = ahead.abs();
        if far > Self::JUMP {
            self.correcting = false;
            return Correction::Jump;
        }
        self.correcting = far > if self.correcting { Self::DONE } else { Self::START };
        Correction::Speed(match self.correcting {
            true if ahead > 0.0 => 1.0 - Self::NUDGE,
            true => 1.0 + Self::NUDGE,
            false => 1.0,
        })
    }
}

/// The order in which waiting songs play when people take turns: one of each person, in the order
/// they first added, then the second of each, and so on. `who` says who added each song, in order
/// of arrival; `last` is whose song is playing, who goes to the back. Returns positions in `who`.
pub fn turns(who: &[&str], last: Option<&str>) -> Vec<usize> {
    let mut people: Vec<&str> = Vec::new();
    let mut rounds: Vec<(usize, usize, usize)> = Vec::with_capacity(who.len());
    let mut added: Vec<usize> = Vec::new();
    for (i, person) in who.iter().enumerate() {
        let seat = people.iter().position(|p| p == person).unwrap_or_else(|| {
            people.push(person);
            added.push(0);
            people.len() - 1
        });
        rounds.push((added[seat], seat, i));
        added[seat] += 1;
    }
    let playing = last.and_then(|l| people.iter().position(|p| *p == l));
    rounds.sort_by_key(|&(round, seat, _)| (round, Some(seat) == playing, seat));
    rounds.into_iter().map(|(_, _, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fastest_answer_sets_the_clock() {
        let mut clock = ClockOffset::default();
        assert_eq!(clock.theirs(1.0), None);
        // The other one is 100 s ahead. A slow answer held up on the way back is 0.2 s off.
        clock.heard(10.0, 110.05, 10.5);
        clock.heard(20.0, 120.005, 20.01);
        assert!((clock.theirs(30.0).unwrap() - 130.0).abs() < 1e-9);
        // Nonsense changes nothing.
        clock.heard(30.0, f64::NAN, 30.001);
        clock.heard(31.0, 500.0, 30.0);
        assert!((clock.theirs(30.0).unwrap() - 130.0).abs() < 1e-9);
    }

    #[test]
    fn a_paused_song_stays_where_it_is() {
        let mut anchor = Anchor { at: 100.0, position: 42.0, playing: true };
        assert_eq!(anchor.position_at(103.5), 45.5);
        anchor.playing = false;
        assert_eq!(anchor.position_at(103.5), 42.0);
    }

    /// Someone half a second behind catches up without a jump and then stays put.
    #[test]
    fn a_late_device_catches_up_and_settles() {
        let mut keeper = Keeper::default();
        assert_eq!(keeper.correct(0.03), Correction::Speed(1.0));
        assert_eq!(keeper.correct(-3.0), Correction::Jump);
        let mut ahead = -0.5;
        let mut seconds = 0;
        while let Correction::Speed(speed) = keeper.correct(ahead) {
            if speed == 1.0 {
                break;
            }
            ahead += speed - 1.0;
            seconds += 1;
            assert!(seconds < 60, "never settles");
        }
        assert!(ahead.abs() <= Keeper::START, "{ahead}");
    }

    #[test]
    fn people_take_turns() {
        assert_eq!(turns(&["ana", "ana", "ana", "luis", "eva"], None), [0, 3, 4, 1, 2]);
        // Ana's song is playing: the others go first.
        assert_eq!(turns(&["ana", "ana", "luis"], Some("ana")), [2, 0, 1]);
        assert_eq!(turns(&[], Some("ana")), Vec::<usize>::new());
    }
}
