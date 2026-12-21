//! Reads a film's compressed pictures, once into memory or again and again from the disk.

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail};
use deskreel_core::fit::Size;
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as app;
use gstreamer_video::{VideoColorMatrix, VideoColorRange, VideoColorimetry};

use crate::desk::{Colours, Look, Matrix};

/// Films up to this size stay in memory, compressed, so a short loop never touches the disk
/// again. Longer ones are read as they play.
const KEEP_AT_MOST: usize = 64 << 20;

/// How much of a film on disk is read ahead.
const READ_AHEAD: u64 = 8 << 20;

/// A file that says nothing for this long is not a film.
const PATIENCE: Duration = Duration::from_secs(10);

/// How far a film has to be turned clockwise to stand upright, as phones write it down.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Turn {
    #[default]
    None,
    Quarter,
    Half,
    ThreeQuarters,
}

#[derive(Clone)]
pub struct Packet {
    pub buffer: gst::Buffer,
    /// When it is shown. Some packets are only for the decoder and have no time (AV1 has many).
    pub at: Option<Duration>,
    pub lasts: Duration,
    /// The decoder can begin here.
    pub key: bool,
}

pub struct Film {
    pub caps: gst::Caps,
    colours: Colours,
    /// As it is stored, before turning.
    pub size: Size,
    pub pixel_shape: f64,
    pub turn: Turn,
    /// How long one picture is shown.
    pub pace: Duration,
    pub packets: Packets,
}

/// Where the compressed pictures come from.
pub enum Packets {
    Kept { list: Vec<Packet>, next: usize },
    Disk { read: Vec<Packet>, source: Source },
}

impl Film {
    pub fn open(file: &Path) -> Result<Self> {
        let source = Source::open(file)?;
        let mut list: Vec<Packet> = Vec::new();
        let mut bytes = 0;
        let whole = loop {
            match source.next()? {
                Some(packet) => {
                    bytes += packet.buffer.size();
                    list.push(packet);
                    if bytes > KEEP_AT_MOST {
                        break false;
                    }
                }
                None => break true,
            }
        };
        let caps = source.caps.clone().or_else(|| source.sink.sink_pads().first()?.current_caps());
        let caps =
            caps.filter(|_| !list.is_empty()).ok_or_else(|| anyhow!("There is no moving picture in this file."))?;
        let s = caps.structure(0).context("a film without a format")?;
        let number = |name| s.get::<i32>(name).ok().and_then(|n| u32::try_from(n).ok());
        let size = Size::new(number("width").unwrap_or(0), number("height").unwrap_or(0));
        let pixel_shape = s.get::<gst::Fraction>("pixel-aspect-ratio").ok().filter(|f| f.numer() > 0 && f.denom() > 0);
        let pixel_shape = pixel_shape.map_or(1.0, |f| f64::from(f.numer()) / f64::from(f.denom()));
        let turn = source.turn();
        let pace = s
            .get::<gst::Fraction>("framerate")
            .ok()
            .filter(|f| f.numer() > 0 && f.denom() > 0)
            .map(|f| Duration::from_secs_f64(f64::from(f.denom()) / f64::from(f.numer())))
            .or_else(|| list.iter().map(|p| p.lasts).find(|d| !d.is_zero()))
            .unwrap_or(Duration::from_millis(40));
        for packet in list.iter_mut().filter(|p| p.lasts.is_zero()) {
            packet.lasts = pace;
        }
        // a film has to begin with a picture that stands on its own
        let begin = list.iter().position(|p| p.key).unwrap_or(0);
        let packets = if whole {
            list.drain(..begin);
            Packets::Kept { list, next: 0 }
        } else {
            list.reverse();
            Packets::Disk { read: list, source }
        };
        let colours = colours(&caps, size);
        let caps = with_colours(caps, colours);
        Ok(Film { caps, colours, size, pixel_shape, turn, pace, packets })
    }

    /// What a desktop has to know about it.
    pub fn look(&self) -> Look {
        Look { pixel_shape: self.pixel_shape, turn: self.turn, pace: self.pace, colours: self.colours }
    }

    /// The film's size as it is seen.
    pub fn upright(&self) -> Size {
        if matches!(self.turn, Turn::Quarter | Turn::ThreeQuarters) { self.size.turned() } else { self.size }
    }

    /// The same, for the shape of its pixels.
    pub fn upright_pixel_shape(&self) -> f64 {
        if matches!(self.turn, Turn::Quarter | Turn::ThreeQuarters) { 1.0 / self.pixel_shape } else { self.pixel_shape }
    }
}

