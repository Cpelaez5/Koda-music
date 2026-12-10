//! Which scene Big Picture shows (src/scenes.rs draws them): one the user picked, or
//! "Automático", which changes scene when the music drops back in after a quieter stretch, or
//! every so often otherwise. A change always dissolves, never cuts.

use crate::scenes::SCENES;
use crate::spectrum::Pulse;

pub const NONE: usize = 0;
pub const AUTO: usize = 1;
/// Órbita, the first scene.
pub const ORBIT: usize = 2;

/// Phones leave Órbita out: its ray-marched solids are too heavy for a phone GPU (about 18 fps
/// even at a blurry size, against 90 without it), so it is not offered there.
pub const SKIPPED: usize = if cfg!(target_os = "android") { 1 } else { 0 };

/// The settings list: none, automatic, then every scene this device shows.
pub fn names() -> Vec<String> {
    ["Ninguno", "Automático"].into_iter().map(String::from).chain(SCENES.iter().skip(SKIPPED).map(|s| s.name.to_string())).collect()
}

/// Values the setting can hold (none, automatic, 2 + any scene).
pub fn count() -> usize {
    2 + SCENES.len()
}

/// Entries in the settings list on this device.
pub fn choices() -> usize {
    count() - SKIPPED
}

/// List position -> setting value.
pub fn setting_from_choice(choice: usize) -> usize {
    if choice >= 2 { (choice + SKIPPED).min(count() - 1) } else { choice }
}

/// Setting value -> list position (a scene this device leaves out shows as "Ninguno").
pub fn choice_from_setting(setting: usize) -> usize {
    match setting {
        s if s >= 2 + SKIPPED => s - SKIPPED,
        s if s >= 2 => NONE,
        s => s,
    }
}

/// Whether this device draws the setting's scene (false for a scene it leaves out).
pub fn shown(setting: usize) -> bool {
    !(setting >= 2 && setting - 2 < SKIPPED)
}

/// Seconds a dissolve between scenes takes.
const DISSOLVE: f32 = 1.6;
/// Automatic: a scene stays at least this long, and at most this long without a drop.
const MIN_STAY: f32 = 10.0;
const MAX_STAY: f32 = 28.0;

#[derive(Default)]
pub struct Director {
    scene: usize,
    previous: Option<usize>,
    /// 0..1 through the dissolve.
    fade: f32,
    /// Seconds on the current scene, and how long the music has been quiet.
    stay: f32,
    quiet: f32,
    seed: u32,
}

/// What to draw this frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shot {
    pub scene: usize,
    /// The scene dissolving away, and how far the new one has come in (0..1).
    pub previous: Option<(usize, f32)>,
}

impl Director {
    /// `choice` is the setting (`NONE`, `AUTO` or 2 + scene); `dt` seconds since the last frame.
    pub fn step(&mut self, choice: usize, dt: f32, pulse: Pulse) -> Shot {
        let wanted = if choice >= 2 { (choice - 2).min(SCENES.len() - 1) } else { self.automatic(dt, pulse) };
        if wanted != self.scene {
            // Never dissolve out of a scene this device hides (Órbita on Android): the director
            // starts on scene 0, and fading out of it would draw it for the whole dissolve.
            self.previous = (self.scene >= SKIPPED).then_some(self.scene);
            self.scene = wanted;
            self.fade = 0.0;
            self.stay = 0.0;
        }
        if self.previous.is_some() {
            self.fade = (self.fade + dt / DISSOLVE).min(1.0);
            if self.fade >= 1.0 {
                self.previous = None;
            }
        }
        // Eased, so the dissolve starts and lands softly.
        let eased = self.fade * self.fade * (3.0 - 2.0 * self.fade);
        Shot { scene: self.scene, previous: self.previous.map(|p| (p, eased)) }
    }

    fn automatic(&mut self, dt: f32, pulse: Pulse) -> usize {
        if self.scene < SKIPPED {
            return SKIPPED;
        }
        self.stay += dt;
        self.quiet = if pulse.energy < 0.25 { self.quiet + dt } else { (self.quiet - dt * 0.5).max(0.0) };
        // A drop: the energy slams back on a kick after more than a second and a half of calm.
        let drop = self.quiet > 1.5 && pulse.kick > 0.99 && pulse.energy > 0.35;
        if self.stay > MIN_STAY && (drop || self.stay > MAX_STAY) {
            self.quiet = 0.0;
            return self.next();
        }
        self.scene
    }

    fn next(&mut self) -> usize {
        // xorshift: any other scene, never the same twice in a row.
        self.seed = if self.seed == 0 { 0x2545_f491 } else { self.seed };
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        let pool = SCENES.len() - SKIPPED;
        SKIPPED + (self.scene - SKIPPED + 1 + self.seed as usize % (pool - 1)) % pool
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn list_positions_and_settings_round_trip() {
        assert_eq!(names().len(), choices());
        for choice in 0..choices() {
            assert_eq!(choice_from_setting(setting_from_choice(choice)), choice);
            assert!(shown(setting_from_choice(choice)));
        }
    }

    #[test]
    fn a_picked_scene_dissolves_in() {
        let mut d = Director::default();
        let calm = Pulse::default();
        assert_eq!(d.step(2, 0.016, calm).scene, 0);
        let shot = d.step(2 + 3, 0.016, calm);
        assert_eq!(shot.scene, 3);
        let (previous, mix) = shot.previous.expect("dissolving");
        assert_eq!(previous, 0);
        assert!(mix < 0.05);
        let later = (0..200).fold(shot, |_, _| d.step(5, 0.016, calm));
        assert_eq!(later.previous, None, "the dissolve ends");
    }

    #[test]
    fn a_hidden_scene_is_never_drawn() {
        let mut d = Director::default();
        let shot = d.step(AUTO, 0.016, Pulse::default());
        assert!(shot.scene >= SKIPPED);
        assert!(shot.previous.is_none_or(|(p, _)| p >= SKIPPED), "dissolving out of a hidden scene");
    }

    #[test]
    fn automatic_changes_on_a_drop_or_after_a_while() {
        let mut d = Director::default();
        let calm = Pulse { energy: 0.1, ..Pulse::default() };
        let hit = Pulse { energy: 0.6, kick: 1.0, ..Pulse::default() };
        let first = d.step(AUTO, 0.1, calm).scene;
        for _ in 0..105 {
            d.step(AUTO, 0.1, calm); // 10.5 s, quiet
        }
        let after_drop = d.step(AUTO, 0.1, hit).scene;
        assert_ne!(after_drop, first, "the drop changes the scene");
        let loud = Pulse { energy: 0.6, ..Pulse::default() };
        let mut changed = false;
        for _ in 0..300 {
            changed |= d.step(AUTO, 0.1, loud).scene != after_drop;
        }
        assert!(changed, "and so does a long stretch without one");
    }
}
