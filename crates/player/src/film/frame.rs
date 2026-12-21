//! One decoded picture, and how another program can read it.

use std::os::fd::{BorrowedFd, RawFd};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use deskreel_core::fit::Size;
use gstreamer as gst;
use gstreamer_allocators as alloc;
use gstreamer_video as video;

/// "XR24": red, green and blue in one plane, the one layout every desktop takes.
pub const XRGB: u32 = u32::from_le_bytes(*b"XR24");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Memory {
    /// On the graphics card.
    Card,
    /// In memory that another process can map.
    Shared,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Layout {
    pub size: Size,
    pub fourcc: u32,
    pub modifier: u64,
    pub memory: Memory,
    /// Offset and stride of each plane, the offset counted from the start of the plane's file.
    pub planes: Vec<(u32, u32)>,
    /// The plane's file, as an index into the picture's memories.
    files: Vec<usize>,
}

#[derive(Debug, Clone)]
pub struct Frame {
    buffer: gst::Buffer,
    pub layout: Layout,
    /// When it is shown, counted from the start of the pipeline.
    pub at: Duration,
    /// Which picture memory this is. Decoders use a handful over and over, and a file number can
    /// be reused for another one, so the number of the file itself (its inode) is what counts.
    pub id: u64,
}

fn file_of(memory: &gst::MemoryRef) -> Option<RawFd> {
    if let Some(m) = memory.downcast_memory_ref::<alloc::DmaBufMemory>() {
        return Some(m.fd());
    }
    memory.downcast_memory_ref::<alloc::FdMemory>().map(|m| m.fd())
}

impl Frame {
    pub fn new(sample: &gst::Sample, at: Duration) -> Result<Self> {
        let buffer = sample.buffer_owned().context("a sample without a picture")?;
        let caps = sample.caps().context("a picture without a format")?;
        let on_card = caps.features(0).is_some_and(|f| f.contains("memory:DMABuf"));
        let (size, fourcc, modifier, planes) = if on_card {
            let info = video::VideoInfoDmaDrm::from_caps(caps)?;
            let meta = buffer.meta::<video::VideoMeta>().context("a picture without a layout")?;
            let planes = meta.offset().iter().zip(meta.stride()).map(|(o, s)| (*o, *s)).collect::<Vec<_>>();
            (Size::new(info.width(), info.height()), info.fourcc(), info.modifier(), planes)
        } else {
            let info = video::VideoInfo::from_caps(caps)?;
            let planes = match buffer.meta::<video::VideoMeta>() {
                Some(meta) => meta.offset().iter().zip(meta.stride()).map(|(o, s)| (*o, *s)).collect(),
                None => info.offset().iter().zip(info.stride()).map(|(o, s)| (*o, *s)).collect::<Vec<_>>(),
            };
            (Size::new(info.width(), info.height()), XRGB, 0, planes)
        };
        let mut layout = Layout {
            size,
            fourcc,
            modifier,
            memory: if on_card { Memory::Card } else { Memory::Shared },
            planes: Vec::new(),
            files: Vec::new(),
        };
        for (offset, stride) in planes {
            let (range, skip) = buffer.find_memory(offset..offset + 1).context("a plane outside its picture")?;
            let memory = buffer.peek_memory(range.start);
            layout.planes.push(((skip + memory.offset()) as u32, stride as u32));
            layout.files.push(range.start);
        }
        let Some(file) = file_of(buffer.peek_memory(0)) else { bail!("a picture that cannot be shared") };
        let id = inode(file)?;
        Ok(Frame { buffer, layout, at, id })
    }

    pub fn file(&self, plane: usize) -> BorrowedFd<'_> {
        let memory = self.buffer.peek_memory(self.layout.files[plane]);
        // SAFETY: the file belongs to the buffer, and the borrow keeps the buffer alive; `new`
        // has already refused memories without one
        unsafe { BorrowedFd::borrow_raw(file_of(memory).expect("checked when the frame was made")) }
    }

    /// How long the file behind the first plane is.
    pub fn file_size(&self) -> usize {
        self.buffer.peek_memory(0).maxsize()
    }
}

fn inode(file: RawFd) -> Result<u64> {
    // SAFETY: an all-zero stat is a valid value, and fstat only writes into it
    let mut stat: libc::stat = unsafe { std::mem::zeroed() };
    if unsafe { libc::fstat(file, &mut stat) } != 0 {
        return Err(std::io::Error::last_os_error()).context("looking at a picture's memory");
    }
    Ok(stat.st_ino)
}
