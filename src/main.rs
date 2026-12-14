#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> Result<(), slint::PlatformError> {
    // The YouTube Music sign-in window runs as its own process (see google_login.rs).
    #[cfg(windows)]
    {
        let mut args = std::env::args_os().skip(1);
        if args.next().is_some_and(|a| a == zuno_vlc::google_login::ARG) {
            if let Some(profile) = args.next() {
                zuno_vlc::google_login::run_window(profile.into());
            }
            return Ok(());
        }
    }
    zuno_vlc::main_desktop()
}
