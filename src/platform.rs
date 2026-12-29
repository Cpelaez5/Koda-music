//! Small Windows helpers: screens, window shape and style, timers, Explorer, disk space and
//! the system accent colour. Nothing here knows about Koda's UI.

/// A rectangle in physical screen pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// The native handle of a shown window.
pub fn hwnd(window: &slint::Window) -> Option<*mut core::ffi::c_void> {
    #[cfg(all(windows, feature = "desktop"))]
    return hwnd_of(window);
    #[cfg(not(all(windows, feature = "desktop")))]
    {
        let _ = window;
        None
    }
}

#[cfg(all(windows, feature = "desktop"))]
fn hwnd_of(window: &slint::Window) -> Option<*mut core::ffi::c_void> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    let handle = window.window_handle();
    let handle = handle.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as *mut core::ffi::c_void),
        _ => None,
    }
}

/// Pixels per logical pixel of the monitor the window is on, straight from Windows. Right after
/// a window is first shown the toolkit's own scale factor can still be 1.0 for a moment, which
/// placed and cut the island for the wrong size on scaled screens.
#[cfg(windows)]
pub fn window_scale(window: &slint::Window) -> f32 {
    use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
    match hwnd(window).map(|hwnd| unsafe { GetDpiForWindow(hwnd) }) {
        Some(dpi) if dpi > 0 => dpi as f32 / 96.0,
        _ => window.scale_factor(),
    }
}

#[cfg(not(windows))]
pub fn window_scale(window: &slint::Window) -> f32 {
    window.scale_factor()
}

/// Work area (screen minus taskbar) of the monitor closest to a point.
#[cfg(windows)]
pub fn work_area_near(x: i32, y: i32) -> Area {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTONEAREST};
    monitor_work_area(unsafe { MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST) })
}

/// Work area of the primary monitor.
#[cfg(windows)]
pub fn primary_work_area() -> Area {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
    monitor_work_area(unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) })
}

#[cfg(windows)]
fn monitor_work_area(monitor: windows_sys::Win32::Graphics::Gdi::HMONITOR) -> Area {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{GetMonitorInfoW, MONITORINFO};
    let empty = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let mut info = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, rcMonitor: empty, rcWork: empty, dwFlags: 0 };
    let ok = unsafe { GetMonitorInfoW(monitor, &mut info) } != 0;
    let r = info.rcWork;
    if ok && r.right > r.left {
        Area { left: r.left, top: r.top, right: r.right, bottom: r.bottom }
    } else {
        Area { left: 0, top: 0, right: 1920, bottom: 1040 }
    }
}

#[cfg(not(windows))]
pub fn work_area_near(_x: i32, _y: i32) -> Area {
    Area { left: 0, top: 0, right: 1920, bottom: 1040 }
}

#[cfg(not(windows))]
pub fn primary_work_area() -> Area {
    Area { left: 0, top: 0, right: 1920, bottom: 1040 }
}

/// Keeps a window of `size` whose top-left is at (x, y) inside a work area.
pub fn clamp_into(area: Area, x: i32, y: i32, (width, height): (i32, i32)) -> (i32, i32) {
    (x.clamp(area.left, (area.right - width).max(area.left)), y.clamp(area.top, (area.bottom - height).max(area.top)))
}

/// Keeps a window inside the work area of the screen its centre is on.
pub fn keep_on_screen(x: i32, y: i32, size: (i32, i32)) -> (i32, i32) {
    clamp_into(work_area_near(x + size.0 / 2, y + size.1 / 2), x, y, size)
}

/// Moves a window while it is dragged from inside: `dx`/`dy` is how far (logical px) the pointer
/// moved from where the press started, relative to the window, so moving the window by it keeps
/// the same spot under the pointer. Stays on screen.
pub fn drag_window_by(window: &slint::Window, dx: f32, dy: f32, size: (i32, i32)) {
    let scale = window_scale(window);
    let position = window.position();
    let (x, y) = (position.x + (dx * scale).round() as i32, position.y + (dy * scale).round() as i32);
    let (x, y) = keep_on_screen(x, y, size);
    if (x, y) != (position.x, position.y) {
        window.set_position(slint::PhysicalPosition::new(x, y));
    }
}

/// Cuts a window to a rounded rectangle (window coordinates, physical px). Outside it, clicks go
/// to whatever is underneath; a transparent window alone would still catch them.
#[cfg(windows)]
pub fn set_window_shape(window: &slint::Window, rect: Area, radius: i32) {
    use windows_sys::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
    let Some(hwnd) = hwnd(window) else { return };
    unsafe {
        // +1: regions exclude their right/bottom edge.
        let region = CreateRoundRectRgn(rect.left, rect.top, rect.right + 1, rect.bottom + 1, radius * 2, radius * 2);
        // The system owns the region after this call.
        SetWindowRgn(hwnd, region, 1);
    }
}

#[cfg(not(windows))]
pub fn set_window_shape(_window: &slint::Window, _rect: Area, _radius: i32) {}

