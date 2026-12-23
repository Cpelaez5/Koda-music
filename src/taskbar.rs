//! Previous, play/pause and next under Koda's preview in the Windows taskbar.
//! `ITaskbarList3` is called through its vtable: `windows-sys` has no COM interfaces.

use std::ffi::c_void;
use std::sync::OnceLock;

use windows_sys::core::GUID;
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{CreateIcon, HICON, WM_COMMAND};

use crate::system_media::Action;

const TASKBAR_LIST: GUID = GUID::from_u128(0x56fdf344_fd6d_11d0_958a_006097c9a090);
const TASKBAR_LIST_3: GUID = GUID::from_u128(0xea1afb91_9e28_4b86_90e9_9e9f8a5eefaf);
/// Places in the vtable.
const RELEASE: usize = 2;
const HR_INIT: usize = 3;
const ADD_BUTTONS: usize = 15;
const UPDATE_BUTTONS: usize = 16;
const THBN_CLICKED: usize = 0x1800;
const ICON_TIP_FLAGS: u32 = 2 | 4 | 8;
const PREVIOUS: u32 = 1;
const TOGGLE: u32 = 2;
const NEXT: u32 = 3;

#[repr(C)]
struct ThumbButton {
    mask: u32,
    id: u32,
    bitmap: u32,
    icon: HICON,
    tip: [u16; 260],
    flags: u32,
}

type OnAction = Box<dyn Fn(Action) + Send + Sync>;
static ON_ACTION: OnceLock<OnAction> = OnceLock::new();

/// Lives on the UI thread, like the window.
pub struct Thumbs {
    list: *mut c_void,
    hwnd: HWND,
    icons: [HICON; 4],
    added: bool,
}

unsafe fn method(list: *mut c_void, place: usize) -> *const c_void {
    *(*(list as *const *const *const c_void)).add(place)
}

fn icon(svg: &str) -> Option<HICON> {
    const SIDE: u32 = 32;
    let tree = resvg::usvg::Tree::from_str(&svg.replace("currentColor", "#ffffff"), &Default::default()).ok()?;
    let mut pixels = resvg::tiny_skia::Pixmap::new(SIDE, SIDE)?;
    let scale = SIDE as f32 / tree.size().width();
    resvg::render(&tree, resvg::tiny_skia::Transform::from_scale(scale, scale), &mut pixels.as_mut());
    // Straight BGRA; the mask is all zeros because the alpha says it all.
    let color: Vec<u8> = pixels.pixels().iter().flat_map(|p| { let c = p.demultiply(); [c.blue(), c.green(), c.red(), c.alpha()] }).collect();
    let mask = [0u8; (SIDE * SIDE / 8) as usize];
    let made = unsafe { CreateIcon(std::ptr::null_mut(), SIDE as i32, SIDE as i32, 1, 32, mask.as_ptr(), color.as_ptr()) };
    (!made.is_null()).then_some(made)
}

unsafe extern "system" fn watch(hwnd: HWND, message: u32, w: WPARAM, l: LPARAM, _: usize, _: usize) -> LRESULT {
    if message == WM_COMMAND && (w >> 16) & 0xffff == THBN_CLICKED {
        let action = match (w & 0xffff) as u32 {
            PREVIOUS => Some(Action::Previous),
            TOGGLE => Some(Action::Toggle),
            NEXT => Some(Action::Next),
            _ => None,
        };
        if let (Some(action), Some(tell)) = (action, ON_ACTION.get()) {
            tell(action);
            return 0;
        }
    }
    DefSubclassProc(hwnd, message, w, l)
}

impl Thumbs {
    pub fn new(hwnd: *mut c_void, on_action: impl Fn(Action) + Send + Sync + 'static) -> Option<Self> {
        let icons = [
            icon(include_str!("../ui/icons/skip-back.svg"))?,
            icon(include_str!("../ui/icons/play.svg"))?,
            icon(include_str!("../ui/icons/pause.svg"))?,
            icon(include_str!("../ui/icons/skip-forward.svg"))?,
        ];
        let _ = ON_ACTION.set(Box::new(on_action));
        let mut list: *mut c_void = std::ptr::null_mut();
        unsafe {
            // winit already started COM on this thread.
            if CoCreateInstance(&TASKBAR_LIST, std::ptr::null_mut(), CLSCTX_INPROC_SERVER, &TASKBAR_LIST_3, &mut list) < 0 || list.is_null() {
                return None;
            }
            let init: unsafe extern "system" fn(*mut c_void) -> i32 = std::mem::transmute(method(list, HR_INIT));
            let thumbs = Self { list, hwnd, icons, added: false };
            if init(list) < 0 || SetWindowSubclass(hwnd, Some(watch), 1, 0) == 0 {
                return None;
            }
            Some(thumbs)
        }
    }

    pub fn show(&mut self, playing: bool) {
        let button = |id: u32, icon: HICON, text: &str| {
            let mut tip = [0u16; 260];
            for (slot, unit) in tip.iter_mut().take(259).zip(text.encode_utf16()) {
                *slot = unit;
            }
            ThumbButton { mask: ICON_TIP_FLAGS, id, bitmap: 0, icon, tip, flags: 0 }
        };
        let [previous, play, pause, next] = self.icons;
        let buttons = [
            button(PREVIOUS, previous, "Anterior"),
            if playing { button(TOGGLE, pause, "Pausar") } else { button(TOGGLE, play, "Reproducir") },
            button(NEXT, next, "Siguiente"),
        ];
        let place = if self.added { UPDATE_BUTTONS } else { ADD_BUTTONS };
        let result = unsafe {
            let send: unsafe extern "system" fn(*mut c_void, HWND, u32, *const ThumbButton) -> i32 = std::mem::transmute(method(self.list, place));
            send(self.list, self.hwnd, buttons.len() as u32, buttons.as_ptr())
        };
        // Before the taskbar has Koda's button adding fails: the next change tries again.
        if !self.added {
            crate::engine::debug!("taskbar buttons: {result:#x}");
        }
        self.added |= result >= 0;
    }
}

impl Drop for Thumbs {
    fn drop(&mut self) {
        unsafe {
            let release: unsafe extern "system" fn(*mut c_void) -> u32 = std::mem::transmute(method(self.list, RELEASE));
            release(self.list);
        }
    }
}