/// Which colours the film is written in. Many files do not say, or only half of it; then the rule
/// of all players is that HD and larger is BT.709, smaller is BT.601, and neither uses the whole
/// range of numbers.
fn colours(caps: &gst::CapsRef, size: Size) -> Colours {
    let told = told_colours(caps);
    let matrix = match told.as_ref().map(VideoColorimetry::matrix) {
        Some(VideoColorMatrix::Bt709) => Matrix::Bt709,
        Some(VideoColorMatrix::Bt601) => Matrix::Bt601,
        Some(VideoColorMatrix::Bt2020) => Matrix::Bt2020,
        _ if size.height >= 720 || size.width >= 1280 => Matrix::Bt709,
        _ => Matrix::Bt601,
    };
    Colours { matrix, full_range: told.is_some_and(|c| c.range() == VideoColorRange::Range0_255) }
}

fn told_colours(caps: &gst::CapsRef) -> Option<VideoColorimetry> {
    caps.structure(0)?.get::<String>("colorimetry").ok()?.parse().ok()
}

/// Write the colours down where the file left a gap, so that every decoder and converter after
/// this reads them the same way. Left to themselves they guess differently: the processor's
/// converter takes an unknown range for the whole one, and everything looks a little pale.
fn with_colours(mut caps: gst::Caps, colours: Colours) -> gst::Caps {
    use gstreamer_video::{VideoColorPrimaries, VideoTransferFunction};
    let told = told_colours(&caps);
    let range = if colours.full_range { VideoColorRange::Range0_255 } else { VideoColorRange::Range16_235 };
    let matrix = match colours.matrix {
        Matrix::Bt601 => VideoColorMatrix::Bt601,
        Matrix::Bt709 => VideoColorMatrix::Bt709,
        Matrix::Bt2020 => VideoColorMatrix::Bt2020,
    };
    let transfer = told.as_ref().map_or(VideoTransferFunction::Unknown, VideoColorimetry::transfer);
    let primaries = told.as_ref().map_or(VideoColorPrimaries::Unknown, VideoColorimetry::primaries);
    let full = VideoColorimetry::new(range, matrix, transfer, primaries);
    caps.make_mut().set("colorimetry", full.to_string());
    caps
}

pub enum Next {
    Packet(Packet),
    /// The film was at its end; this is its first picture again.
    Again(Packet),
}

impl Packets {
    /// The next packet, for ever.
    pub fn next(&mut self, pace: Duration) -> Result<Next> {
        match self {
            Packets::Kept { list, next } => {
                let again = *next == list.len();
                if again {
                    *next = 0;
                }
                let packet = list[*next].clone();
                *next += 1;
                Ok(if again { Next::Again(packet) } else { Next::Packet(packet) })
            }
            Packets::Disk { read, source } => {
                let timed = |mut packet: Packet| {
                    if packet.lasts.is_zero() {
                        packet.lasts = pace;
                    }
                    packet
                };
                if let Some(packet) = read.pop() {
                    return Ok(Next::Packet(packet));
                }
                // the memory that held the beginning is not needed a second time
                if read.capacity() > 0 {
                    *read = Vec::new();
                    // SAFETY: a plain C function; without it the allocator would keep the memory
                    unsafe { libc::malloc_trim(0) };
                }
                if let Some(packet) = source.next()? {
                    return Ok(Next::Packet(timed(packet)));
                }
                source.rewind()?;
                let packet = source.next()?.context("The film is gone or cannot be read any more.")?;
                Ok(Next::Again(timed(packet)))
            }
        }
    }

    /// Go to a place where a new decoder can begin: for a film in memory the last key picture
    /// before the next one, so that the film goes on nearly where it was. A film on disk goes on
    /// to its next key picture. Returns the length of the film if it is known.
    pub fn go_to_key(&mut self) -> Option<(Duration, Duration)> {
        let Packets::Kept { list, next } = self else { return None };
        let here = (*next).min(list.len().saturating_sub(1));
        *next = (0..=here).rev().find(|n| list[*n].key).unwrap_or(0);
        let first = list.iter().find_map(|p| p.at)?;
        let end = list.iter().filter_map(|p| Some(p.at? + p.lasts)).max()?;
        Some((first, end))
    }
}

/// A file being read. It is a pipeline of its own, apart from the one that decodes, so that going
/// back to the start of a long film does not disturb the decoder either.
pub struct Source {
    pipe: gst::Pipeline,
    sink: app::AppSink,
    caps: Option<gst::Caps>,
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = self.pipe.set_state(gst::State::Null);
    }
}

