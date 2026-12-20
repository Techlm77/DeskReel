//! The background layer of compositors that have one: Hyprland, Sway, niri, labwc, COSMIC and
//! others. Nothing is drawn here. The decoder's picture is handed over as it is, and the
//! compositor cuts and scales it with everything else it puts on the screen.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use deskreel_core::fit::Size;
use deskreel_core::message::MonitorReport;
use deskreel_core::monitor::{Monitor, MonitorName, choice_for};
use deskreel_core::wallpaper::{Kind, Wallpaper, kind_of_file};
use wayland_client::globals::{GlobalList, GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_buffer::{self, WlBuffer};
use wayland_client::protocol::wl_callback::{self, WlCallback};
use wayland_client::protocol::wl_compositor::WlCompositor;
use wayland_client::protocol::wl_output::{self, WlOutput};
use wayland_client::protocol::wl_region::WlRegion;
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::protocol::wl_shm::WlShm;
use wayland_client::protocol::wl_shm_pool::WlShmPool;
use wayland_client::protocol::wl_subcompositor::WlSubcompositor;
use wayland_client::protocol::wl_subsurface::WlSubsurface;
use wayland_client::protocol::wl_surface::WlSurface;
use wayland_client::{Connection, Dispatch, EventQueue, Proxy, QueueHandle, WEnum, delegate_noop};
use wayland_protocols::wp::color_representation::v1::client::wp_color_representation_manager_v1::{
    self, WpColorRepresentationManagerV1,
};
use wayland_protocols::wp::color_representation::v1::client::wp_color_representation_surface_v1::{
    Coefficients, Range, WpColorRepresentationSurfaceV1,
};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1;
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1;
use wayland_protocols::wp::presentation_time::client::wp_presentation::WpPresentation;
use wayland_protocols::wp::presentation_time::client::wp_presentation_feedback::{self, WpPresentationFeedback};
use wayland_protocols::wp::viewporter::client::wp_viewport::WpViewport;
use wayland_protocols::wp::viewporter::client::wp_viewporter::WpViewporter;
use wayland_protocols_wlr::foreign_toplevel::v1::client::zwlr_foreign_toplevel_manager_v1::ZwlrForeignToplevelManagerV1;
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_shell_v1::{Layer, ZwlrLayerShellV1};
use wayland_protocols_wlr::layer_shell::v1::client::zwlr_layer_surface_v1::{self, Anchor, ZwlrLayerSurfaceV1};

use super::buffers::{Buffers, Key, Makers};
use super::canvas::{Canvas, Pane, Stage};
use super::windows::Windows;
use super::{Colours, Look, Matrix, Wanted};
use crate::film::{Frame, XRGB};
use crate::picture::{self, Sheet};
use crate::wayland::Facts;

/// What the compositor offers.
pub struct Globals {
    pub compositor: WlCompositor,
    pub subcompositor: WlSubcompositor,
    pub viewporter: WpViewporter,
    pub colours: Option<WpColorRepresentationManagerV1>,
    layers: ZwlrLayerShellV1,
    shm: WlShm,
    dmabuf: Option<ZwpLinuxDmabufV1>,
    presentation: Option<WpPresentation>,
    /// The pairs of matrix and range it can read. Another one would end the connection.
    can_read: HashSet<(u32, u32)>,
}

impl Globals {
    pub fn spelled(&self, colours: Colours) -> (Coefficients, Range) {
        let coefficients = match colours.matrix {
            Matrix::Bt601 => Coefficients::Bt601,
            Matrix::Bt709 => Coefficients::Bt709,
            Matrix::Bt2020 => Coefficients::Bt2020,
        };
        (coefficients, if colours.full_range { Range::Full } else { Range::Limited })
    }
}

/// What the player has to do about it.
pub enum News {
    /// A monitor needs a picture although none is due.
    Repaint { canvas: u32, film: usize },
    /// A still picture cannot be shown.
    Broken { file: PathBuf, words: String },
}

pub struct LayerDesk {
    connection: Connection,
    handle: QueueHandle<LayerDesk>,
    globals: Globals,
    everywhere: Option<Wallpaper>,
    choices: Vec<(MonitorName, Wallpaper)>,
    canvases: BTreeMap<u32, Canvas>,
    buffers: Buffers,
    black: WlBuffer,
    /// Files that cannot be shown: their monitors keep their own wallpaper.
    broken: HashSet<PathBuf>,
    /// Still pictures, until the compositor has taken them.
    sheets: Vec<(WlBuffer, Sheet)>,
    began: Instant,
    pub news: Vec<News>,
    pub windows: Windows,
}

impl LayerDesk {
    pub fn new(
        connection: &Connection,
        everywhere: Option<Wallpaper>,
        choices: Vec<(MonitorName, Wallpaper)>,
    ) -> Result<(Self, EventQueue<Self>)> {
        let (list, mut queue) = registry_queue_init::<Self>(connection)?;
        let handle = queue.handle();
        let globals = Globals::bind(&list, &handle)?;
        let sheet = Sheet::black()?;
        let black = buffer_of(&globals.shm, &sheet, &handle, false);
        let mut desk = LayerDesk {
            connection: connection.clone(),
            handle,
            globals,
            everywhere,
            choices,
            canvases: BTreeMap::new(),
            buffers: Buffers::default(),
            black,
            broken: HashSet::new(),
            sheets: Vec::new(),
            began: Instant::now(),
            news: Vec::new(),
            windows: Windows::default(),
        };
        let outputs: Vec<_> = list
            .contents()
            .with_list(|l| l.iter().filter(|g| g.interface == "wl_output").map(|g| (g.name, g.version)).collect());
        for (name, version) in outputs {
            desk.output_came(list.registry(), name, version);
        }
        // twice: the first answers may need a second question
        queue.roundtrip(&mut desk)?;
        queue.roundtrip(&mut desk)?;
        Ok((desk, queue))
    }

    fn now(&self) -> Duration {
        self.began.elapsed()
    }

    fn output_came(&mut self, registry: &WlRegistry, name: u32, version: u32) {
        let output = registry.bind(name, version.min(4), &self.handle, name);
        let canvas = Canvas { id: name, output, facts: Facts::default(), known: version < 2, stage: None };
        self.canvases.insert(name, canvas);
    }

    fn output_went(&mut self, name: u32) {
        if let Some(canvas) = self.canvases.remove(&name) {
            if let Some(stage) = &canvas.stage {
                stage.destroy();
            }
            self.buffers.canvas_gone(name);
            if canvas.output.version() >= 3 {
                canvas.output.release();
            }
            tracing::info!("the monitor {} is gone", canvas.monitor().name);
        }
    }

    /// Give every monitor its background that does not have one yet.
    pub fn arrange(&mut self) {
        let all: Vec<Monitor> = self.canvases.values().filter(|c| c.known).map(|c| c.monitor().clone()).collect();
        let ids: Vec<u32> = self.canvases.values().filter(|c| c.known && c.stage.is_none()).map(|c| c.id).collect();
        for id in ids {
            let canvas = &self.canvases[&id];
            let own = choice_for(canvas.monitor(), &all, &self.choices, |(name, _)| name).map(|(_, w)| w);
            let Some(wallpaper) = own.or(self.everywhere.as_ref()).cloned() else { continue };
            if self.broken.contains(&wallpaper.file) {
                continue;
            }
            let kind = match kind_of_file(&wallpaper.file) {
                Ok(kind) => kind,
                // the player reports a missing film itself, with better words
                Err(_) => Kind::Film,
            };
            let stage = self.stage(id, wallpaper, kind);
            let canvas = self.canvases.get_mut(&id).expect("it was there a moment ago");
            tracing::info!("the monitor {} shows {}", canvas.monitor().name, stage.wallpaper.file.display());
            canvas.stage = Some(stage);
        }
    }

    fn stage(&self, id: u32, wallpaper: Wallpaper, kind: Kind) -> Stage {
        let (globals, handle) = (&self.globals, &self.handle);
        let surface = globals.compositor.create_surface(handle, ());
        let output = &self.canvases[&id].output;
        let name = "deskreel".to_owned();
        let layer = globals.layers.get_layer_surface(&surface, Some(output), Layer::Background, name, handle, id);
        layer.set_anchor(Anchor::all());
        // under the panels too, not beside them
        layer.set_exclusive_zone(-1);
        // opaque, so that nothing behind it has to be drawn; and never in the way of the mouse
        let everything = globals.compositor.create_region(handle, ());
        everything.add(0, 0, i32::MAX, i32::MAX);
        surface.set_opaque_region(Some(&everything));
        let nothing = globals.compositor.create_region(handle, ());
        surface.set_input_region(Some(&nothing));
        everything.destroy();
        nothing.destroy();
        let back = Pane::new(surface.clone(), globals, handle);
        surface.commit();
        Stage::new(wallpaper, kind, layer, back)
    }

    /// The films that monitors want, with the sizes they need.
    pub fn wanted(&self) -> Vec<Wanted> {
        let mut list: Vec<Wanted> = Vec::new();
        for canvas in self.canvases.values() {
            let Some(stage) = canvas.stage.as_ref().filter(|s| s.kind == Kind::Film) else { continue };
            let size = (canvas.pixels(), stage.wallpaper.fit);
            match list.iter_mut().find(|w| w.file == stage.wallpaper.file) {
                Some(wanted) => wanted.monitors.push(size),
                None => list.push(Wanted { file: stage.wallpaper.file.clone(), monitors: vec![size] }),
            }
        }
        list
    }

    /// Take a file off every monitor.
    pub fn give_up(&mut self, file: &Path) {
        self.broken.insert(file.to_owned());
        for canvas in self.canvases.values_mut() {
            if let Some(stage) = canvas.stage.take_if(|s| s.wallpaper.file == file) {
                stage.destroy();
                self.buffers.canvas_gone(canvas.id);
            }
        }
    }

    /// No monitor shows anything.
    pub fn is_empty(&self) -> bool {
        self.canvases.values().all(|c| c.stage.is_none())
    }

    /// The player knows the film `file` as number `film`.
    pub fn name_film(&mut self, file: &PathBuf, film: usize) {
        for stage in self.canvases.values_mut().filter_map(|c| c.stage.as_mut()) {
            if stage.kind == Kind::Film && stage.wallpaper.file == *file {
                stage.film = Some(film);
            }
        }
    }

    /// Whether the compositor can be told about these colours. If not, the pictures have to be
    /// red, green and blue before it gets them, or films in HD would look slightly wrong.
    pub fn reads(&self, colours: Colours) -> bool {
        let (coefficients, range) = self.globals.spelled(colours);
        self.globals.can_read.contains(&(coefficients.into(), range.into()))
    }

    /// Whether any monitor with this film can be seen.
    pub fn seen(&mut self, film: usize, pace: Duration) -> bool {
        let now = self.now();
        let mut seen = false;
        for canvas in self.canvases.values_mut() {
            let covered = self.windows.cover(&canvas.output);
            if let Some(stage) = canvas.stage.as_mut().filter(|s| s.film == Some(film)) {
                seen |= stage.sight.seen(now, pace) && !covered;
            }
        }
        seen
    }

    /// A film stands still on purpose: what follows is not a gap.
    pub fn paused(&mut self, film: usize) {
        for stage in self.canvases.values_mut().filter_map(|c| c.stage.as_mut()) {
            if stage.film == Some(film) {
                stage.counts.paused();
            }
        }
    }

    /// Show a film's picture on all its monitors, or on one of them.
    pub fn show(&mut self, film: usize, run: u64, frame: &Frame, look: &Look, only: Option<u32>) {
        let now = self.now();
        let (globals, handle) = (&self.globals, &self.handle);
        let makers = Makers { shm: &globals.shm, dmabuf: globals.dmabuf.as_ref(), handle };
        let colours = (frame.layout.fourcc != XRGB).then_some(look.colours).filter(|c| self.reads(*c));
        for canvas in self.canvases.values_mut() {
            let id = canvas.id;
            let covered = self.windows.cover(&canvas.output);
            let Some(stage) = canvas.stage.as_mut().filter(|s| s.film == Some(film) && s.size.is_some()) else {
                continue;
            };
            let seen = stage.sight.seen(now, look.pace) && !covered;
            // a monitor gets its first picture in any case, to have something when it is uncovered
            if only.is_some_and(|o| o != id) || (only.is_none() && !seen && stage.painted) {
                continue;
            }
            let key = Key { film, run, picture: frame.id, canvas: id };
            let Some(buffer) = self.buffers.take(key, frame, &makers) else { continue };
            stage.prepare(&self.black, globals, handle);
            stage.put(&buffer, &frame.layout, look);
            stage.pane().say_colours(colours, globals, handle);
            ask(stage, globals, handle, id, now);
            stage.counts.handed += 1;
            stage.pane().surface.commit();
        }
        let _ = self.connection.flush();
    }

    /// A film's decoder has ended; its pictures are only kept while they are on a monitor.
    pub fn run_ended(&mut self, film: usize, run: u64) {
        self.buffers.run_ended(film, run);
    }

    /// Every monitor that has a wallpaper shows something.
    pub fn all_painted(&self) -> bool {
        let mut stages = self.canvases.values().filter_map(|c| c.stage.as_ref()).peekable();
        stages.peek().is_some() && stages.all(|s| s.painted)
    }

    fn draw_still(&mut self, id: u32) -> Result<()> {
        let Some(canvas) = self.canvases.get_mut(&id) else { return Ok(()) };
        let pixels = canvas.pixels();
        let Some(stage) = canvas.stage.as_mut() else { return Ok(()) };
        let size = if pixels.is_empty() { stage.size.unwrap_or_default() } else { pixels };
        let sheet = Sheet::draw(&picture::open(&stage.wallpaper.file)?, size, stage.wallpaper.fit)?;
        let buffer = buffer_of(&self.globals.shm, &sheet, &self.handle, true);
        stage.put_still(&buffer, size);
        self.sheets.push((buffer, sheet));
        // SAFETY: plain C function without arguments that matter; the opened picture was large,
        // and without this the allocator would keep it for a process that only waits
        unsafe { libc::malloc_trim(0) };
        Ok(())
    }

    pub fn report(&mut self, pace: Duration) -> Vec<MonitorReport> {
        let now = self.now();
        self.canvases
            .values_mut()
            .filter(|c| c.known)
            .map(|c| {
                let covered = self.windows.cover(&c.output);
                let hidden = covered || c.stage.as_mut().is_some_and(|s| !s.sight.seen(now, pace));
                c.report(hidden)
            })
            .collect()
    }
}

/// Ask when the next picture is welcome, and what became of this one.
fn ask(stage: &mut Stage, globals: &Globals, handle: &QueueHandle<LayerDesk>, id: u32, now: Duration) {
    if stage.sight.should_ask() {
        stage.pane().surface.frame(handle, id);
        stage.sight.ask(now);
    }
    if let Some(presentation) = &globals.presentation {
        presentation.feedback(&stage.pane().surface, handle, id);
    }
}

fn buffer_of(shm: &WlShm, sheet: &Sheet, handle: &QueueHandle<LayerDesk>, once: bool) -> WlBuffer {
    use std::os::fd::AsFd;
    let pool = shm.create_pool(sheet.file.as_fd(), Sheet::bytes(sheet.size) as i32, handle, ());
    let (width, height) = (sheet.size.width as i32, sheet.size.height as i32);
    let stride = Sheet::stride(sheet.size) as i32;
    let format = wayland_client::protocol::wl_shm::Format::Xrgb8888;
    let buffer = pool.create_buffer(0, width, height, stride, format, handle, Still { once });
    pool.destroy();
    buffer
}

/// A buffer that is not a film's. The black one is used for ever, a picture's only `once`.
pub struct Still {
    once: bool,
}

impl Globals {
    fn bind(list: &GlobalList, handle: &QueueHandle<LayerDesk>) -> Result<Self> {
        let colours: Option<WpColorRepresentationManagerV1> = list.bind(handle, 1..=1, ()).ok();
        // its windows come as events; the list itself is not needed again
        let _: Result<ZwlrForeignToplevelManagerV1, _> = list.bind(handle, 1..=3, ());
        Ok(Globals {
            compositor: list.bind(handle, 4..=6, ())?,
            subcompositor: list.bind(handle, 1..=1, ())?,
            viewporter: list
                .bind(handle, 1..=1, ())
                .context("This desktop cannot scale pictures for other programs.")?,
            layers: list.bind(handle, 1..=4, ()).context(
                "This desktop does not let other programs draw its background. DeskReel works on KDE Plasma 6, \
                 Hyprland, Sway, niri, labwc and COSMIC.",
            )?,
            shm: list.bind(handle, 1..=1, ())?,
            dmabuf: list.bind(handle, 3..=4, ()).ok(),
            presentation: list.bind(handle, 1..=1, ()).ok(),
            colours,
            can_read: HashSet::new(),
        })
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for LayerDesk {
    fn event(
        desk: &mut Self,
        registry: &WlRegistry,
        event: wl_registry::Event,
        _: &GlobalListContents,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        match event {
            wl_registry::Event::Global { name, interface, version } if interface == "wl_output" => {
                desk.output_came(registry, name, version);
            }
            wl_registry::Event::GlobalRemove { name } => desk.output_went(name),
            _ => {}
        }
    }
}

impl Dispatch<WlOutput, u32> for LayerDesk {
    fn event(desk: &mut Self, _: &WlOutput, event: wl_output::Event, id: &u32, _: &Connection, _: &QueueHandle<Self>) {
        let Some(canvas) = desk.canvases.get_mut(id) else { return };
        if let wl_output::Event::Done = event {
            canvas.known = true;
        } else {
            canvas.facts.learn(event);
        }
    }
}

impl Dispatch<ZwlrLayerSurfaceV1, u32> for LayerDesk {
    fn event(
        desk: &mut Self,
        layer: &ZwlrLayerSurfaceV1,
        event: zwlr_layer_surface_v1::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let Some(stage) = desk.canvases.get_mut(id).and_then(|c| c.stage.as_mut()) else { return };
        match event {
            zwlr_layer_surface_v1::Event::Configure { serial, width, height } => {
                layer.ack_configure(serial);
                if !stage.resized(Size::new(width, height)) {
                    return;
                }
                let stage_file = stage.wallpaper.file.clone();
                if stage.kind == Kind::Picture {
                    if let Err(e) = desk.draw_still(*id) {
                        let file = stage_file;
                        desk.news.push(News::Broken { file, words: format!("{e:#}") });
                    }
                } else if let Some(film) = stage.film {
                    desk.news.push(News::Repaint { canvas: *id, film });
                }
            }
            zwlr_layer_surface_v1::Event::Closed => {
                // the compositor wants it gone; if the monitor stays, it gets a new one
                stage.destroy();
                desk.buffers.canvas_gone(*id);
                if let Some(canvas) = desk.canvases.get_mut(id) {
                    canvas.stage = None;
                    // not before the output has spoken again, or the two would go round in circles
                    canvas.known = false;
                }
            }
            _ => {}
        }
    }
}

impl Dispatch<WlCallback, u32> for LayerDesk {
    fn event(
        desk: &mut Self,
        _: &WlCallback,
        event: wl_callback::Event,
        id: &u32,
        _: &Connection,
        handle: &QueueHandle<Self>,
    ) {
        let now = desk.now();
        let Some(stage) = desk.canvases.get_mut(id).and_then(|c| c.stage.as_mut()) else { return };
        if !matches!(event, wl_callback::Event::Done { .. }) {
            return;
        }
        let was_seen = stage.sight.is_seen();
        if stage.sight.answered(now) {
            stage.pane().surface.frame(handle, *id);
            stage.sight.ask(now);
            stage.commit_empty();
        } else if !was_seen {
            stage.counts.paused();
        }
    }
}

impl Dispatch<WlBuffer, Key> for LayerDesk {
    fn event(desk: &mut Self, _: &WlBuffer, event: wl_buffer::Event, key: &Key, _: &Connection, _: &QueueHandle<Self>) {
        if let wl_buffer::Event::Release = event {
            desk.buffers.released(*key);
        }
    }
}

impl Dispatch<WlBuffer, Still> for LayerDesk {
    fn event(
        desk: &mut Self,
        buffer: &WlBuffer,
        event: wl_buffer::Event,
        still: &Still,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let (wl_buffer::Event::Release, true) = (event, still.once) {
            // the compositor has its own copy now, and the surface keeps showing it
            buffer.destroy();
            desk.sheets.retain(|(b, _)| b != buffer);
        }
    }
}

impl Dispatch<WpPresentationFeedback, u32> for LayerDesk {
    fn event(
        desk: &mut Self,
        _: &WpPresentationFeedback,
        event: wp_presentation_feedback::Event,
        id: &u32,
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        let now = desk.now();
        let Some(stage) = desk.canvases.get_mut(id).and_then(|c| c.stage.as_mut()) else { return };
        match event {
            wp_presentation_feedback::Event::Presented { .. } => stage.counts.shown(now),
            wp_presentation_feedback::Event::Discarded => stage.counts.dropped += 1,
            _ => {}
        }
    }
}

impl Dispatch<WpColorRepresentationManagerV1, ()> for LayerDesk {
    fn event(
        desk: &mut Self,
        _: &WpColorRepresentationManagerV1,
        event: wp_color_representation_manager_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let wp_color_representation_manager_v1::Event::SupportedCoefficientsAndRanges { coefficients, range } = event
            && let (WEnum::Value(coefficients), WEnum::Value(range)) = (coefficients, range)
        {
            desk.globals.can_read.insert((coefficients.into(), range.into()));
        }
    }
}

delegate_noop!(LayerDesk: WlCompositor);
delegate_noop!(LayerDesk: WlSubcompositor);
delegate_noop!(LayerDesk: WlSubsurface);
delegate_noop!(LayerDesk: WlRegion);
delegate_noop!(LayerDesk: WlShmPool);
delegate_noop!(LayerDesk: WpViewporter);
delegate_noop!(LayerDesk: WpViewport);
delegate_noop!(LayerDesk: ZwlrLayerShellV1);
delegate_noop!(LayerDesk: WpColorRepresentationSurfaceV1);
delegate_noop!(LayerDesk: ignore WlShm);
delegate_noop!(LayerDesk: ignore WlSurface);
delegate_noop!(LayerDesk: ignore ZwpLinuxDmabufV1);
delegate_noop!(LayerDesk: ignore ZwpLinuxBufferParamsV1);
delegate_noop!(LayerDesk: ignore WpPresentation);
