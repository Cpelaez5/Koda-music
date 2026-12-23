//! The Dynamic Island window: where it sits, which way it grows, its clickable shape and
//! dragging. The pill's geometry comes from the `Island` component in app.slint, so the Slint
//! file is the single source of truth and this module never repeats a size.

use slint::{ComponentHandle, PhysicalPosition};

use crate::platform::{self, Area};
use crate::Island;

/// Island placements offered in settings, in order.
pub const POSITIONS: [&str; 4] = ["Arriba al centro", "Arriba a la izquierda", "Arriba a la derecha", "Abajo al centro"];
const BOTTOM_CENTRE: i32 = 3;

/// Gap between the window and the screen's side edges for the left/right presets (logical px).
const SIDE_MARGIN: f32 = 10.0;
/// The window shape is cut this far outside the pill, so its anti-aliased edge is drawn
/// instead of being cut off pixel-sharp by the region (logical px).
const SOFT_EDGE: f32 = 1.5;

/// Where the island goes: one of [`POSITIONS`], or wherever the user dragged it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub preset: i32,
    /// Top-left corner of the window in physical pixels, set by dragging.
    pub custom: Option<(i32, i32)>,
}

/// Physical size of the island window, from its geometry properties (the OS window may not be
/// laid out yet when this is first needed).
fn window_size(island: &Island) -> (i32, i32) {
    let scale = platform::window_scale(island.window());
    let edge = island.get_edge();
    let width = (island.get_open_width() + 2.0 * edge) * scale;
    let height = (island.get_open_height() + 2.0 * edge) * scale;
    (width.round() as i32, height.round() as i32)
}

fn screen_of(x: i32, y: i32, (width, height): (i32, i32)) -> Area {
    platform::work_area_near(x + width / 2, y + height / 2)
}

/// Moves the island to its place and sets which way it grows.
pub fn place(island: &Island, placement: Placement) {
    let size = window_size(island);
    let (x, y) = match placement.custom {
        Some((x, y)) => platform::keep_on_screen(x, y, size),
        None => {
            let area = platform::primary_work_area();
            let margin = (SIDE_MARGIN * platform::window_scale(island.window())).round() as i32;
            let x = match placement.preset {
                1 => area.left + margin,
                2 => area.right - size.0 - margin,
                _ => area.left + (area.width() - size.0) / 2,
            };
            let y = if placement.preset == BOTTOM_CENTRE { area.bottom - size.1 } else { area.top };
            (x, y)
        }
    };
    island.window().set_position(PhysicalPosition::new(x, y));
    let grows_up = match placement.custom {
        Some(_) => in_lower_half(x, y, size),
        None => placement.preset == BOTTOM_CENTRE,
    };
    island.set_at_bottom(grows_up);
    shape(island, island.get_open());
}

fn in_lower_half(x: i32, y: i32, size: (i32, i32)) -> bool {
    let area = screen_of(x, y, size);
    y + size.1 / 2 > area.top + area.height() / 2
}

/// Cuts the window to the pill (resting or open), so clicks around it go to whatever is below.
pub fn shape(island: &Island, open: bool) {
    let scale = platform::window_scale(island.window());
    let edge = island.get_edge();
    let (window_width, window_height) = (island.get_open_width() + 2.0 * edge, island.get_open_height() + 2.0 * edge);
    let (width, height, radius) = if open {
        (island.get_open_width(), island.get_open_height(), island.get_open_radius())
    } else {
        (island.get_compact_width(), island.get_compact_height(), island.get_compact_radius())
    };
    let left = (window_width - width) / 2.0 - SOFT_EDGE;
    let top = if island.get_at_bottom() { window_height - height - edge } else { edge } - SOFT_EDGE;
    let px = |v: f32| (v * scale).round() as i32;
    platform::set_window_shape(
        island.window(),
        Area { left: px(left), top: px(top), right: px(left + width + 2.0 * SOFT_EDGE), bottom: px(top + height + 2.0 * SOFT_EDGE) },
        px(radius + SOFT_EDGE),
    );
    // Windows may leave what was on screen in the part it has just uncovered.
    island.window().request_redraw();
}

/// Follows the pointer while the island is dragged: `dx`/`dy` is how far (logical px) it moved
/// from where the press started, relative to the window, so moving the window by it keeps the
/// pill under the pointer.
pub fn drag_by(island: &Island, dx: f32, dy: f32) {
    platform::drag_window_by(island.window(), dx, dy, window_size(island));
}

/// The drag is over: picks the growing direction for the new spot and returns it for saving.
pub fn end_drag(island: &Island) -> (i32, i32) {
    let position = island.window().position();
    island.set_at_bottom(in_lower_half(position.x, position.y, window_size(island)));
    shape(island, island.get_open());
    (position.x, position.y)
}

/// Makes the island an overlay: no taskbar button, not in Alt+Tab, and clicking it does not
/// take the focus from the app being used. Safe to call after every `show()`.
pub fn make_overlay(island: &Island) {
    use slint::winit_030::WinitWindowAccessor;
    island.window().with_winit_window(|window| {
        #[cfg(windows)]
        {
            use slint::winit_030::winit::platform::windows::WindowExtWindows;
            window.set_skip_taskbar(true);
        }
        let _ = window;
    });
    platform::make_tool_window(island.window());
    island.window().request_redraw();
}