/// A tool window has no taskbar button and is left out of Alt+Tab; "no activate" keeps clicks
/// on it from stealing the focus. The window toolkit rewrites the style whenever the window is
/// shown, so this is re-applied after every `show()`, and the window is re-shown when the style
/// actually changed (Windows only updates the taskbar on show).
#[cfg(windows)]
pub fn make_tool_window(window: &slint::Window) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetWindowLongPtrW, IsWindowVisible, SetWindowLongPtrW, ShowWindow, GWL_EXSTYLE, SW_HIDE, SW_SHOWNOACTIVATE,
        WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    };
    let Some(hwnd) = hwnd(window) else { return };
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let wanted = (style | (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) as isize) & !(WS_EX_APPWINDOW as isize);
        if wanted != style {
            SetWindowLongPtrW(hwnd, GWL_EXSTYLE, wanted);
            if IsWindowVisible(hwnd) != 0 {
                ShowWindow(hwnd, SW_HIDE);
                ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }
        }
    }
}

#[cfg(not(windows))]
pub fn make_tool_window(_window: &slint::Window) {}

/// Asks Windows for 1 ms timer resolution while Koda runs (the default is 15.6 ms), so frames
/// are paced evenly instead of alternating between one and two timer ticks. Media players and
/// browsers do the same; Windows restores the default when the process exits.
#[cfg(windows)]
pub fn precise_timers() {
    unsafe {
        windows_sys::Win32::Media::timeBeginPeriod(1);
    }
}

#[cfg(not(windows))]
pub fn precise_timers() {}

/// Koda's identity for Windows (AppUserModelID). The media flyout, the taskbar and
/// notifications name an app by it; without one the flyout says "Aplicación desconocida".
pub const APP_ID: &str = "Koda.MusicPlayer";

/// Gives this process Koda's ID and registers its name and icon for it, for the current user
/// only (no administrator rights). Call before any window is created.
#[cfg(windows)]
pub fn register_identity(icon_png: &[u8]) {
    use windows_sys::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    use windows_sys::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    // The icon as a file Windows can read.
    let icon = crate::paths::data().join("koda.png");
    if std::fs::metadata(&icon).map(|m| m.len() as usize).ok() != Some(icon_png.len()) {
        if let Some(dir) = icon.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&icon, icon_png);
    }
    let key = wide(&format!("Software\\Classes\\AppUserModelId\\{APP_ID}"));
    let mut values = vec![("DisplayName", "Koda".to_string())];
    if icon.is_file() {
        values.push(("IconUri", icon.display().to_string()));
    }
    unsafe {
        for (name, value) in values {
            let data = wide(&value);
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), wide(name).as_ptr(), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32);
        }
        SetCurrentProcessExplicitAppUserModelID(wide(APP_ID).as_ptr());
    }
}

#[cfg(not(windows))]
pub fn register_identity(_icon_png: &[u8]) {}

/// A keyboard media key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKey {
    PlayPause,
    Next,
    Previous,
    Stop,
}

/// Takes the keyboard's media keys for Koda while it runs, as VLC does, on a thread of its own
/// (a hotkey without a window is posted to the thread that registered it). Keys another app
/// already holds are left to it; those still reach Koda through the system media controls.
#[cfg(windows)]
pub fn listen_media_keys(on_key: impl Fn(MediaKey) + Send + 'static) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        RegisterHotKey, MOD_NOREPEAT, VK_MEDIA_NEXT_TRACK, VK_MEDIA_PLAY_PAUSE, VK_MEDIA_PREV_TRACK, VK_MEDIA_STOP,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};
    const KEYS: [(i32, u16, MediaKey); 4] = [
        (1, VK_MEDIA_PLAY_PAUSE, MediaKey::PlayPause),
        (2, VK_MEDIA_NEXT_TRACK, MediaKey::Next),
        (3, VK_MEDIA_PREV_TRACK, MediaKey::Previous),
        (4, VK_MEDIA_STOP, MediaKey::Stop),
    ];
    let _ = std::thread::Builder::new().name("koda-media-keys".into()).spawn(move || unsafe {
        let registered = KEYS.iter().filter(|(id, vk, _)| RegisterHotKey(std::ptr::null_mut(), *id, MOD_NOREPEAT, *vk as u32) != 0).count();
        if registered == 0 {
            return;
        }
        let mut message: MSG = std::mem::zeroed();
        while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {
            if message.message == WM_HOTKEY {
                if let Some((_, _, key)) = KEYS.iter().find(|(id, _, _)| *id as usize == message.wParam) {
                    on_key(*key);
                }
            }
        }
    });
}

#[cfg(not(windows))]
pub fn listen_media_keys(_on_key: impl Fn(MediaKey) + Send + 'static) {}

/// Opens Explorer with the file selected.
pub fn reveal_in_explorer(path: &std::path::Path) {
    // Explorer reads `/select,"path"` with the quotes around the path only. Passed as one normal
    // argument, a path with spaces got quoted whole ("/select,C:\…") and Explorer fell back to
    // Documents; so the line is written as is.
    let mut command = std::process::Command::new("explorer");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.raw_arg(format!("/select,\"{}\"", path.display()));
    }
    #[cfg(not(windows))]
    command.arg(path.parent().unwrap_or(path));
    let _ = command.spawn();
}

