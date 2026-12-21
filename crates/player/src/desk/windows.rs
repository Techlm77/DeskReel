//! Windows over the wallpaper, for compositors that go on asking for pictures under them.
//!
//! Hyprland does: it answers every surface of a monitor, covered or not. It tells taskbars which
//! windows there are, though. That list does not say on which workspace a window is, so only one
//! kind of window is sure to cover its monitor: the one in use, when it is fullscreen. On a
//! compositor that stops asking by itself this is never wrong either, only not needed.

use std::collections::HashMap;

use wayland_client::backend::ObjectId;
use wayland_client::protocol::wl_output::WlOutput;
use wayland_client::{Connection, Dispatch, Proxy, QueueHandle, event_created_child};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_handle_v1::{
    self, ZwlrForeignToplevelHandleV1,
};
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::{
    self, EVT_TOPLEVEL_OPCODE, ZwlrForeignToplevelManagerV1,
};

use super::layer::LayerDesk;

const ACTIVATED: u32 = 2;
const FULLSCREEN: u32 = 3;

#[derive(Debug, Default)]
struct Window {
    outputs: Vec<ObjectId>,
    in_use: bool,
    fullscreen: bool,
}

/// All windows, as far as the compositor tells.
#[derive(Debug, Default)]
pub struct Windows(HashMap<ObjectId, Window>);

impl Windows {
    pub fn cover(&self, output: &WlOutput) -> bool {
        self.0.values().any(|w| w.in_use && w.fullscreen && w.outputs.contains(&output.id()))
    }
}

/// The states come as one row of 32-bit numbers.
fn states(row: &[u8]) -> Window {
    let has = |state| row.as_chunks::<4>().0.iter().any(|b| u32::from_ne_bytes([b[0], b[1], b[2], b[3]]) == state);
    Window { outputs: Vec::new(), in_use: has(ACTIVATED), fullscreen: has(FULLSCREEN) }
}

impl Dispatch<ZwlrForeignToplevelManagerV1, ()> for LayerDesk {
    fn event(
        desk: &mut Self,
        _: &ZwlrForeignToplevelManagerV1,
        event: zwlr_foreign_toplevel_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwlr_foreign_toplevel_manager_v1::Event::Toplevel { toplevel } = event {
            desk.windows.0.insert(toplevel.id(), Window::default());
        }
    }

    event_created_child!(LayerDesk, ZwlrForeignToplevelManagerV1, [
        EVT_TOPLEVEL_OPCODE => (ZwlrForeignToplevelHandleV1, ()),
    ]);
}

impl Dispatch<ZwlrForeignToplevelHandleV1, ()> for LayerDesk {
    fn event(
        desk: &mut Self,
        handle: &ZwlrForeignToplevelHandleV1,
        event: zwlr_foreign_toplevel_handle_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwlr_foreign_toplevel_handle_v1::Event;
        let id = handle.id();
        if let Event::Closed = event {
            desk.windows.0.remove(&id);
            handle.destroy();
            return;
        }
        let Some(window) = desk.windows.0.get_mut(&id) else { return };
        match event {
            Event::OutputEnter { output } => window.outputs.push(output.id()),
            Event::OutputLeave { output } => window.outputs.retain(|o| *o != output.id()),
            Event::State { state } => {
                let outputs = std::mem::take(&mut window.outputs);
                *window = Window { outputs, ..states(&state) };
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_fullscreen_window_in_use_counts() {
        let row = |list: &[u32]| list.iter().flat_map(|n| n.to_ne_bytes()).collect::<Vec<u8>>();
        let window = states(&row(&[0, ACTIVATED, FULLSCREEN]));
        assert!(window.in_use && window.fullscreen);
        let window = states(&row(&[FULLSCREEN]));
        assert!(!window.in_use && window.fullscreen);
        assert!(!states(&[]).in_use);
    }
}
