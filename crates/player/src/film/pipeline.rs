//! The running decoder: packets in at one end, pictures in time at the other.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::JoinHandle;
use std::time::Duration;

use anyhow::{Context, Result};
use calloop::channel::Sender;
use deskreel_core::fit::Size;
use deskreel_core::timeline::Timeline;
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_allocators as alloc;
use gstreamer_app as app;
use gstreamer_video as video;

use super::decoders::{Route, Way};
use super::frame::Frame;
use super::reader::{Film, Next, Packets, Turn};

/// What a pipeline says while it runs. `run` tells one run from the next, so that a late word of
/// a stopped decoder is not taken for the new one's.
pub enum Said {
    Frame { run: u64, frame: Frame },
    Failed { run: u64, words: String },
}

/// What to play and how.
pub struct Order<'a> {
    pub run: u64,
    pub way: &'a Way,
    /// Layouts on the graphics card that the desktop takes, in GStreamer's spelling.
    pub layouts: &'a [String],
    /// The size a converted picture should have, upright and in square pixels.
    pub size: Size,
    /// How many pictures there may be at the most, when the desktop has to know each of them.
    pub pictures: Option<u32>,
}

pub struct Playing {
    pipe: gst::Pipeline,
    stop: Arc<AtomicBool>,
    feeder: Option<JoinHandle<Packets>>,
}

impl Playing {
    /// Start decoding. The film's packets are lent to the pipeline until [`Playing::stop`].
    pub fn start(film: &mut Film, order: &Order, said: Sender<Said>) -> Result<Self> {
        let pipe = gst::Pipeline::new();
        // no upper limit in bytes would let a paused film read on for ever
        let source =
            app::AppSrc::builder().caps(&film.caps).format(gst::Format::Time).max_bytes(1 << 20).block(true).build();
        let decoder = gst::ElementFactory::make(&order.way.decoder).build()?;
        if decoder.has_property("max-threads") {
            // one thread per core would keep a picture each, which is most of the memory
            decoder.set_property("max-threads", 4i32);
        }
        let sink = sink(order, said.clone())?;
        let mut chain: Vec<gst::Element> = vec![source.clone().upcast(), decoder];
        match order.way.route {
            Route::Direct => {}
            Route::Card => {
                let converter =
                    gst::ElementFactory::make(order.way.converter.as_deref().unwrap_or("vapostproc")).build()?;
                if film.turn != Turn::None && converter.has_property("video-direction") {
                    converter.set_property_from_str("video-direction", direction(film.turn));
                }
                chain.push(converter);
            }
            Route::Memory => {
                if film.turn != Turn::None {
                    let turner = gst::ElementFactory::make("videoflip").build()?;
                    turner.set_property_from_str("video-direction", direction(film.turn));
                    chain.push(turner);
                }
                let converter = gst::ElementFactory::make("videoconvertscale").build()?;
                converter.set_property("n-threads", 2u32);
                // the size that is asked for already has the right shape
                converter.set_property("add-borders", false);
                chain.push(converter);
            }
        }
        chain.push(sink.upcast());
        pipe.add_many(&chain)?;
        gst::Element::link_many(&chain).context("the parts do not fit together")?;

        let run = order.run;
        pipe.bus().context("no bus")?.set_sync_handler(move |_, message| {
            if let gst::MessageView::Error(e) = message.view() {
                let words = format!("{} ({})", e.error(), e.debug().unwrap_or_default());
                let _ = said.send(Said::Failed { run, words });
            }
            gst::BusSyncReply::Drop
        });

        let stop = Arc::new(AtomicBool::new(false));
        let mut packets = std::mem::replace(&mut film.packets, Packets::Kept { list: Vec::new(), next: 0 });
        let (stopped, pace) = (stop.clone(), film.pace);
        let feeder = std::thread::Builder::new().name("feeder".into()).spawn(move || {
            if let Err(e) = feed(&mut packets, &source, &stopped, pace) {
                gst::element_error!(source, gst::ResourceError::Read, ("{e:#}"));
            }
            packets
        })?;
        let playing = Playing { pipe, stop, feeder: Some(feeder) };
        playing.pipe.set_state(gst::State::Playing).context("the decoder does not start")?;
        Ok(playing)
    }

    /// Stand still and stop feeding, or go on. The clock stands still with it.
    pub fn hold(&self, hold: bool) {
        let _ = self.pipe.set_state(if hold { gst::State::Paused } else { gst::State::Playing });
    }

    /// End the decoder and give the film its packets back.
    pub fn stop(mut self, film: &mut Film) {
        if let Some(packets) = self.end() {
            film.packets = packets;
        }
    }

    fn end(&mut self) -> Option<Packets> {
        self.stop.store(true, Ordering::Relaxed);
        let _ = self.pipe.set_state(gst::State::Null);
        if let Some(bus) = self.pipe.bus() {
            bus.unset_sync_handler();
        }
        self.feeder.take()?.join().ok()
    }
}