/// Free bytes on the volume holding `path` (its nearest existing ancestor).
#[cfg(windows)]
pub fn free_space(path: &std::path::Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let existing = path.ancestors().find(|p| p.exists())?;
    let wide: Vec<u16> = existing.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
    let mut free = 0u64;
    let ok = unsafe { GetDiskFreeSpaceExW(wide.as_ptr(), &mut free, std::ptr::null_mut(), std::ptr::null_mut()) };
    (ok != 0).then_some(free)
}

#[cfg(not(windows))]
pub fn free_space(_path: &std::path::Path) -> Option<u64> {
    None
}

/// Total size of the files under `dir`.
pub fn folder_size(dir: &std::path::Path) -> u64 {
    walkdir::WalkDir::new(dir)
        .into_iter()
        .filter_map(Result::ok)
        .filter(|e| e.file_type().is_file())
        .filter_map(|e| e.metadata().ok())
        .map(|m| m.len())
        .sum()
}

/// The user's Windows accent colour, in the shade Windows itself uses on dark backgrounds
/// ("Light 2" of HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\Accent\AccentPalette),
/// falling back to the base DWM accent.
#[cfg(windows)]
pub fn windows_accent() -> Option<(u8, u8, u8)> {
    use windows_sys::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD};
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    unsafe {
        let mut palette = [0u8; 32];
        let mut size = palette.len() as u32;
        let key = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent");
        let value = wide("AccentPalette");
        let status = RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_BINARY, std::ptr::null_mut(), palette.as_mut_ptr().cast(), &mut size);
        if status == 0 && size >= 8 {
            // Entries are RGBA; [0] Light 3, [1] Light 2, [2] Light 1, [3] base accent.
            return Some((palette[4], palette[5], palette[6]));
        }
        let mut abgr = 0u32;
        let mut size = 4u32;
        let key = wide("Software\\Microsoft\\Windows\\DWM");
        let value = wide("AccentColor");
        let status = RegGetValueW(HKEY_CURRENT_USER, key.as_ptr(), value.as_ptr(), RRF_RT_REG_DWORD, std::ptr::null_mut(), (&mut abgr as *mut u32).cast(), &mut size);
        (status == 0).then(|| ((abgr & 0xff) as u8, ((abgr >> 8) & 0xff) as u8, ((abgr >> 16) & 0xff) as u8))
    }
}

#[cfg(not(windows))]
pub fn windows_accent() -> Option<(u8, u8, u8)> {
    None
}

/// A helper program, looked up where a portable Koda keeps it first (next to Koda.exe, then its
/// `tools` folder), then on PATH.
pub fn tool(name: &str) -> Option<std::path::PathBuf> {
    let exe_dir = std::env::current_exe().ok().and_then(|p| p.parent().map(std::path::Path::to_path_buf));
    let bundled = exe_dir.into_iter().flat_map(|dir| [dir.join(name), dir.join("tools").join(name)]);
    let on_path = std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).map(|d| d.join(name)).collect::<Vec<_>>())
        .unwrap_or_default();
    bundled.chain(on_path).find(|p| p.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clamping_keeps_the_window_on_screen() {
        let area = Area { left: 0, top: 0, right: 1366, bottom: 728 };
        assert_eq!(clamp_into(area, -50, -20, (400, 160)), (0, 0));
        assert_eq!(clamp_into(area, 1300, 700, (400, 160)), (966, 568));
        assert_eq!(clamp_into(area, 100, 100, (400, 160)), (100, 100));
        // A window larger than the screen sticks to the top-left corner.
        assert_eq!(clamp_into(area, 10, 10, (2000, 900)), (0, 0));
    }
}

/// Local time minus UTC, in seconds (with daylight saving when it is in effect), so "hoy" and
/// "ayer" follow the user's clock.
#[cfg(windows)]
pub fn utc_offset() -> i64 {
    use windows_sys::Win32::System::Time::{GetTimeZoneInformation, TIME_ZONE_INFORMATION};
    let mut info: TIME_ZONE_INFORMATION = unsafe { std::mem::zeroed() };
    let id = unsafe { GetTimeZoneInformation(&mut info) };
    let mut bias = info.Bias;
    if id == 2 {
        bias += info.DaylightBias;
    }
    -(bias as i64) * 60
}

#[cfg(target_os = "android")]
pub fn utc_offset() -> i64 {
    // SAFETY: `localtime_r` only writes to the struct it is given.
    unsafe {
        let now = libc::time(std::ptr::null_mut());
        let mut local: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&now, &mut local).is_null() { 0 } else { local.tm_gmtoff as i64 }
    }
}

#[cfg(not(any(windows, target_os = "android")))]
pub fn utc_offset() -> i64 {
    0
}

