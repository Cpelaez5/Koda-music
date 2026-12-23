//! Windows: signing in to YouTube Music on Google's own page.
//!
//! The page opens in a separate process (this same exe with `ARG`) that owns a small WebView2
//! window: WebView2 never mixes with Slint's event loop, and the browser profile is a fresh
//! folder that is deleted afterwards. That matters twice:
//! - every sign-in starts clean (no other Google account half-remembered);
//! - nothing keeps using the session once Koda has it, which would make Google rotate the
//!   cookies and invalidate Koda's copy.
//!
//! The password is typed into accounts.google.com and stays there: the helper only reads the
//! session cookies of music.youtube.com once the page lands there signed in, and hands them to
//! Koda through its standard output (a private pipe), never through a file.
//!
//! The window title always shows the site being displayed, like an address bar the page can't
//! fake, so the user can check it really is Google.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// `zuno-vlc.exe --koda-google-login <profile dir>` runs the sign-in window.
pub const ARG: &str = "--koda-google-login";

const LOGIN_URL: &str = "https://accounts.google.com/ServiceLogin?service=youtube&continue=https%3A%2F%2Fmusic.youtube.com%2F";
const MUSIC_URL: &str = "https://music.youtube.com";
/// The session cookies YouTube signs requests with: present only once signed in.
const AUTH_COOKIES: &[&str] = &["SAPISID", "__Secure-3PAPISID", "__Secure-1PAPISID"];
/// The helper's exit code when WebView2 can't start (0 signed in, 1 closed by the user).
const WEBVIEW_FAILED: i32 = 3;
const PREFIX: &str = "KODA-SESSION:";

/// Opens the sign-in window and waits for it. `Ok(Some(cookie))` once signed in, `Ok(None)` when
/// the user closed the window.
pub fn sign_in() -> Result<Option<String>, String> {
    remove_stale_profiles();
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let nonce: u64 = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let profile = crate::paths::cache().join("login").join(format!("{nonce:016x}"));
    std::fs::create_dir_all(&profile).map_err(|e| e.to_string())?;
    let output = Command::new(exe)
        .arg(ARG)
        .arg(&profile)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .output()
        .map_err(|e| format!("No se pudo abrir el inicio de sesión: {e}"));
    remove_profile(&profile);
    let output = output?;
    match output.status.code() {
        Some(0 | 1) => {}
        Some(WEBVIEW_FAILED) => return Err("No se pudo abrir la página de Google: falta «Microsoft Edge WebView2» o está dañado. Instálalo desde la web de Microsoft y vuelve a intentarlo".into()),
        code => return Err(format!("La ventana de inicio de sesión se cerró por un error ({})", code.map_or("sin código".into(), |c| c.to_string()))),
    }
    let text = String::from_utf8_lossy(&output.stdout);
    Ok(text.lines().find_map(|line| line.strip_prefix(PREFIX)).map(str::to_string).filter(|c| !c.is_empty()))
}

/// Browser profiles a previous sign-in couldn't delete (WebView2 still held them, or Koda was
/// closed meanwhile): they hold a Google session, so they go as soon as possible.
pub fn remove_stale_profiles() {
    let root = crate::paths::cache().join("login");
    let Ok(entries) = std::fs::read_dir(&root) else { return };
    for entry in entries.flatten() {
        let _ = std::fs::remove_dir_all(entry.path());
    }
}

