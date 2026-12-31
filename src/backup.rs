//! A copy of what the user made in Koda (lists, history, followed artists, settings) in one file.
//! Accounts and paired devices never go in it. A copy to restore waits in a file and takes its
//! place the next time Koda opens, before anything is read: a running Koda would write over it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// The files of the config folder that go in. `connect.json` holds keys and `downloads.json`
/// paths that mean nothing elsewhere: they stay out.
const FILES: [&str; 5] = ["settings.json", "playlists.json", "history.jsonl", "artists.json", "artist-channels.json"];
/// Settings that belong to this computer, not to the user.
const OF_THIS_DEVICE: [&str; 13] = [
    "guide", "library_roots", "last_dir", "output_device", "voice_mic", "island_custom", "mini_position", "connect_enabled", "connect_usb",
    "update_skipped", "update_last_check", "ytm_last_sync", "last_output",
];
const VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct Copy {
    koda: u32,
    files: std::collections::BTreeMap<String, String>,
}

fn waiting(config: &Path) -> PathBuf {
    config.join("restaurar.koda")
}

fn without_device(settings: &str) -> Option<String> {
    let mut map: Map<String, Value> = serde_json::from_str(settings).ok()?;
    map.retain(|key, _| !OF_THIS_DEVICE.contains(&key.as_str()));
    serde_json::to_string(&map).ok()
}

/// Writes the copy to `to`.
pub fn save(config: &Path, to: &Path) -> Result<(), String> {
    std::fs::write(to, text(config)?).map_err(|e| e.to_string())
}

/// The copy itself.
pub fn text(config: &Path) -> Result<String, String> {
    let mut files = std::collections::BTreeMap::new();
    for name in FILES {
        let Ok(text) = std::fs::read_to_string(config.join(name)) else { continue };
        let text = if name == "settings.json" { without_device(&text).unwrap_or_default() } else { text };
        files.insert(name.to_string(), text);
    }
    serde_json::to_string(&Copy { koda: VERSION, files }).map_err(|e| e.to_string())
}

fn read(from: &Path) -> Result<Copy, String> {
    parse(&std::fs::read(from).map_err(|e| e.to_string())?)
}

fn parse(bytes: &[u8]) -> Result<Copy, String> {
    let copy: Copy = serde_json::from_slice(bytes).map_err(|_| "ese archivo no es una copia de Koda".to_string())?;
    if copy.koda > VERSION {
        return Err("esa copia es de un Koda más nuevo; actualiza primero".into());
    }
    // Damaged lists or settings would be read as empty ones.
    for name in FILES.iter().filter(|n| n.ends_with(".json")) {
        if copy.files.get(*name).is_some_and(|text| serde_json::from_str::<Value>(text).is_err()) {
            return Err("la copia está dañada".into());
        }
    }
    Ok(copy)
}

/// One of the files of a copy.
pub fn part(text: &str, name: &str) -> Option<String> {
    parse(text.as_bytes()).ok()?.files.remove(name)
}

/// Leaves only the settings of a copy ready for the next start. `false`: it has none. The volume
/// stays as it is here: another device's could leave this one silent.
pub fn prepare_settings(config: &Path, text: &str) -> bool {
    let map = |text: String| serde_json::from_str::<Map<String, Value>>(&text).ok();
    let Some(mut settings) = part(text, "settings.json").and_then(map) else { return false };
    let here = std::fs::read_to_string(config.join("settings.json")).ok().and_then(map).unwrap_or_default();
    match here.get("volume") {
        Some(volume) => drop(settings.insert("volume".into(), volume.clone())),
        None => drop(settings.remove("volume")),
    }
    let Ok(settings) = serde_json::to_string(&settings) else { return false };
    let only = Copy { koda: VERSION, files: [("settings.json".to_string(), settings)].into() };
    serde_json::to_vec(&only).is_ok_and(|json| std::fs::write(waiting(config), json).is_ok())
}

/// Checks a copy and leaves it ready for the next start.
pub fn prepare(config: &Path, from: &Path) -> Result<(), String> {
    read(from)?;
    std::fs::copy(from, waiting(config)).map(|_| ()).map_err(|e| e.to_string())
}