/// Makes sure Koda has a Start menu shortcut carrying its AppUserModelID. Windows names an app
/// without an installer (the media flyout's "Koda" instead of "Aplicación desconocida") by
/// finding the shortcut with the same ID, as installed apps like VLC have. Done once per exe
/// location, on a worker thread; it also makes Koda searchable from Start.
#[cfg(windows)]
pub fn ensure_start_menu_shortcut() {
    // A test Koda must not take over the user's shortcut.
    if std::env::var_os("KODA_HOME").is_some() {
        return;
    }
    std::thread::spawn(|| {
        let Ok(exe) = std::env::current_exe() else { return };
        let Some(programs) = dirs::data_dir().map(|d| d.join("Microsoft").join("Windows").join("Start Menu").join("Programs")) else { return };
        let link = programs.join("Koda.lnk");
        // Remembered: which exe the shortcut points at, so it is rewritten only when Koda moved.
        let marker = crate::paths::config().join("shortcut.txt");
        let target = exe.display().to_string();
        let current = std::fs::read_to_string(&marker).ok();
        if link.is_file() && current.as_deref() == Some(target.as_str()) {
            return;
        }
        let _ = std::fs::create_dir_all(&programs);
        if unsafe { write_shortcut(&exe, &link) } {
            if let Some(dir) = marker.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(marker, target);
        }
    });
}

#[cfg(not(windows))]
pub fn ensure_start_menu_shortcut() {}

/// IShellLinkW + IPropertyStore (System.AppUserModel.ID) + IPersistFile, called through their
/// vtables (windows-sys has the functions and GUIDs, not the COM interfaces).
#[cfg(windows)]
unsafe fn write_shortcut(exe: &std::path::Path, link: &std::path::Path) -> bool {
    use std::ffi::c_void;
    use windows_sys::core::GUID;
    use windows_sys::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED};

    const CLSID_SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
    const IID_SHELL_LINK_W: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
    const IID_PROPERTY_STORE: GUID = GUID::from_u128(0x886d8eeb_8cf2_4446_8d02_cdba1dbdcf99);
    const IID_PERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
    #[repr(C)]
    struct PropertyKey {
        fmtid: GUID,
        pid: u32,
    }
    const APP_USER_MODEL_ID: PropertyKey = PropertyKey { fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3), pid: 5 };
    #[repr(C)]
    struct PropVariant {
        vt: u16,
        reserved: [u16; 3],
        value: *const u16,
        padding: usize,
    }
    const VT_LPWSTR: u16 = 31;

    type Method = unsafe extern "system" fn();
    unsafe fn method(object: *mut c_void, index: usize) -> Method {
        let table = *(object as *const *const Method);
        *table.add(index)
    }
    unsafe fn release(object: *mut c_void) {
        let f: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(method(object, 2));
        f(object);
    }
    unsafe fn query(object: *mut c_void, iid: &GUID) -> *mut c_void {
        let f: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> i32 = std::mem::transmute(method(object, 0));
        let mut out = std::ptr::null_mut();
        if f(object, iid, &mut out) < 0 {
            return std::ptr::null_mut();
        }
        out
    }
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();

    CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
    let mut shell_link: *mut c_void = std::ptr::null_mut();
    if CoCreateInstance(&CLSID_SHELL_LINK, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &IID_SHELL_LINK_W, &mut shell_link) < 0 || shell_link.is_null() {
        return false;
    }
    let set_text = |index: usize, text: &str| {
        let f: unsafe extern "system" fn(*mut c_void, *const u16) -> i32 = std::mem::transmute(method(shell_link, index));
        f(shell_link, wide(text).as_ptr());
    };
    let exe_text = exe.display().to_string();
    set_text(20, &exe_text); // SetPath
    if let Some(dir) = exe.parent() {
        set_text(9, &dir.display().to_string()); // SetWorkingDirectory
    }
    set_text(7, "Koda: música local y de YouTube Music"); // SetDescription
    let set_icon: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32 = std::mem::transmute(method(shell_link, 17));
    set_icon(shell_link, wide(&exe_text).as_ptr(), 0);

    let mut saved = false;
    let store = query(shell_link, &IID_PROPERTY_STORE);
    if !store.is_null() {
        let id = wide(APP_ID);
        let value = PropVariant { vt: VT_LPWSTR, reserved: [0; 3], value: id.as_ptr(), padding: 0 };
        let set_value: unsafe extern "system" fn(*mut c_void, *const PropertyKey, *const PropVariant) -> i32 = std::mem::transmute(method(store, 6));
        let commit: unsafe extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(method(store, 7));
        let ok = set_value(store, &APP_USER_MODEL_ID, &value) >= 0 && commit(store) >= 0;
        release(store);
        if ok {
            let file = query(shell_link, &IID_PERSIST_FILE);
            if !file.is_null() {
                let save: unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32 = std::mem::transmute(method(file, 6));
                saved = save(file, wide(&link.display().to_string()).as_ptr(), 1) >= 0;
                release(file);
            }
        }
    }
    release(shell_link);
    saved
}

