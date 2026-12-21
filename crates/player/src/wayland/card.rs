//! Which graphics card draws the desktop, and which picture layouts it takes.
//!
//! A film has to be decoded on that very card. In a computer with two, the other one's pictures
//! come in layouts this one cannot read, and copying them across would cost more than decoding.

use std::collections::BTreeSet;
use std::os::fd::{AsFd, OwnedFd};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use wayland_client::globals::{GlobalListContents, registry_queue_init};
use wayland_client::protocol::wl_registry::{self, WlRegistry};
use wayland_client::{Connection, Dispatch, QueueHandle, delegate_noop};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_feedback_v1::{self, ZwpLinuxDmabufFeedbackV1};
use wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_dmabuf_v1::{self, ZwpLinuxDmabufV1};

#[derive(Debug, Default, Clone)]
pub struct Card {
    /// "/dev/dri/renderD128"; unknown on an old compositor.
    pub node: Option<PathBuf>,
    /// Every pair of format and modifier the compositor can read.
    pub layouts: BTreeSet<(u32, u64)>,
    /// The compositor can be told which colours a film uses.
    pub knows_colours: bool,
}

#[derive(Default)]
struct Answer {
    card: Card,
    device: Option<libc::dev_t>,
    table: Option<(OwnedFd, usize)>,
    indices: Vec<u16>,
    done: bool,
}

impl Card {
    /// Ask the compositor. Without an answer the card is simply unknown, and films go through
    /// memory: slower, but they play.
    pub fn ask(connection: &Connection) -> Result<Card> {
        let (globals, mut queue) = registry_queue_init::<Answer>(connection)?;
        let handle = queue.handle();
        let mut answer = Answer::default();
        answer.card.knows_colours = globals
            .contents()
            .with_list(|list| list.iter().any(|g| g.interface == "wp_color_representation_manager_v1"));
        let Ok(dmabuf) = globals.bind::<ZwpLinuxDmabufV1, _, _>(&handle, 3..=4, ()) else { return Ok(answer.card) };
        if wayland_client::Proxy::version(&dmabuf) >= 4 {
            dmabuf.get_default_feedback(&handle, ());
            for _ in 0..3 {
                queue.roundtrip(&mut answer)?;
                if answer.done {
                    break;
                }
            }
            answer.read_table()?;
            answer.card.node = answer.device.and_then(render_node);
        } else {
            queue.roundtrip(&mut answer)?;
            queue.roundtrip(&mut answer)?;
        }
        dmabuf.destroy();
        Ok(answer.card)
    }

    /// The layouts of some formats in GStreamer's spelling: "NV12:0x0200000000082305".
    pub fn spelled(&self, formats: &[&[u8; 4]]) -> Vec<String> {
        let mut list = Vec::new();
        for format in formats {
            let fourcc = u32::from_le_bytes(**format);
            let name = String::from_utf8_lossy(*format);
            for (_, modifier) in self.layouts.iter().filter(|(f, _)| *f == fourcc) {
                match *modifier {
                    0 => list.push(name.to_string()),
                    // "implicit": the two sides would have to guess the same
                    0x00ff_ffff_ffff_ffff => {}
                    m => list.push(format!("{name}:0x{m:016x}")),
                }
            }
        }
        list
    }
}

impl Answer {
    /// The table is a shared file of 16-byte rows: a format, four unused bytes, a modifier.
    fn read_table(&mut self) -> Result<()> {
        let Some((file, size)) = self.table.take() else { return Ok(()) };
        // SAFETY: the compositor promises a file of this size that may be mapped privately; it is
        // only read, and unmapped before the file closes
        let map = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                size,
                libc::PROT_READ,
                libc::MAP_PRIVATE,
                std::os::fd::AsRawFd::as_raw_fd(&file.as_fd()),
                0,
            )
        };
        if map == libc::MAP_FAILED {
            return Err(std::io::Error::last_os_error()).context("reading the compositor's layouts");
        }
        let bytes = unsafe { std::slice::from_raw_parts(map.cast::<u8>(), size) };
        for index in &self.indices {
            let Some(row) = bytes.get(usize::from(*index) * 16..).and_then(|b| b.get(..16)) else { continue };
            let format = u32::from_ne_bytes(row[0..4].try_into()?);
            let modifier = u64::from_ne_bytes(row[8..16].try_into()?);
            self.card.layouts.insert((format, modifier));
        }
        unsafe { libc::munmap(map, size) };
        Ok(())
    }
}

/// The card's render node. The compositor may name its "card" device, which a player may not open.
fn render_node(device: libc::dev_t) -> Option<PathBuf> {
    let link = format!("/sys/dev/char/{}:{}/device/drm", libc::major(device), libc::minor(device));
    let names = std::fs::read_dir(link).ok()?.flatten().map(|e| e.file_name());
    let name = names.into_iter().find(|n| n.to_string_lossy().starts_with("renderD"))?;
    Some(Path::new("/dev/dri").join(name))
}

impl Dispatch<ZwpLinuxDmabufFeedbackV1, ()> for Answer {
    fn event(
        answer: &mut Self,
        _: &ZwpLinuxDmabufFeedbackV1,
        event: zwp_linux_dmabuf_feedback_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        use zwp_linux_dmabuf_feedback_v1::Event;
        match event {
            Event::MainDevice { device } => {
                answer.device = device.try_into().ok().map(libc::dev_t::from_ne_bytes);
            }
            Event::FormatTable { fd, size } => answer.table = Some((fd, size as usize)),
            Event::TrancheFormats { indices } => {
                answer.indices.extend(indices.as_chunks::<2>().0.iter().map(|b| u16::from_ne_bytes([b[0], b[1]])));
            }
            Event::Done => answer.done = true,
            _ => {}
        }
    }
}

impl Dispatch<ZwpLinuxDmabufV1, ()> for Answer {
    fn event(
        answer: &mut Self,
        _: &ZwpLinuxDmabufV1,
        event: zwp_linux_dmabuf_v1::Event,
        _: &(),
        _: &Connection,
        _: &QueueHandle<Self>,
    ) {
        if let zwp_linux_dmabuf_v1::Event::Modifier { format, modifier_hi, modifier_lo } = event {
            answer.card.layouts.insert((format, u64::from(modifier_hi) << 32 | u64::from(modifier_lo)));
        }
    }
}

impl Dispatch<WlRegistry, GlobalListContents> for Answer {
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
delegate_noop!(Answer: ignore wayland_protocols::wp::linux_dmabuf::zv1::client::zwp_linux_buffer_params_v1::ZwpLinuxBufferParamsV1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_are_spelled_as_gstreamer_does() {
        let nv12 = u32::from_le_bytes(*b"NV12");
        let card = Card {
            layouts: [(nv12, 0), (nv12, 0x0200000000082305), (nv12, 0x00ff_ffff_ffff_ffff)].into(),
            ..Card::default()
        };
        assert_eq!(card.spelled(&[b"NV12", b"P010"]), ["NV12", "NV12:0x0200000000082305"]);
    }
}
