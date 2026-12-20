//! One monitor's stream of pictures.

use std::cell::RefCell;
use std::os::fd::{AsRawFd, OwnedFd};
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::Result;
use deskreel_core::fit::Size;
use deskreel_core::message::MonitorReport;
use pipewire as pw;
use pw::spa;
use pw::stream::{StreamFlags, StreamListener, StreamRc, StreamState};

use super::pods;
use crate::film::{Frame, Memory};

/// One picture memory, as another program needs to know it. The files are copies of our own, so
/// the memory can be offered again at any time, whoever writes to it meanwhile.
#[derive(Debug)]
pub struct Picture {
    pub id: u64,
    pub size: Size,
    pub modifier: u64,
    pub on_card: bool,
    pub planes: Vec<Plane>,
    length: usize,
}

#[derive(Debug)]
pub struct Plane {
    file: OwnedFd,
    offset: u32,
    pub stride: u32,
}

impl Picture {
    pub fn of(frame: &Frame) -> Result<Self> {
        let layout = &frame.layout;
        let planes = layout.planes.iter().enumerate().map(|(n, (offset, stride))| {
            Ok(Plane { file: frame.file(n).try_clone_to_owned()?, offset: *offset, stride: *stride })
        });
        Ok(Picture {
            id: frame.id,
            size: layout.size,
            modifier: layout.modifier,
            on_card: layout.memory == Memory::Card,
            planes: planes.collect::<Result<_>>()?,
            length: frame.file_size(),
        })
    }
}

/// What the stream's callbacks and the desk both use. Everything runs on one thread.
struct Shared {
    pictures: Rc<Vec<PictureRef>>,
    /// PipeWire's handles for the pictures; `free` are those that it has given back to us.
    handles: Vec<(u64, *mut pw::sys::pw_buffer)>,
    free: Vec<*mut pw::sys::pw_buffer>,
    watched: bool,
    ready: bool,
    count: u64,
    shown: u64,
    dropped: u64,
    last: Option<Instant>,
    longest: Duration,
}

/// A picture's description without its files, which stay with the desk.
struct PictureRef {
    id: u64,
    on_card: bool,
    length: usize,
    planes: Vec<(i32, u32, u32)>,
    _files: Vec<OwnedFd>,
}

pub struct Stream {
    stream: StreamRc,
    _listener: StreamListener<()>,
    shared: Rc<RefCell<Shared>>,
    size: Size,
    told: bool,
}