/// Dark context menus, like the rest of Koda. Koda's menus are native Win32 menus; Windows draws
/// them dark once the app opts into dark mode through uxtheme's SetPreferredAppMode (ordinal 135,
/// the switch Explorer and other desktop apps use) and refreshes its menu themes (ordinal 136).
/// Both exist since Windows 10 1903; on older systems nothing happens. Call before any menu.
#[cfg(windows)]
pub fn dark_menus() {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    const FORCE_DARK: i32 = 2;
    unsafe {
        let name: Vec<u16> = "uxtheme.dll".encode_utf16().chain(std::iter::once(0)).collect();
        let module = LoadLibraryW(name.as_ptr());
        if module.is_null() {
            return;
        }
        // Looked up by ordinal (they have no exported names).
        if let Some(set_mode) = GetProcAddress(module, 135 as *const u8) {
            let set_mode: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(set_mode);
            set_mode(FORCE_DARK);
        }
        if let Some(flush) = GetProcAddress(module, 136 as *const u8) {
            let flush: unsafe extern "system" fn() = std::mem::transmute(flush);
            flush();
        }
    }
}

/// Paints the window's title bar in Koda's background, so the window reads as one piece
/// (Windows 11; older systems keep a plain dark bar or ignore it).
#[cfg(windows)]
pub fn blend_title_bar(window: &slint::Window, (r, g, b): (u8, u8, u8)) {
    use windows_sys::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE};
    let Some(hwnd) = hwnd(window) else { return };
    let color = u32::from_le_bytes([r, g, b, 0]);
    let dark = 1i32;
    unsafe {
        DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE as u32, (&dark as *const i32).cast(), 4);
        for what in [DWMWA_CAPTION_COLOR, DWMWA_BORDER_COLOR] {
            DwmSetWindowAttribute(hwnd, what as u32, (&color as *const u32).cast(), 4);
        }
    }
}

#[cfg(not(windows))]
pub fn blend_title_bar(_window: &slint::Window, _color: (u8, u8, u8)) {}

#[cfg(not(windows))]
pub fn dark_menus() {}

/// Sends a file to the Recycle Bin (recoverable from there), without Windows' own dialogs.
#[cfg(windows)]
pub fn recycle(path: &std::path::Path) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{SHFileOperationW, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, FO_DELETE, SHFILEOPSTRUCTW};
    // The path list ends with two NULs.
    let mut from: Vec<u16> = path.as_os_str().encode_wide().collect();
    from.extend([0, 0]);
    let mut operation: SHFILEOPSTRUCTW = unsafe { std::mem::zeroed() };
    operation.wFunc = FO_DELETE;
    operation.pFrom = from.as_ptr();
    operation.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_SILENT | FOF_NOERRORUI) as u16;
    let result = unsafe { SHFileOperationW(&mut operation) };
    if result == 0 && operation.fAnyOperationsAborted == 0 {
        Ok(())
    } else {
        Err(format!("Windows respondió con el código {result}"))
    }
}

#[cfg(not(windows))]
pub fn recycle(path: &std::path::Path) -> Result<(), String> {
    std::fs::remove_file(path).map_err(|e| e.to_string())
}

/// A system-wide keyboard shortcut (Ctrl+Alt+K) on a thread of its own; dropped, it is released.
pub struct Hotkey {
    #[cfg(windows)]
    thread: u32,
}

impl Hotkey {
    #[cfg(windows)]
    pub fn register(pressed: impl Fn() + Send + 'static) -> Option<Self> {
        use windows_sys::Win32::System::Threading::GetCurrentThreadId;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT};
        use windows_sys::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, WM_HOTKEY};
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name("koda-hotkey".into())
            .spawn(move || unsafe {
                let ok = RegisterHotKey(std::ptr::null_mut(), 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, b'K' as u32) != 0;
                let _ = tx.send(ok.then(|| GetCurrentThreadId()));
                if !ok {
                    return;
                }
                let mut msg: MSG = std::mem::zeroed();
                // WM_QUIT (from Drop) ends the loop.
                while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    if msg.message == WM_HOTKEY {
                        pressed();
                    }
                }
                UnregisterHotKey(std::ptr::null_mut(), 1);
            })
            .ok()?;
        rx.recv().ok().flatten().map(|thread| Self { thread })
    }

    #[cfg(not(windows))]
    pub fn register(_pressed: impl Fn() + Send + 'static) -> Option<Self> {
        None
    }
}

#[cfg(windows)]
impl Drop for Hotkey {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{PostThreadMessageW, WM_QUIT};
        unsafe {
            PostThreadMessageW(self.thread, WM_QUIT, 0, 0);
        }
    }
}

// ---- opening files from Explorer -------------------------------------------------------------------

/// Extensions Koda registers to open (the ones libVLC plays and the library reads).
pub const FILE_TYPES: &[&str] = &["mp3", "flac", "m4a", "aac", "ogg", "oga", "opus", "wav", "wma", "ape", "wv", "aiff", "aif", "mka", "alac"];
const PROG_ID: &str = "Koda.Audio";

fn pipe_name() -> String {
    // Named pipes are machine-wide: one per user.
    let user: String = std::env::var("USERNAME").unwrap_or_default().chars().filter(|c| c.is_alphanumeric()).collect();
    format!(r"\\.\pipe\Koda.Open.{user}{}", crate::paths::instance())
}

