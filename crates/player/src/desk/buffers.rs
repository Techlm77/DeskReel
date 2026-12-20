//! The compositor's view of the decoder's pictures.
//!
//! A decoder uses a handful of picture memories over and over. Each gets one `wl_buffer` for every
//! monitor, made once and used again: if one were shown on two monitors, its release would mean
//! nothing. A picture goes back to the decoder when the last monitor has let go of it, and nothing
//! here ever waits for that.

use std::collections::HashMap;

use wayland_client::protocol::wl_buffer::WlBuffer;
use wayland_client::protocol::wl_shm::{self, WlShm};
use wayland_client::QueueHandle;
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_buffer_params_v1::Flags;
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1::ZwpLinuxDmabufV1;

use super::layer::LayerDesk;
use crate::film::{Frame, Memory};

/// Which buffer: a film's run, the picture's memory, and the monitor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Key {
    pub film: usize,
    pub run: u64,
    pub picture: u64,
    pub canvas: u32,
}

#[derive(Default)]
pub struct Buffers {
    made: HashMap<Key, WlBuffer>,
    /// Pictures the compositor may still read, and on how many monitors.
    held: HashMap<(usize, u64, u64), (Frame, Vec<u32>)>,
    /// The newest run of each film; older ones are only waiting to be let go of.
    runs: HashMap<usize, u64>,
}

pub struct Makers<'a> {
    pub shm: &'a WlShm,
    pub dmabuf: Option<&'a ZwpLinuxDmabufV1>,
    pub handle: &'a QueueHandle<LayerDesk>,
}

impl Buffers {
    /// The buffer of a picture for one monitor, and the note that it is in use.
    pub fn take(&mut self, key: Key, frame: &Frame, makers: &Makers) -> Option<WlBuffer> {
        self.runs.insert(key.film, key.run);
        let buffer = match self.made.get(&key) {
            Some(buffer) => buffer.clone(),
            None => {
                let buffer = make(key, frame, makers)?;
                self.made.insert(key, buffer.clone());
                buffer
            }
        };
        let (_, monitors) = self
            .held
            .entry((key.film, key.run, key.picture))
            .or_insert_with(|| (frame.clone(), Vec::new()));
        if !monitors.contains(&key.canvas) {
            monitors.push(key.canvas);
        }
        Some(buffer)
    }

    /// The compositor is done with a buffer.
    pub fn released(&mut self, key: Key) {
        let picture = (key.film, key.run, key.picture);
        if let Some((_, monitors)) = self.held.get_mut(&picture) {
            monitors.retain(|c| *c != key.canvas);
            if monitors.is_empty() {
                self.held.remove(&picture);
            }
        }
        if self.runs.get(&key.film).is_some_and(|run| *run != key.run)
            && let Some(buffer) = self.made.remove(&key)
        {
            buffer.destroy();
        }
    }

    /// A film's decoder has ended. What the compositor still shows stays until it is replaced;
    /// destroying it now would leave the monitor's content undefined.
    pub fn run_ended(&mut self, film: usize, run: u64) {
        let held = &self.held;
        self.made.retain(|key, buffer| {
            let shown = held
                .get(&(key.film, key.run, key.picture))
                .is_some_and(|(_, monitors)| monitors.contains(&key.canvas));
            let keep = key.film != film || key.run != run || shown;
            if !keep {
                buffer.destroy();
            }
            keep
        });
        self.runs.insert(film, run + 1);
    }

    /// A monitor is gone, and its surface with it.
    pub fn canvas_gone(&mut self, canvas: u32) {
        self.made.retain(|key, buffer| {
            if key.canvas == canvas {
                buffer.destroy();
            }
            key.canvas != canvas
        });
        self.held.retain(|_, (_, monitors)| {
            monitors.retain(|c| *c != canvas);
            !monitors.is_empty()
        });
    }

    #[cfg(test)]
    fn counts(&self) -> (usize, usize) {
        (self.made.len(), self.held.len())
    }
}

fn make(key: Key, frame: &Frame, makers: &Makers) -> Option<WlBuffer> {
    use std::os::fd::AsFd;
    let layout = &frame.layout;
    let (width, height) = (layout.size.width as i32, layout.size.height as i32);
    match layout.memory {
        Memory::Card => {
            let params = makers.dmabuf?.create_params(makers.handle, ());
            let (high, low) = ((layout.modifier >> 32) as u32, layout.modifier as u32);
            for (n, (offset, stride)) in layout.planes.iter().enumerate() {
                params.add(frame.file(n).as_fd(), n as u32, *offset, *stride, high, low);
            }
            let buffer = params.create_immed(width, height, layout.fourcc, Flags::empty(), makers.handle, key);
            params.destroy();
            Some(buffer)
        }
        Memory::Shared => {
            let (offset, stride) = *layout.planes.first()?;
            let pool = makers.shm.create_pool(frame.file(0).as_fd(), frame.file_size() as i32, makers.handle, ());
            let format = wl_shm::Format::Xrgb8888;
            let buffer = pool.create_buffer(offset as i32, width, height, stride as i32, format, makers.handle, key);
            pool.destroy();
            Some(buffer)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_unknown_release_is_harmless() {
        let mut buffers = Buffers::default();
        buffers.released(Key { film: 0, run: 1, picture: 2, canvas: 3 });
        buffers.canvas_gone(3);
        buffers.run_ended(0, 1);
        assert_eq!(buffers.counts(), (0, 0));
    }
}
