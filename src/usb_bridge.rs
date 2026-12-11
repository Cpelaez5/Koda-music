//! Koda Connect over USB. While remote control is on, `adb reverse` maps each plugged-in phone's
//! `localhost:<port>` to this PC's Connect server. The phone then reaches Koda without any network:
//! it works with a VPN that blocks the LAN, on isolated Wi-Fi, or with no Wi-Fi at all. The phone
//! needs USB debugging on, and the PC needs `adb` (Android platform-tools). Koda does not ship adb;
//! it uses one it finds, and without one this does nothing.
//!
//! Security is unchanged: the tunnel only carries the same paired, encrypted RPCs as the LAN.

use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub struct UsbBridge {
    stop: Arc<AtomicBool>,
    phones: Arc<Mutex<Vec<String>>>,
}

impl UsbBridge {
    /// Starts watching for phones; `None` when there is no adb on this PC. `changed` runs (on the
    /// watcher thread) whenever the set of tunnelled phones changes.
    pub fn start(port: u16, changed: impl Fn() + Send + 'static) -> Option<Self> {
        let adb = find_adb()?;
        let stop = Arc::new(AtomicBool::new(false));
        let phones = Arc::new(Mutex::new(Vec::new()));
        let (stop_w, phones_w) = (stop.clone(), phones.clone());
        std::thread::Builder::new()
            .name("koda-usb-bridge".into())
            .spawn(move || {
                let mut tunnelled: HashSet<String> = HashSet::new();
                while !stop_w.load(Ordering::Relaxed) {
                    let devices = list_devices(&adb);
                    // Forget unplugged phones; tunnel new ones (each reconnect needs it again).
                    tunnelled.retain(|serial| devices.iter().any(|(s, _)| s == serial));
                    for (serial, _) in &devices {
                        if !tunnelled.contains(serial) && reverse(&adb, serial, port) {
                            tunnelled.insert(serial.clone());
                        }
                    }
                    let mut now: Vec<String> = devices
                        .iter()
                        .filter(|(s, _)| tunnelled.contains(s))
                        .map(|(_, model)| model.clone())
                        .collect();
                    now.sort();
                    let differs = phones_w.lock().map(|mut g| {
                        let differs = *g != now;
                        *g = now;
                        differs
                    });
                    if differs.unwrap_or(false) {
                        changed();
                    }
                    for _ in 0..15 {
                        if stop_w.load(Ordering::Relaxed) {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(200));
                    }
                }
                for serial in &tunnelled {
                    let _ = run(&adb, &["-s", serial, "reverse", "--remove", &format!("tcp:{port}")]);
                }
            })
            .ok()?;
        Some(Self { stop, phones })
    }

    /// The models of the phones connected over USB right now.
    pub fn phones(&self) -> Vec<String> {
        self.phones.lock().map(|g| g.clone()).unwrap_or_default()
    }
}

impl Drop for UsbBridge {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

fn find_adb() -> Option<PathBuf> {
    let exe = if cfg!(windows) { "adb.exe" } else { "adb" };
    let mut candidates: Vec<PathBuf> = ["ANDROID_HOME", "ANDROID_SDK_ROOT"]
        .iter()
        .filter_map(|var| std::env::var_os(var))
        .map(|sdk| PathBuf::from(sdk).join("platform-tools").join(exe))
        .collect();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        candidates.push(PathBuf::from(local).join("Android").join("Sdk").join("platform-tools").join(exe));
    }
    if let Some(path) = std::env::var_os("PATH") {
        candidates.extend(std::env::split_paths(&path).map(|dir| dir.join(exe)));
    }
    candidates.into_iter().find(|p| p.is_file())
}

fn run(adb: &PathBuf, args: &[&str]) -> Option<String> {
    let mut cmd = Command::new(adb);
    cmd.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    let out = cmd.output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Phones that adb can talk to (USB debugging allowed): `(serial, model)`.
fn list_devices(adb: &PathBuf) -> Vec<(String, String)> {
    run(adb, &["devices", "-l"]).map(|out| parse_devices(&out)).unwrap_or_default()
}

fn parse_devices(out: &str) -> Vec<(String, String)> {
    out.lines()
        .skip(1)
        .filter_map(|line| {
            let mut parts = line.split_whitespace();
            let serial = parts.next()?;
            if parts.next()? != "device" {
                return None; // "unauthorized", "offline"…
            }
            let model = line
                .split_whitespace()
                .find_map(|kv| kv.strip_prefix("model:"))
                .map(|m| m.replace('_', " "))
                .unwrap_or_else(|| serial.to_string());
            Some((serial.to_string(), model))
        })
        .collect()
}

fn reverse(adb: &PathBuf, serial: &str, port: u16) -> bool {
    let spec = format!("tcp:{port}");
    run(adb, &["-s", serial, "reverse", &spec, &spec]).is_some()
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_authorized_phones_count() {
        let out = "List of devices attached\n\
                   7f3a2b1c       device usb:1-1 product:creek model:Redmi_15_4G device:creek transport_id:3\n\
                   emulator-5554  offline\n\
                   R58N12345      unauthorized usb:1-2 transport_id:4\n\n";
        assert_eq!(super::parse_devices(out), vec![("7f3a2b1c".to_string(), "Redmi 15 4G".to_string())]);
        assert!(super::parse_devices("List of devices attached\n\n").is_empty());
    }
}