/// WebView2's helper processes can hold the folder for a moment after the window closes.
fn remove_profile(profile: &Path) {
    for _ in 0..20 {
        if std::fs::remove_dir_all(profile).is_ok() || !profile.exists() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
}

/// The cookie header for music.youtube.com, when they show a signed-in session.
fn session_cookie(cookies: &[(String, String)]) -> Option<String> {
    cookies.iter().any(|(name, _)| AUTH_COOKIES.contains(&name.as_str())).then(|| {
        cookies.iter().map(|(name, value)| format!("{name}={value}")).collect::<Vec<_>>().join("; ")
    })
}

fn host_of(url: &str) -> String {
    url.split("://").nth(1).and_then(|rest| rest.split(['/', '?', '#']).next()).unwrap_or("").to_string()
}

/// The helper process: the window itself. Never returns.
pub fn run_window(profile: PathBuf) -> ! {
    use std::time::{Duration, Instant};
    use tao::event::{Event, StartCause, WindowEvent};
    use tao::event_loop::{ControlFlow, EventLoopBuilder};
    use tao::window::WindowBuilder;
    use wry::{WebContext, WebViewBuilder};

    enum Shown {
        Page(String),
    }
    let event_loop = EventLoopBuilder::<Shown>::with_user_event().build();
    let proxy = event_loop.create_proxy();
    let window = match WindowBuilder::new()
        .with_title("Iniciar sesión con Google · accounts.google.com")
        .with_inner_size(tao::dpi::LogicalSize::new(480.0, 720.0))
        .build(&event_loop)
    {
        Ok(window) => window,
        Err(_) => std::process::exit(2),
    };
    let mut context = WebContext::new(Some(profile));
    let webview = match WebViewBuilder::new_with_web_context(&mut context)
        .with_url(LOGIN_URL)
        // Plain http could be tampered with on the way: only https pages.
        .with_navigation_handler(|url| url.starts_with("https://") || url == "about:blank")
        .with_on_page_load_handler(move |_, url| {
            let _ = proxy.send_event(Shown::Page(url));
        })
        .build(&window)
    {
        Ok(webview) => webview,
        Err(_) => std::process::exit(WEBVIEW_FAILED),
    };

    // Google sometimes leaves a new session on another YouTube page: Koda goes on by itself.
    let mut sent_to_music = false;
    event_loop.run(move |event, _, flow| {
        *flow = ControlFlow::WaitUntil(Instant::now() + Duration::from_millis(700));
        match event {
            Event::UserEvent(Shown::Page(url)) => {
                window.set_title(&format!("Iniciar sesión con Google · {}", host_of(&url)));
            }
            Event::NewEvents(StartCause::ResumeTimeReached { .. }) => {
                let host = webview.url().map(|url| host_of(&url)).unwrap_or_default();
                if matches!(host.as_str(), "www.youtube.com" | "m.youtube.com" | "myaccount.google.com") && !sent_to_music {
                    sent_to_music = true;
                    let _ = webview.load_url(MUSIC_URL);
                }
                if host != "music.youtube.com" {
                    return;
                }
                let Ok(cookies) = webview.cookies_for_url(MUSIC_URL) else { return };
                let pairs: Vec<(String, String)> =
                    cookies.iter().map(|c| (c.name().to_string(), c.value().to_string())).collect();
                if let Some(cookie) = session_cookie(&pairs) {
                    use std::io::Write as _;
                    let mut out = std::io::stdout().lock();
                    let _ = writeln!(out, "{PREFIX}{cookie}");
                    let _ = out.flush();
                    std::process::exit(0);
                }
            }
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => std::process::exit(1),
            _ => {}
        }
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_a_signed_in_session_is_taken() {
        let pair = |n: &str, v: &str| (n.to_string(), v.to_string());
        assert_eq!(super::session_cookie(&[pair("YSC", "a"), pair("VISITOR_INFO1_LIVE", "b")]), None, "signed out");
        assert_eq!(
            super::session_cookie(&[pair("YSC", "a"), pair("SAPISID", "s")]).as_deref(),
            Some("YSC=a; SAPISID=s")
        );
        assert_eq!(super::host_of("https://music.youtube.com/?cbrd=1"), "music.youtube.com");
        assert_eq!(super::host_of("https://accounts.google.com/v3/signin"), "accounts.google.com");
        assert_eq!(super::host_of("about:blank"), "");
    }
}
