//! One monitor's background.

use std::time::Duration;

use deskreel_core::fit::{Size, lay_out};
use deskreel_core::message::MonitorReport;
use deskreel_core::monitor::Monitor;
use deskreel_core::pause::Sight;
use deskreel_core::wallpaper::{Fit, Kind, Wallpaper};
use wayland_client::QueueHandle;
use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_output::{Transform, WlOutput};
use wayland_client::protocol::wl_subsurface::WlSubsurface;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_protocols::wp::color_representation::v1::client::wp_color_representation_surface_v1::WpColorRepresentationSurfaceV1;
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::ZwlrLayerSurfaceV1;

use super::layer::{Globals, LayerDesk};
use super::{Colours, Look};
use crate::film::{Layout, Turn, XRGB};
use crate::wayland::Facts;

/// A surface that shows pictures, at a place of its own.
pub struct Pane {
    pub surface: WlSurface,
    pub viewport: WpViewport,
    colours: Option<(WpColorRepresentationSurfaceV1, Colours)>,
    /// What the surface was last laid out for.
    laid_out: Option<(Size, Size)>,
}

pub struct Canvas {
    pub id: u32,
    pub output: WlOutput,
    pub facts: Facts,
    /// The output has told everything about itself.
    pub known: bool,
    pub stage: Option<Stage>,
}

/// What is on a monitor that has a wallpaper.
pub struct Stage {
    pub wallpaper: Wallpaper,
    pub kind: Kind,
    /// The film's number, once the player has one for it.
    pub film: Option<usize>,
    layer: ZwlrLayerSurfaceV1,
    back: Pane,
    /// Over the black back, when the film leaves bars.
    front: Option<(Pane, WlSubsurface)>,
    /// In the desktop's units, as the compositor gave it.
    pub size: Option<Size>,
    pub sight: Sight,
    /// Something is on the surface.
    pub painted: bool,
    pub counts: Counts,
}

#[derive(Debug, Default)]
pub struct Counts {
    pub handed: u64,
    pub shown: u64,
    pub dropped: u64,
    last: Option<Duration>,
    longest: Duration,
}

impl Counts {
    /// The compositor says that a picture was on the monitor.
    pub fn shown(&mut self, now: Duration) {
        self.shown += 1;
        if let Some(last) = self.last {
            self.longest = self.longest.max(now.saturating_sub(last));
        }
        self.last = Some(now);
    }

    /// A pause is not a gap.
    pub fn paused(&mut self) {
        self.last = None;
    }
}

impl Pane {
    pub fn new(surface: WlSurface, globals: &Globals, handle: &QueueHandle<LayerDesk>) -> Self {
        let viewport = globals.viewporter.get_viewport(&surface, handle, ());
        Pane { surface, viewport, colours: None, laid_out: None }
    }

    /// Attach a picture. The place is worked out again only when a size has changed.
    pub fn put(&mut self, buffer: &WlBuffer, size: Size, monitor: Size, lay: impl FnOnce(&mut Pane)) {
        if self.laid_out != Some((size, monitor)) {
            self.laid_out = Some((size, monitor));
            lay(self);
        }
        self.surface.attach(Some(buffer), 0, 0);
        self.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
    }

    /// Tell the compositor how to read the colours, or that there is nothing to tell. It refuses
    /// the former for pictures that are red, green and blue already.
    pub fn say_colours(&mut self, wanted: Option<Colours>, globals: &Globals, handle: &QueueHandle<LayerDesk>) {
        if self.colours.as_ref().map(|(_, c)| *c) == wanted {
            return;
        }
        if let Some((old, _)) = self.colours.take() {
            old.destroy();
        }
        if let (Some(colours), Some(manager)) = (wanted, &globals.colours) {
            let teller = manager.get_surface(&self.surface, handle, ());
            let (coefficients, range) = globals.spelled(colours);
            teller.set_coefficients_and_range(coefficients, range);
            self.colours = Some((teller, colours));
        }
    }

    fn destroy(&self) {
        if let Some((teller, _)) = &self.colours {
            teller.destroy();
        }
        self.viewport.destroy();
        self.surface.destroy();
    }
}

impl Stage {
    pub fn new(wallpaper: Wallpaper, kind: Kind, layer: ZwlrLayerSurfaceV1, back: Pane) -> Self {
        Stage {
            wallpaper,
            kind,
            film: None,
            layer,
            back,
            front: None,
            size: None,
            sight: Sight::default(),
            painted: false,
            counts: Counts::default(),
        }
    }