/// At the start, before reading anything: puts a waiting copy in place. What was there is kept in
/// "antes-de-restaurar.koda", which can be restored in turn.
pub fn apply(config: &Path) {
    let pending = waiting(config);
    if !pending.exists() {
        return;
    }
    let done = (|| -> Result<(), String> {
        let copy = read(&pending)?;
        save(config, &config.join("antes-de-restaurar.koda"))?;
        for name in FILES {
            let Some(text) = copy.files.get(name) else { continue };
            let path = config.join(name);
            let text = if name == "settings.json" { merged(text, &path) } else { text.clone() };
            // Whole or not at all: a cut write would lose the lists.
            let part = config.join(format!("{name}.part"));
            std::fs::write(&part, text).and_then(|()| std::fs::rename(&part, &path)).map_err(|e| e.to_string())?;
        }
        Ok(())
    })();
    if let Err(error) = done {
        eprintln!("restore: {error}");
    }
    let _ = std::fs::remove_file(&pending);
}

/// The copy's settings, with this device's own ones as they are.
fn merged(copy: &str, current: &Path) -> String {
    let mut map: Map<String, Value> = serde_json::from_str(copy).unwrap_or_default();
    let here: Map<String, Value> = std::fs::read_to_string(current).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    for key in OF_THIS_DEVICE {
        match here.get(key) {
            Some(value) => drop(map.insert(key.into(), value.clone())),
            None => drop(map.remove(key)),
        }
    }
    serde_json::to_string_pretty(&map).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_copy_comes_back_whole_and_without_secrets() {
        let root = std::env::temp_dir().join(format!("koda-backup-{}", std::process::id()));
        let (a, b) = (root.join("a"), root.join("b"));
        for dir in [&a, &b] {
            std::fs::create_dir_all(dir).unwrap();
        }
        std::fs::write(a.join("settings.json"), r#"{"volume":40.0,"output_device":"A"}"#).unwrap();
        std::fs::write(a.join("playlists.json"), r#"[{"name":"ñandú"}]"#).unwrap();
        std::fs::write(a.join("connect.json"), r#"{"key":"SECRET"}"#).unwrap();
        std::fs::write(b.join("settings.json"), r#"{"volume":90.0,"output_device":"B"}"#).unwrap();
        std::fs::write(b.join("playlists.json"), "[]").unwrap();
        let file = root.join("copia.koda");
        save(&a, &file).unwrap();
        assert!(!std::fs::read_to_string(&file).unwrap().contains("SECRET"));

        prepare(&b, &file).unwrap();
        assert_eq!(std::fs::read_to_string(b.join("playlists.json")).unwrap(), "[]", "nothing changes until the next start");
        apply(&b);
        assert_eq!(std::fs::read_to_string(b.join("playlists.json")).unwrap(), r#"[{"name":"ñandú"}]"#);
        let settings: Value = serde_json::from_str(&std::fs::read_to_string(b.join("settings.json")).unwrap()).unwrap();
        assert_eq!((settings["volume"].as_f64(), settings["output_device"].as_str()), (Some(40.0), Some("B")));
        assert!(!waiting(&b).exists());

        // And back to how it was.
        prepare(&b, &b.join("antes-de-restaurar.koda")).unwrap();
        apply(&b);
        assert_eq!(std::fs::read_to_string(b.join("playlists.json")).unwrap(), "[]");

        // Only the settings, and not the volume.
        std::fs::write(b.join("settings.json"), r#"{"volume":70.0,"theme":"b"}"#).unwrap();
        assert!(prepare_settings(&b, r#"{"koda":1,"files":{"settings.json":"{\"volume\":0.0,\"theme\":\"a\"}","playlists.json":"[1]"}}"#));
        apply(&b);
        let settings: Value = serde_json::from_str(&std::fs::read_to_string(b.join("settings.json")).unwrap()).unwrap();
        assert_eq!((settings["volume"].as_f64(), settings["theme"].as_str()), (Some(70.0), Some("a")));
        assert_eq!(std::fs::read_to_string(b.join("playlists.json")).unwrap(), "[]");
        assert!(!prepare_settings(&b, r#"{"koda":1,"files":{}}"#));

        std::fs::write(&file, "not a copy").unwrap();
        assert!(prepare(&b, &file).is_err());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
