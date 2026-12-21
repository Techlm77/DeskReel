//! Which monitors there are, for the service: it has no connection to the compositor of its own.

use anyhow::Result;
use deskreel_core::fit::Size;
use deskreel_core::monitor::Monitor;
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_output::{self, Transform, WlOutput};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_manager_v1::ZxdgOutputManagerV1;
use wayland_protocols::xdg::xdg_output::zv1::client::zxdg_output_v1::{self, ZxdgOutputV1};

/// What an output says about itself, piece by piece.
#[derive(Debug, Default, Clone)]
pub struct Facts {
    pub monitor: Monitor,
    mode: Size,
    turned: bool,
}

impl Facts {
    pub fn learn(&mut self, event: wl_output::Event) {
        match event {
            wl_output::Event::Geometry { x, y, transform, .. } => {
                (self.monitor.x, self.monitor.y) = (x, y);
                self.turned = matches!(
                    transform,
                    WEnum::Value(Transform::_90 | Transform::_270 | Transform::Flipped90 | Transform::Flipped270)
                );
            }
            wl_output::Event::Mode { flags: WEnum::Value(flags), width, height, .. }
                if flags.contains(wl_output::Mode::Current) =>
            {
                self.mode = Size::new(width.max(0) as u32, height.max(0) as u32);
            }
            wl_output::Event::Name { name } => self.monitor.name = name,
            wl_output::Event::Description { description } => self.monitor.description = description,
            _ => {}
        }
        // the mode is how the monitor was built; how it hangs on the wall is what counts here
        let pixels = if self.turned { self.mode.turned() } else { self.mode };
        (self.monitor.pixel_width, self.monitor.pixel_height) = (pixels.width, pixels.height);
    }
}

#[derive(Default)]
struct List(Vec<Facts>);

pub fn monitors(connection: &Connection) -> Result<Vec<Monitor>> {
    let (globals, mut queue) = registry_queue_init::<List>(connection)?;
    let handle = queue.handle();
    let layout: Option<ZxdgOutputManagerV1> = globals.bind(&handle, 1..=3, ()).ok();
    let outputs: Vec<_> = globals
        .contents()
        .with_list(|list| list.iter().filter(|g| g.interface == "wl_output").map(|g| (g.name, g.version)).collect());
    let mut list = List(vec![Facts::default(); outputs.len()]);
    for (n, (name, version)) in outputs.iter().enumerate() {
        let output: WlOutput = globals.registry().bind(*name, (*version).min(4), &handle, n);
        if let Some(layout) = &layout {
            layout.get_xdg_output(&output, &handle, n);
        }
    }
    queue.roundtrip(&mut list)?;
    queue.roundtrip(&mut list)?;
    let mut monitors: Vec<_> = list.0.into_iter().map(|facts| facts.monitor).collect();
    monitors.sort_by_key(|m| (m.x, m.y));
    Ok(monitors)
}

impl Dispatch<WlOutput, usize> for List {
    fn event(list: &mut Self, _: &WlOutput, event: wl_output::Event, n: &usize, _: &Connection, _: &QueueHandle<Self>) {
        list.0[*n].learn(event);
    }
}

impl Dispatch<ZxdgOutputV1, usize> for List {
    fn event(
        list: &mut Self,
        _: &ZxdgOutputV1,
        event: zxdg_output_v1::Event,
        n: &usize,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let monitor = &mut list.0[*n].monitor;
        match event {
            zxdg_output_v1::Event::LogicalPosition { x, y } => (monitor.x, monitor.y) = (x, y),
            zxdg_output_v1::Event::LogicalSize { width, height } => {
                (monitor.width, monitor.height) = (width.max(0) as u32, height.max(0) as u32);
            }
            zxdg_output_v1::Event::Name { name } if monitor.name.is_empty() => monitor.name = name,
            _ => {}
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for List {
    fn event(
        _: &mut Self,
        _: &WlRegistry,
        _: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
    }
}
delegate_noop!(List: ZxdgOutputManagerV1);

#[cfg(test)]
mod tests {
    use super::*;

    fn geometry(transform: Transform) -> wl_output::Event {
        wl_output::Event::Geometry {
            x: 5,
            y: 6,
            physical_width: 1,
            physical_height: 1,
            subpixel: WEnum::Value(wl_output::Subpixel::Unknown),
            make: "a".into(),
            model: "b".into(),
            transform: WEnum::Value(transform),
        }
    }

    fn mode() -> wl_output::Event {
        wl_output::Event::Mode {
            flags: WEnum::Value(wl_output::Mode::Current),
            width: 1920,
            height: 1080,
            refresh: 60000,
        }
    }

    #[test]
    fn a_turned_monitor_is_taller_than_wide() {
        for (transform, size) in
            [(Transform::Normal, (1920, 1080)), (Transform::_90, (1080, 1920)), (Transform::_180, (1920, 1080))]
        {
            let mut facts = Facts::default();
            facts.learn(geometry(transform));
            facts.learn(mode());
            // a new mode alone, as when the resolution is changed
            facts.learn(mode());
            assert_eq!((facts.monitor.pixel_width, facts.monitor.pixel_height), size);
            assert_eq!((facts.monitor.x, facts.monitor.y), (5, 6));
        }
    }
}