impl Stream {
    pub fn offer(core: &pw::core::CoreRc, monitor: &str, pictures: &[Picture]) -> Result<Self> {
        let first = &pictures[0];
        let size = first.size;
        let properties = pw::properties::properties! {
            // what KWin's own streams are, and what the session manager links a viewer to
            *pw::keys::MEDIA_CLASS => "Video/Source",
            *pw::keys::NODE_NAME => format!("deskreel-{monitor}"),
            *pw::keys::NODE_DESCRIPTION => format!("DeskReel wallpaper on {monitor}"),
        };
        let stream = StreamRc::new(core.clone(), &format!("deskreel-{monitor}"), properties)?;
        let refs = pictures.iter().map(|p| {
            let files = p.planes.iter().map(|plane| plane.file.try_clone()).collect::<std::io::Result<Vec<_>>>()?;
            let planes = files.iter().zip(&p.planes).map(|(f, p)| (f.as_raw_fd(), p.offset, p.stride)).collect();
            Ok(PictureRef { id: p.id, on_card: p.on_card, length: p.length, planes, _files: files })
        });
        let shared = Rc::new(RefCell::new(Shared {
            pictures: Rc::new(refs.collect::<Result<_>>()?),
            handles: Vec::new(),
            free: Vec::new(),
            watched: false,
            ready: false,
            count: 0,
            shown: 0,
            dropped: 0,
            last: None,
            longest: Duration::ZERO,
        }));
        let (buffers, header) = (pods::buffers(first, pictures.len())?, pods::header()?);
        let (for_state, for_add, for_remove) = (shared.clone(), shared.clone(), shared.clone());
        let listener = stream
            .add_local_listener::<()>()
            .state_changed(move |_, (), old, new| {
                tracing::debug!("stream: {old:?} to {new:?}");
                let mut shared = for_state.borrow_mut();
                shared.ready = matches!(new, StreamState::Paused | StreamState::Streaming);
                shared.watched = new == StreamState::Streaming;
                shared.last = None;
            })
            .param_changed(move |stream, (), id, param| {
                if param.is_some()
                    && id == spa::param::ParamType::Format.as_raw()
                    && let Err(e) = stream.update_params(&mut [buffers.pod(), header.pod()])
                {
                    tracing::warn!("PipeWire does not take the pictures: {e}");
                }
            })
            .add_buffer(move |_, (), buffer| for_add.borrow_mut().add(buffer))
            .remove_buffer(move |_, (), buffer| for_remove.borrow_mut().remove(buffer))
            .register()?;
        let format = pods::format(size, first.on_card.then_some(first.modifier))?;
        // we set the pace: a picture is sent when it is due, and nothing runs in between
        let flags = StreamFlags::DRIVER | StreamFlags::ALLOC_BUFFERS;
        stream.connect(spa::utils::Direction::Output, None, flags, &mut [format.pod()])?;
        Ok(Stream { stream, _listener: listener, shared, size, told: false })
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Plasma is connected and wants pictures.
    pub fn is_watched(&self) -> bool {
        self.shared.borrow().watched
    }

    /// Plasma shows the film. The first picture alone is not enough: Plasma only sets up its side
    /// when it comes, and draws with one of the next.
    pub fn was_watched(&self) -> bool {
        self.shared.borrow().shown >= 4
    }

    /// The stream's number and serial, once, when PipeWire has given them.
    pub fn tell(&mut self) -> Option<(u32, u64)> {
        if self.told || !self.shared.borrow().ready {
            return None;
        }
        let serial = self.stream.properties().get("object.serial")?.parse().ok()?;
        self.told = true;
        Some((self.stream.node_id(), serial))
    }

    pub fn show(&mut self, frame: &Frame) {
        let mut shared = self.shared.borrow_mut();
        if !shared.watched {
            return;
        }
        loop {
            // SAFETY: the stream is alive; a null pointer says that there is nothing more
            let buffer = unsafe { self.stream.dequeue_raw_buffer() };
            if buffer.is_null() {
                break;
            }
            shared.free.push(buffer);
        }
        shared.count += 1;
        let Some(buffer) = shared.take_free(frame.id) else {
            shared.dropped += 1;
            return;
        };
        shared.describe(buffer, frame);
        shared.note_shown();
        drop(shared);
        // SAFETY: the buffer was dequeued above and is queued exactly once
        unsafe { self.stream.queue_raw_buffer(buffer) };
        if let Err(e) = self.stream.trigger_process() {
            tracing::debug!("sending a picture: {e}");
        }
    }

    pub fn report(&self, report: &mut MonitorReport) {
        let shared = self.shared.borrow();
        report.handed = shared.count;
        report.shown = shared.shown;
        report.dropped = shared.dropped;
        report.longest_gap_ms = shared.longest.as_secs_f64() * 1e3;
    }
}

impl Shared {
    /// PipeWire asks for the memory behind one of its buffers: give it the next picture that has
    /// none yet.
    fn add(&mut self, buffer: *mut pw::sys::pw_buffer) {
        let pictures = self.pictures.clone();
        let Some(picture) = pictures.iter().find(|p| !self.handles.iter().any(|(id, _)| *id == p.id)) else {
            tracing::warn!("PipeWire wants more pictures than there are");
            return;
        };
        // SAFETY: PipeWire hands over a valid buffer with the planes that were asked for, and
        // reads what is written here after this callback has returned. The files stay open as long
        // as `self.pictures`, which lives longer than the stream
        unsafe {
            let spa_buffer = &mut *(*buffer).buffer;
            let datas = std::slice::from_raw_parts_mut(spa_buffer.datas, spa_buffer.n_datas as usize);
            for (data, (file, offset, stride)) in datas.iter_mut().zip(&picture.planes) {
                data.type_ = if picture.on_card { spa::sys::SPA_DATA_DmaBuf } else { spa::sys::SPA_DATA_MemFd };
                data.flags = spa::sys::SPA_DATA_FLAG_READABLE;
                data.fd = i64::from(*file);
                data.mapoffset = 0;
                data.maxsize = picture.length as u32;
                data.data = std::ptr::null_mut();
                let chunk = &mut *data.chunk;
                (chunk.offset, chunk.stride, chunk.size) = (*offset, *stride as i32, picture.length as u32);
            }
        }
        self.handles.push((picture.id, buffer));
    }

    fn remove(&mut self, buffer: *mut pw::sys::pw_buffer) {
        self.handles.retain(|(_, b)| *b != buffer);
        self.free.retain(|b| *b != buffer);
    }

    fn take_free(&mut self, id: u64) -> Option<*mut pw::sys::pw_buffer> {
        let (_, buffer) = *self.handles.iter().find(|(i, _)| *i == id)?;
        let place = self.free.iter().position(|b| *b == buffer)?;
        Some(self.free.swap_remove(place))
    }

    fn describe(&self, buffer: *mut pw::sys::pw_buffer, frame: &Frame) {
        // SAFETY: a buffer we have dequeued is ours until it is queued again; its header is there
        // only if its type and size say so, which is checked
        unsafe {
            let spa_buffer = &mut *(*buffer).buffer;
            let datas = std::slice::from_raw_parts_mut(spa_buffer.datas, spa_buffer.n_datas as usize);
            for (data, (offset, stride)) in datas.iter_mut().zip(&frame.layout.planes) {
                let chunk = &mut *data.chunk;
                (chunk.offset, chunk.stride, chunk.flags) = (*offset, *stride as i32, 0);
                chunk.size = stride * frame.layout.size.height;
            }
            let metas = std::slice::from_raw_parts(spa_buffer.metas, spa_buffer.n_metas as usize);
            for meta in metas {
                let room = meta.size as usize >= std::mem::size_of::<spa::sys::spa_meta_header>();
                if meta.type_ == spa::sys::SPA_META_Header && room && !meta.data.is_null() {
                    let header = &mut *meta.data.cast::<spa::sys::spa_meta_header>();
                    *header = std::mem::zeroed();
                    header.pts = frame.at.as_nanos() as i64;
                    header.seq = self.count;
                }
            }
        }
    }

    fn note_shown(&mut self) {
        let now = Instant::now();
        if let Some(last) = self.last {
            self.longest = self.longest.max(now - last);
        }
        self.last = Some(now);
        self.shown += 1;
    }
}