    /// The surface that asks for the next picture and that is committed last.
    pub fn pane(&mut self) -> &mut Pane {
        self.front.as_mut().map_or(&mut self.back, |(pane, _)| pane)
    }

    /// Make room for bars when the film needs them: black behind, the film in front of it.
    pub fn prepare(&mut self, black: &WlBuffer, globals: &Globals, handle: &QueueHandle<LayerDesk>) {
        if self.wallpaper.fit != Fit::Fit || self.kind != Kind::Film || self.front.is_some() {
            return;
        }
        let surface = globals.compositor.create_surface(handle, ());
        let empty = globals.compositor.create_region(handle, ());
        surface.set_input_region(Some(&empty));
        empty.destroy();
        let sub = globals.subcompositor.get_subsurface(&surface, &self.back.surface, handle, ());
        // the film must not wait for its back, which never changes
        sub.set_desync();
        self.front = Some((Pane::new(surface, globals, handle), sub));
        self.back.surface.attach(Some(black), 0, 0);
        self.back.surface.damage_buffer(0, 0, i32::MAX, i32::MAX);
    }

    /// Put a film's picture on the surface. The caller commits.
    pub fn put(&mut self, buffer: &WlBuffer, layout: &Layout, look: &Look) {
        let Some(monitor) = self.size else { return };
        let (fit, stored) = (self.wallpaper.fit, layout.size);
        // a converted picture is already upright and has square pixels
        let converted = layout.fourcc == XRGB;
        let turn = if converted { Turn::None } else { look.turn };
        let quarter = matches!(turn, Turn::Quarter | Turn::ThreeQuarters);
        let upright = if quarter { stored.turned() } else { stored };
        let pixel_shape = if converted { 1.0 } else { look.pixel_shape };
        let (cut, place) = lay_out(upright, if quarter { 1.0 / pixel_shape } else { pixel_shape }, monitor, fit);
        let back = self.front.is_some().then(|| self.back.surface.clone());
        let sub = self.front.as_ref().map(|(_, sub)| sub.clone());
        self.pane().put(buffer, stored, monitor, |pane| {
            pane.surface.set_buffer_transform(match turn {
                Turn::None => Transform::Normal,
                Turn::Quarter => Transform::_90,
                Turn::Half => Transform::_180,
                Turn::ThreeQuarters => Transform::_270,
            });
            pane.viewport.set_source(cut.x, cut.y, cut.width, cut.height);
            pane.viewport.set_destination(place.width as i32, place.height as i32);
            if let (Some(sub), Some(back)) = (sub, back) {
                // a subsurface moves when its parent is committed
                sub.set_position(place.x, place.y);
                back.commit();
            }
        });
        self.painted = true;
    }

    /// Put a still picture on the surface; it was drawn for this very monitor.
    pub fn put_still(&mut self, buffer: &WlBuffer, size: Size) {
        let Some(monitor) = self.size else { return };
        self.back.put(buffer, size, monitor, |pane| {
            pane.viewport.set_destination(monitor.width as i32, monitor.height as i32);
        });
        self.back.surface.commit();
        self.painted = true;
    }

    /// The compositor gave the surface a (new) size.
    pub fn resized(&mut self, size: Size) -> bool {
        if self.size == Some(size) {
            return false;
        }
        self.size = Some(size);
        self.back.laid_out = None;
        self.back.viewport.set_destination(size.width as i32, size.height as i32);
        if let Some((front, _)) = &mut self.front {
            front.laid_out = None;
        }
        true
    }

    /// Ask for the next picture again, without showing a new one.
    pub fn commit_empty(&mut self) {
        self.pane().surface.commit();
    }

    pub fn destroy(&self) {
        if let Some((pane, sub)) = &self.front {
            sub.destroy();
            pane.destroy();
        }
        self.layer.destroy();
        self.back.destroy();
    }
}

impl Canvas {
    pub fn monitor(&self) -> &Monitor {
        &self.facts.monitor
    }

    /// The monitor's real pixels.
    pub fn pixels(&self) -> Size {
        Size::new(self.facts.monitor.pixel_width, self.facts.monitor.pixel_height)
    }

    pub fn report(&self, hidden: bool) -> MonitorReport {
        let counts = self.stage.as_ref().map(|s| &s.counts);
        MonitorReport {
            name: self.facts.monitor.name.clone(),
            hidden,
            handed: counts.map_or(0, |c| c.handed),
            shown: counts.map_or(0, |c| c.shown),
            dropped: counts.map_or(0, |c| c.dropped),
            longest_gap_ms: counts.map_or(0.0, |c| c.longest.as_secs_f64() * 1e3),
        }
    }
}