impl Drop for Playing {
    fn drop(&mut self) {
        self.end();
    }
}

/// Feed the film round after round until told to stop.
fn feed(packets: &mut Packets, source: &app::AppSrc, stop: &AtomicBool, pace: Duration) -> Result<()> {
    let length = packets.go_to_key();
    let mut timeline = Timeline::default();
    let mut begun = false;
    while !stop.load(Ordering::Relaxed) {
        let (packet, again) = match packets.next(pace)? {
            Next::Packet(packet) => (packet, false),
            Next::Again(packet) => (packet, true),
        };
        if !begun {
            // a new decoder can do nothing with a picture that refers to one it never saw
            if !packet.key {
                continue;
            }
            begun = true;
            if let Some((first, end)) = length {
                timeline = Timeline::starting_at(first, end, packet.at.unwrap_or(first));
            }
        } else if again {
            timeline.next_round(packet.at.unwrap_or_default());
        }
        let at = packet.at.map(|at| timeline.place(at, packet.lasts));
        // the copy shares the data; only the time is its own
        let mut buffer = packet.buffer.copy();
        {
            let buffer = buffer.get_mut().expect("a fresh copy has one owner");
            buffer.set_pts(at.and_then(|at| gst::ClockTime::try_from(at).ok()));
            buffer.set_dts(gst::ClockTime::NONE);
            buffer.set_duration(gst::ClockTime::try_from(packet.lasts).ok());
        }
        if source.push_buffer(buffer).is_err() {
            break;
        }
    }
    Ok(())
}

fn direction(turn: Turn) -> &'static str {
    match turn {
        Turn::None => "identity",
        Turn::Quarter => "90r",
        Turn::Half => "180",
        Turn::ThreeQuarters => "90l",
    }
}

fn sink(order: &Order, said: Sender<Said>) -> Result<app::AppSink> {
    let on_card = order.way.route != Route::Memory;
    let mut fields = if on_card {
        gst::Structure::builder("video/x-raw")
            .field("format", "DMA_DRM")
            .field("drm-format", gst::List::new(order.layouts))
    } else {
        gst::Structure::builder("video/x-raw").field("format", "BGRx")
    };
    if order.way.route != Route::Direct {
        fields = fields
            .field("width", order.size.width as i32)
            .field("height", order.size.height as i32)
            .field("pixel-aspect-ratio", gst::Fraction::new(1, 1));
    }
    let mut caps = gst::Caps::new_empty();
    let features = if on_card { gst::CapsFeatures::new(["memory:DMABuf"]) } else { gst::CapsFeatures::new_empty() };
    caps.get_mut().context("caps with two owners")?.append_structure_full(fields.build(), Some(features));
    let shared = if on_card { None } else { Some(alloc::ShmAllocator::get().context("no shared memory")?) };
    let (run, pictures) = (order.run, order.pictures);
    let callbacks = app::AppSinkCallbacks::builder()
        .propose_allocation(move |_, query| {
            // without this promise the decoder would copy every picture into a plain layout
            query.add_allocation_meta::<video::VideoMeta>(None);
            if let Some(shared) = &shared {
                query.add_allocation_param(Some(shared), gst::AllocationParams::default());
            }
            if let Some(count) = pictures {
                let size = query.get_owned().0.and_then(|caps| size_of(&caps)).unwrap_or(0);
                query.add_allocation_pool(None::<&gst::BufferPool>, size, count, count);
            }
            true
        })
        .new_sample(move |sink| {
            let sample = sink.pull_sample().map_err(|_| gst::FlowError::Eos)?;
            let at = sample.buffer().and_then(|b| b.pts()).map_or(Duration::ZERO, Duration::from);
            let word = match Frame::new(&sample, at) {
                Ok(frame) => Said::Frame { run, frame },
                Err(e) => Said::Failed { run, words: format!("{e:#}") },
            };
            let failed = matches!(word, Said::Failed { .. });
            // the receiver is gone only when the player is ending
            if said.send(word).is_err() || failed { Err(gst::FlowError::Eos) } else { Ok(gst::FlowSuccess::Ok) }
        })
        .build();
    // one picture waits for its time; more would only hold memory
    let sink = app::AppSink::builder().sync(true).max_buffers(1).enable_last_sample(false).caps(&caps);
    Ok(sink.callbacks(callbacks).build())
}

fn size_of(caps: &gst::CapsRef) -> Option<u32> {
    match video::VideoInfoDmaDrm::from_caps(caps) {
        // the layout decides the real size; this is only a hint and must not be zero
        Ok(info) => Some(info.width() * info.height() * 4),
        Err(_) => video::VideoInfo::from_caps(caps).ok().map(|info| info.size() as u32),
    }
}
