//! Which of Plasma's monitors are switched off. Plasma tells its wallpaper nothing about that, and
//! goes on drawing nothing at full pace, so KWin is asked.
//!
//! The protocol is KDE's own and not meant for everybody. It is used only to listen, and without
//! it (or with another version of it) films simply go on while a monitor sleeps.

use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, EventQueue, QueueHandle, delegate_noop};
use wayland_protocols_plasma::dpms::client::org_kde_kwin_dpms::{self, OrgKdeKwinDpms};
use wayland_protocols_plasma::dpms::client::org_kde_kwin_dpms_manager::OrgKdeKwinDpmsManager;

#[derive(Default)]
pub struct Dark {
    manager: Option<OrgKdeKwinDpmsManager>,
    /// The output's number, its name and whether it is off.
    monitors: Vec<(u32, String, bool)>,
}

impl Dark {
    pub fn watch(connection: &Connection) -> anyhow::Result<(Dark, EventQueue<Dark>)> {
        let (globals, mut queue) = registry_queue_init::<Dark>(connection)?;
        let handle = queue.handle();
        let manager: Option<OrgKdeKwinDpmsManager> = globals.bind(&handle, 1..=1, ()).ok();
        let mut dark = Dark { manager, monitors: Vec::new() };
        let outputs: Vec<_> = globals.contents().with_list(|list| {
            list.iter().filter(|g| g.interface == "wl_output").map(|g| (g.name, g.version)).collect()
        });
        for (name, version) in outputs {
            dark.output_came(globals.registry(), name, version, &handle);
        }
        queue.roundtrip(&mut dark)?;
        queue.roundtrip(&mut dark)?;
        Ok((dark, queue))
    }

    fn output_came(&mut self, registry: &WlRegistry, name: u32, version: u32, handle: &QueueHandle<Self>) {
        let Some(manager) = &self.manager else { return };
        let output: WlOutput = registry.bind(name, version.min(4), handle, name);
        manager.get(&output, handle, name);
        self.monitors.push((name, String::new(), false));
    }

    pub fn monitors(&self) -> impl Iterator<Item = (&str, bool)> {
        self.monitors.iter().map(|(_, name, dark)| (name.as_str(), *dark))
    }

    fn change(&mut self, id: u32, change: impl FnOnce(&mut (u32, String, bool))) {
        if let Some(monitor) = self.monitors.iter_mut().find(|(i, _, _)| *i == id) {
            change(monitor);
        }
    }
}

impl Dispatch<OrgKdeKwinDpms, u32> for Dark {
    fn event(
        dark: &mut Self,
        _: &OrgKdeKwinDpms,
        event: org_kde_kwin_dpms::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let org_kde_kwin_dpms::Event::Mode { mode } = event {
            // 0 is "on", everything else some kind of sleep
            dark.change(*id, |m| m.2 = u32::from(mode) != 0);
        }
    }
}

impl Dispatch<WlOutput, u32> for Dark {
    fn event(dark: &mut Self, _: &WlOutput, event: wl_output::Event, id: &u32, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_output::Event::Name { name } = event {
            dark.change(*id, |m| m.1 = name);
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Dark {
    fn event(
        dark: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global { name, interface, version } if interface == "wl_output" => {
                dark.output_came(registry, name, version, handle);
            }
            wl_registry::Event::GlobalRemove { name } => dark.monitors.retain(|(id, _, _)| *id != name),
            _ => {}
        }
    }
}
delegate_noop!(Dark: OrgKdeKwinDpmsManager);
