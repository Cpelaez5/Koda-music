//! The mini player window (Ctrl+M): where it opens and dragging it. Its size comes from the
//! `MiniPlayer` component in app.slint.

use slint::{ComponentHandle, PhysicalPosition};

use crate::{platform, MiniPlayer};

/// Gap to the screen corner when it opens for the first time (logical px).
const MARGIN: f32 = 24.0;

fn window_size(mini: &MiniPlayer) -> (i32, i32) {
    let side = (mini.get_side() * platform::window_scale(mini.window())).round() as i32;
    (side, side)
}

/// Where it was left, or the bottom-right corner of the main screen the first time.
pub fn place(mini: &MiniPlayer, saved: Option<(i32, i32)>) {
    let size = window_size(mini);
    let (x, y) = match saved {
        Some((x, y)) => platform::keep_on_screen(x, y, size),
        None => {
            let area = platform::primary_work_area();
            let margin = (MARGIN * platform::window_scale(mini.window())).round() as i32;
            (area.right - size.0 - margin, area.bottom - size.1 - margin)
        }
    };
    mini.window().set_position(PhysicalPosition::new(x, y));
}

pub fn drag_by(mini: &MiniPlayer, dx: f32, dy: f32) {
    platform::drag_window_by(mini.window(), dx, dy, window_size(mini));
}

pub fn position(mini: &MiniPlayer) -> (i32, i32) {
    let position = mini.window().position();
    (position.x, position.y)
}