impl Source {
    fn open(file: &Path) -> Result<Self> {
        let pipe = gst::Pipeline::new();
        let path = file.to_str().context("The file's name cannot be read. Please give it a simpler name.")?;
        let from = gst::ElementFactory::make("filesrc").property("location", path).build()?;
        let parse = gst::ElementFactory::make("parsebin").build().map_err(|_| missing("parsebin"))?;
        let sink = app::AppSink::builder().sync(false).max_bytes(READ_AHEAD).enable_last_sample(false).build();
        pipe.add_many([&from, &parse, sink.upcast_ref()])?;
        from.link(&parse)?;
        let (weak, weak_sink) = (pipe.downgrade(), sink.downgrade());
        parse.connect_pad_added(move |_, pad| {
            let (Some(pipe), Some(sink)) = (weak.upgrade(), weak_sink.upgrade()) else { return };
            if let Err(e) = attach(&pipe, pad, &sink) {
                tracing::debug!("a track was left out: {e:#}");
            }
        });
        let source = Source { pipe, sink, caps: None };
        source.pipe.set_state(gst::State::Playing).map_err(|_| source.trouble())?;
        Ok(source)
    }

    /// The next packet, or `None` at the end.
    fn next(&self) -> Result<Option<Packet>> {
        let asked = Instant::now();
        let sample = loop {
            if let Some(sample) = self.sink.try_pull_sample(gst::ClockTime::from_mseconds(50)) {
                break sample;
            }
            let bus = self.pipe.bus().expect("a pipeline has a bus");
            if let Some(message) = bus.pop_filtered(&[gst::MessageType::Error, gst::MessageType::Eos]) {
                if let gst::MessageView::Error(e) = message.view() {
                    tracing::info!("reading: {} ({:?})", e.error(), e.debug());
                    bail!(plain_words(&e.error()));
                }
                return Ok(None);
            }
            if self.sink.is_eos() {
                return Ok(None);
            }
            if asked.elapsed() > PATIENCE {
                bail!("This file cannot be read as a film.");
            }
        };
        let buffer = sample.buffer().context("a sample without data")?;
        let segment = sample.segment().and_then(|s| s.downcast_ref::<gst::ClockTime>()).context("no time")?;
        let at = buffer.pts().or(buffer.dts()).and_then(|t| segment.to_stream_time(t));
        Ok(Some(Packet {
            at: at.map(Duration::from),
            lasts: buffer.duration().unwrap_or(gst::ClockTime::ZERO).into(),
            key: !buffer.flags().contains(gst::BufferFlags::DELTA_UNIT),
            // a copy of its own, so that the reader's large blocks are not kept for small pieces
            buffer: buffer.copy_deep()?,
        }))
    }

    fn rewind(&self) -> Result<()> {
        self.pipe.seek_simple(gst::SeekFlags::FLUSH | gst::SeekFlags::KEY_UNIT, gst::ClockTime::ZERO)?;
        Ok(())
    }

    fn turn(&self) -> Turn {
        let Some(pad) = self.sink.static_pad("sink") else { return Turn::None };
        let mut turn = Turn::None;
        pad.sticky_events_foreach(|event| {
            if let gst::EventView::Tag(tag) = event.view()
                && let Some(word) = tag.tag().get::<gst::tags::ImageOrientation>()
            {
                turn = match word.get() {
                    "rotate-90" => Turn::Quarter,
                    "rotate-180" => Turn::Half,
                    "rotate-270" => Turn::ThreeQuarters,
                    _ => Turn::None,
                };
            }
            std::ops::ControlFlow::Continue(gst::EventForeachAction::Keep)
        });
        turn
    }

    fn trouble(&self) -> anyhow::Error {
        let message = self.pipe.bus().and_then(|b| b.pop_filtered(&[gst::MessageType::Error]));
        match message.as_deref().map(|m| m.view()) {
            Some(gst::MessageView::Error(e)) => anyhow!(plain_words(&e.error())),
            _ => anyhow!("This file cannot be read as a film."),
        }
    }
}