#[cfg(windows)]
static INSTANCE_MUTEX: std::sync::atomic::AtomicPtr<core::ffi::c_void> = std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

/// Releases the single-instance mutex so a newly launched updated copy can take over immediately.
#[cfg(windows)]
pub fn release_single_instance() {
    use windows_sys::Win32::Foundation::CloseHandle;
    let handle = INSTANCE_MUTEX.swap(std::ptr::null_mut(), std::sync::atomic::Ordering::SeqCst);
    if !handle.is_null() {
        unsafe {
            CloseHandle(handle);
        }
    }
}

#[cfg(not(windows))]
pub fn release_single_instance() {}

/// One Koda at a time. Returns false when another one is already running: `message` (the files
/// to open, one per line, or "show") was handed to it and this process should end.
#[cfg(windows)]
#[allow(dead_code)]
pub fn first_instance(message: &str) -> bool {
    wait_first_instance(message, std::time::Duration::ZERO)
}

/// Like `first_instance`, waiting up to `timeout` for a previous instance to exit and release its
/// mutex (used when relaunching after an update).
#[cfg(windows)]
pub fn wait_first_instance(message: &str, timeout: std::time::Duration) -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
    use windows_sys::Win32::System::Threading::CreateMutexW;
    use windows_sys::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, ASFW_ANY};
    let name: Vec<u16> = format!("Local\\Koda.SingleInstance{}", crate::paths::instance()).encode_utf16().chain(std::iter::once(0)).collect();
    let deadline = std::time::Instant::now() + timeout;
    loop {
        let mutex = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if mutex.is_null() || unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
            if !mutex.is_null() {
                INSTANCE_MUTEX.store(mutex, std::sync::atomic::Ordering::SeqCst);
            }
            return true;
        }
        unsafe {
            CloseHandle(mutex);
        }
        if std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(100));
            continue;
        }
        break;
    }
    // Let the running Koda come to the front.
    unsafe {
        AllowSetForegroundWindow(ASFW_ANY);
    }
    for _ in 0..40 {
        if let Ok(mut pipe) = std::fs::OpenOptions::new().write(true).open(pipe_name()) {
            use std::io::Write;
            let _ = pipe.write_all(message.as_bytes());
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // The other one does not answer (closing, or stuck): run anyway.
    true
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub fn first_instance(_message: &str) -> bool {
    true
}

#[cfg(not(windows))]
pub fn wait_first_instance(_message: &str, _timeout: std::time::Duration) -> bool {
    true
}

/// Opens the system's share menu over the window: the user picks the app and the person.
#[cfg(windows)]
pub fn share(window: &slint::Window, title: &str, text: &str, link: &str) -> Result<(), String> {
    use windows::core::{factory, HSTRING};
    use windows::ApplicationModel::DataTransfer::{DataRequestedEventArgs, DataTransferManager};
    use windows::Foundation::{TypedEventHandler, Uri};
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::Shell::IDataTransferManagerInterop;
    thread_local! {
        // One answer at a time: the last one asked for.
        static ASKED: std::cell::RefCell<Option<(DataTransferManager, i64)>> = const { std::cell::RefCell::new(None) };
    }
    let hwnd = HWND(hwnd(window).ok_or("the window is not shown")?);
    let (title, text, link) = (HSTRING::from(title), HSTRING::from(text), HSTRING::from(link));
    let open = || -> windows::core::Result<()> {
        let interop = factory::<DataTransferManager, IDataTransferManagerInterop>()?;
        let manager: DataTransferManager = unsafe { interop.GetForWindow(hwnd)? };
        if let Some((before, token)) = ASKED.take() {
            let _ = before.RemoveDataRequested(token);
        }
        let token = manager.DataRequested(&TypedEventHandler::new(move |_, args: windows::core::Ref<DataRequestedEventArgs>| {
            let data = args.ok()?.Request()?.Data()?;
            data.Properties()?.SetTitle(&title)?;
            data.SetText(&text)?;
            data.SetWebLink(&Uri::CreateUri(&link)?)
        }))?;
        ASKED.set(Some((manager, token)));
        unsafe { interop.ShowShareUIForWindow(hwnd) }
    };
    open().map_err(|e| e.to_string())
}

#[cfg(not(windows))]
#[allow(dead_code)]
pub fn share(_window: &slint::Window, _title: &str, _text: &str, _link: &str) -> Result<(), String> {
    Err("no share menu here".into())
}

/// A notice of the system, instead of the one that was in the same `place`. `answered` gets the notice's id and what was pressed: "open" or "later".
/// It works while Koda runs, in the tray too; afterwards Windows only opens Koda.
#[cfg(windows)]
pub fn toast(id: &str, place: &str, title: &str, text: &str, buttons: &[(&str, &str)], sound: bool, answered: impl Fn(String, String) + Send + 'static) {
    use windows::core::{IInspectable, Interface, Ref, HSTRING};
    use windows::Data::Xml::Dom::XmlDocument;
    use windows::Foundation::TypedEventHandler;
    use windows::UI::Notifications::{ToastActivatedEventArgs, ToastNotification, ToastNotificationManager};
    thread_local! {
        // Dropped, it would no longer say that it was pressed.
        static SHOWN: std::cell::RefCell<Vec<ToastNotification>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let xml = toast_xml(title, text, buttons, sound);
    let id = id.to_string();
    let show = || -> windows::core::Result<()> {
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(xml))?;
        let toast = ToastNotification::CreateToastNotification(&document)?;
        // At most 64 characters, and nothing in it says what the notice is about.
        toast.SetTag(&HSTRING::from(tag(place)))?;
        toast.SetGroup(&HSTRING::from(TOASTS))?;
        toast.Activated(&TypedEventHandler::new(move |_, args: Ref<IInspectable>| {
            let pressed = args.ok()?.cast::<ToastActivatedEventArgs>()?.Arguments()?.to_string();
            answered(id.clone(), pressed);
            Ok(())
        }))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(APP_ID))?.Show(&toast)?;
        SHOWN.with_borrow_mut(|shown| {
            shown.push(toast);
            if shown.len() > 20 {
                shown.remove(0);
            }
        });
        Ok(())
    };
    if let Err(error) = show() {
        eprintln!("notice: {error}");
    }
}

#[cfg(windows)]
const TOASTS: &str = "koda";

#[cfg(windows)]
fn tag(place: &str) -> String {
    ring::digest::digest(&ring::digest::SHA256, place.as_bytes()).as_ref()[..8].iter().map(|b| format!("{b:02x}")).collect()
}

/// They were read in Koda: the system does not need to keep them.
#[cfg(windows)]
pub fn forget_toasts() {
    use windows::core::HSTRING;
    let _ = windows::UI::Notifications::ToastNotificationManager::History().and_then(|h| h.RemoveGroupWithId(&HSTRING::from(TOASTS), &HSTRING::from(APP_ID)));
}

/// Titles come from outside (a record's name): as text, never as part of the document.
#[cfg(windows)]
fn toast_xml(title: &str, text: &str, buttons: &[(&str, &str)], sound: bool) -> String {
    let plain = |s: &str| s.chars().filter(|c| !c.is_control()).collect::<String>().replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;");
    let buttons: String = buttons.iter().map(|(label, action)| format!("<action content=\"{label}\" arguments=\"{action}\"/>")).collect();
    let audio = if sound { "" } else { "<audio silent=\"true\"/>" };
    format!(
        "<toast launch=\"open\"><visual><binding template=\"ToastGeneric\"><text>{}</text><text>{}</text></binding></visual><actions>{buttons}</actions>{audio}</toast>",
        plain(title),
        plain(text)
    )
}

/// Receives what later launches send (see `first_instance`), on a thread of its own.
#[cfg(windows)]
pub fn listen_for_instances(received: impl Fn(String) + Send + 'static) {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_PIPE_CONNECTED, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{ReadFile, PIPE_ACCESS_INBOUND};
    use windows_sys::Win32::System::Pipes::{ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT};
    let name: Vec<u16> = pipe_name().encode_utf16().chain(std::iter::once(0)).collect();
    let _ = std::thread::Builder::new().name("koda-instances".into()).spawn(move || loop {
        let pipe = unsafe {
            CreateNamedPipeW(name.as_ptr(), PIPE_ACCESS_INBOUND, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT, PIPE_UNLIMITED_INSTANCES, 0, 64 * 1024, 0, std::ptr::null())
        };
        if pipe == INVALID_HANDLE_VALUE {
            return;
        }
        let connected = unsafe { ConnectNamedPipe(pipe, std::ptr::null_mut()) } != 0 || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
        if connected {
            let mut data = Vec::new();
            let mut buffer = [0u8; 8192];
            loop {
                let mut read = 0u32;
                let ok = unsafe { ReadFile(pipe, buffer.as_mut_ptr(), buffer.len() as u32, &mut read, std::ptr::null_mut()) } != 0;
                if !ok || read == 0 {
                    break;
                }
                data.extend_from_slice(&buffer[..read as usize]);
            }
            if !data.is_empty() {
                received(String::from_utf8_lossy(&data).into_owned());
            }
        }
        unsafe {
            DisconnectNamedPipe(pipe);
            CloseHandle(pipe);
        }
    });
}

#[cfg(not(windows))]
pub fn listen_for_instances(_received: impl Fn(String) + Send + 'static) {}

/// Brings a window to the front (allowed: the launch that asked for it let us).
#[cfg(windows)]
pub fn bring_to_front(window: &slint::Window) {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow;
    if let Some(hwnd) = hwnd(window) {
        unsafe {
            SetForegroundWindow(hwnd);
        }
    }
}

#[cfg(not(windows))]
pub fn bring_to_front(_window: &slint::Window) {}

/// Registers Koda for audio files, for the current user (no administrator rights): it shows in
/// "Abrir con", in Settings › Default apps, and Explorer gets "Añadir a la cola de Koda". Windows
/// lets only the user choose the default app; `open_default_apps` takes them there.
#[cfg(windows)]
pub fn register_file_types() {
    use windows_sys::Win32::System::Registry::{RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ};
    use windows_sys::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    // A test Koda must not become the one Windows opens music and invitations with.
    if std::env::var_os("KODA_HOME").is_some() {
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let exe = exe.display().to_string();
    // Once per location (and version of this layout): nothing to do on most launches.
    let marker = crate::paths::data().join("file-types.txt");
    let stamp = format!("3|{exe}");
    if std::fs::read_to_string(&marker).ok().as_deref() == Some(stamp.as_str()) {
        return;
    }
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let set = |key: &str, name: Option<&str>, value: &str| {
        let key = wide(key);
        let name = name.map(wide);
        let data = wide(value);
        unsafe {
            RegSetKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ref().map_or(std::ptr::null(), |n| n.as_ptr()), REG_SZ, data.as_ptr().cast(), (data.len() * 2) as u32);
        }
    };
    let file_name = std::path::Path::new(&exe).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Koda.exe".into());
    let open = format!("\"{exe}\" \"%1\"");
    let enqueue = format!("\"{exe}\" --enqueue \"%1\"");
    let icon = format!("\"{exe}\",0");
    let classes = "Software\\Classes";
    set(&format!("{classes}\\{PROG_ID}"), None, "Archivo de audio");
    set(&format!("{classes}\\{PROG_ID}\\DefaultIcon"), None, &icon);
    set(&format!("{classes}\\{PROG_ID}\\shell"), None, "open");
    set(&format!("{classes}\\{PROG_ID}\\shell\\open"), None, "Reproducir con Koda");
    set(&format!("{classes}\\{PROG_ID}\\shell\\open"), Some("MultiSelectModel"), "Player");
    set(&format!("{classes}\\{PROG_ID}\\shell\\open\\command"), None, &open);
    set(&format!("{classes}\\{PROG_ID}\\shell\\enqueue"), None, "Añadir a la cola de Koda");
    set(&format!("{classes}\\{PROG_ID}\\shell\\enqueue"), Some("MultiSelectModel"), "Player");
    set(&format!("{classes}\\{PROG_ID}\\shell\\enqueue\\command"), None, &enqueue);
    // "Abrir con" shows "Koda", whatever the program file is called.
    let app = format!("{classes}\\Applications\\{file_name}");
    set(&app, Some("FriendlyAppName"), "Koda");
    set(&format!("{app}\\DefaultIcon"), None, &icon);
    set(&format!("{app}\\shell\\open\\command"), None, &open);
    for ext in FILE_TYPES {
        set(&format!("{classes}\\.{ext}\\OpenWithProgids"), Some(PROG_ID), "");
        set(&format!("{app}\\SupportedTypes"), Some(&format!(".{ext}")), "");
        set("Software\\Koda\\Capabilities\\FileAssociations", Some(&format!(".{ext}")), PROG_ID);
    }
    // koda:// links: the button of an invitation's page opens it here.
    set(&format!("{classes}\\koda"), None, "URL:Koda");
    set(&format!("{classes}\\koda"), Some("URL Protocol"), "");
    set(&format!("{classes}\\koda\\DefaultIcon"), None, &icon);
    set(&format!("{classes}\\koda\\shell\\open\\command"), None, &open);
    // Settings › Default apps lists registered applications.
    set("Software\\Koda\\Capabilities", Some("ApplicationName"), "Koda");
    set("Software\\Koda\\Capabilities", Some("ApplicationDescription"), "Reproductor de música");
    set("Software\\Koda\\Capabilities", Some("ApplicationIcon"), &icon);
    set("Software\\RegisteredApplications", Some("Koda"), "Software\\Koda\\Capabilities");
    unsafe {
        SHChangeNotify(SHCNE_ASSOCCHANGED as i32, SHCNF_IDLIST, std::ptr::null(), std::ptr::null());
    }
    if let Some(dir) = marker.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(marker, stamp);
}

#[cfg(not(windows))]
pub fn register_file_types() {}

/// Settings › Default apps, on Koda's page (Windows 11), where the user makes it the default.
pub fn open_default_apps() {
    let _ = std::process::Command::new("explorer").arg("ms-settings:defaultapps?registeredAppUser=Koda").spawn();
}

/// Little memory or very few cores: Koda starts in "Modo rendimiento".
pub fn modest_device() -> bool {
    let cores = std::thread::available_parallelism().map_or(4, |n| n.get());
    cores <= 2 || memory_kb().is_some_and(|kb| kb < 4_300_000)
}

#[cfg(windows)]
fn memory_kb() -> Option<u64> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetPhysicallyInstalledSystemMemory(kilobytes: *mut u64) -> i32;
    }
    let mut kb = 0;
    (unsafe { GetPhysicallyInstalledSystemMemory(&mut kb) } != 0).then_some(kb)
}

#[cfg(not(windows))]
fn memory_kb() -> Option<u64> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    info.lines().find_map(|line| line.strip_prefix("MemTotal:")?.split_whitespace().next()?.parse().ok())
}