/// Connect the first picture track to the sink, and let every other track run into nothing.
fn attach(pipe: &gst::Pipeline, pad: &gst::Pad, sink: &app::AppSink) -> Result<()> {
    let caps = pad.current_caps().unwrap_or_else(|| pad.query_caps(None));
    let codec = caps.structure(0).map(|s| s.name().to_string()).unwrap_or_default();
    let target = sink.static_pad("sink").context("no pad")?;
    if !(codec.starts_with("video/") || codec.starts_with("image/")) || target.is_linked() {
        let nothing = gst::ElementFactory::make("fakesink").property("sync", false).property("async", false).build()?;
        pipe.add(&nothing)?;
        nothing.sync_state_with_parent()?;
        pad.link(&nothing.static_pad("sink").context("no pad")?)?;
        return Ok(());
    }
    // the decoder gets whole pictures with everything it needs to know in the stream itself, so
    // that it can begin again at any key picture
    let parser = match codec.as_str() {
        "video/x-h264" => Some("h264parse"),
        "video/x-h265" => Some("h265parse"),
        _ => None,
    };
    let Some(parser) = parser else {
        pad.link(&target)?;
        return Ok(());
    };
    let parser =
        gst::ElementFactory::make(parser).property("config-interval", -1i32).build().map_err(|_| missing(parser))?;
    sink.set_caps(Some(
        &gst::Caps::builder(codec).field("stream-format", "byte-stream").field("alignment", "au").build(),
    ));
    pipe.add(&parser)?;
    parser.link(sink)?;
    parser.sync_state_with_parent()?;
    pad.link(&parser.static_pad("sink").context("no pad")?)?;
    Ok(())
}

fn missing(element: &str) -> anyhow::Error {
    anyhow!(
        "GStreamer's “{element}” is missing. Install its plug-ins: gst-plugins-base, gst-plugins-good and \
         gst-plugins-bad on Arch and CachyOS."
    )
}

/// GStreamer's own words are for programmers.
fn plain_words(error: &gst::glib::Error) -> String {
    if error.matches(gst::ResourceError::NotFound) {
        "The file is not there any more.".into()
    } else if error.matches(gst::ResourceError::OpenRead) || error.matches(gst::ResourceError::NotAuthorized) {
        "The file cannot be opened. Please check that you are allowed to read it.".into()
    } else if error.matches(gst::StreamError::CodecNotFound) || error.matches(gst::CoreError::MissingPlugin) {
        "GStreamer lacks a plug-in for this kind of file. Install gst-plugins-good, gst-plugins-bad and gst-libav \
         (on Debian and Ubuntu their names start with gstreamer1.0-)."
            .into()
    } else {
        "This file is not a film, or it is damaged.".into()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn caps(colorimetry: Option<&str>) -> gst::Caps {
        gst::init().unwrap();
        let mut caps = gst::Caps::new_empty_simple("video/x-h264");
        if let Some(words) = colorimetry {
            caps.get_mut().unwrap().set("colorimetry", words);
        }
        caps
    }

    #[test]
    fn colours_are_taken_from_the_film_and_guessed_like_everybody_does() {
        let (hd, small) = (Size::new(1920, 1080), Size::new(640, 480));
        assert_eq!(colours(&caps(Some("bt709")), small).matrix, Matrix::Bt709);
        assert_eq!(colours(&caps(Some("bt601")), hd).matrix, Matrix::Bt601);
        assert_eq!(colours(&caps(Some("bt2100-pq")), hd).matrix, Matrix::Bt2020);
        assert_eq!(colours(&caps(None), hd).matrix, Matrix::Bt709);
        assert_eq!(colours(&caps(None), small).matrix, Matrix::Bt601);
        assert!(colours(&caps(Some("1:4:0:0")), hd).full_range);
    }

    #[test]
    fn what_the_file_leaves_out_is_filled_in() {
        // H.264 that names the matrix and not the range, as most encoders write it
        let half = caps(Some("0:3:5:1"));
        let full = with_colours(half.clone(), colours(&half, Size::new(1920, 1080)));
        let told = told_colours(&full).unwrap();
        assert_eq!((told.range(), told.matrix()), (VideoColorRange::Range16_235, VideoColorMatrix::Bt709));
        assert_eq!(told.transfer(), gstreamer_video::VideoTransferFunction::Bt709);
    }

    #[test]
    fn a_missing_file_and_one_that_is_no_film_are_named_plainly() {
        gst::init().unwrap();
        let words = |path: &Path| Film::open(path).err().unwrap().to_string();
        assert!(words(Path::new("/nowhere/film.mp4")).contains("not there"));
        let file = std::env::temp_dir().join(format!("deskreel-no-film-{}.mp4", std::process::id()));
        std::fs::write(&file, "this is a shopping list, whatever its name says").unwrap();
        let said = words(&file);
        std::fs::remove_file(&file).unwrap();
        assert!(said.contains("not a film") || said.contains("no moving picture"), "{said}");
    }
}
