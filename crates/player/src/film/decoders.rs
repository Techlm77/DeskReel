//! The ways from a compressed picture to the desktop, best first.
//!
//! A way that fails once pictures should come is replaced by the next one, so a broken driver or a
//! layout the desktop does not take ends in a working wallpaper and not in a black one. The order
//! of the decoders comes from the owner's LinuxPlay (`decode/ladder.rs`), where it is proven.

use std::path::Path;

use gstreamer as gst;
use gstreamer::prelude::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// The decoder's own picture, exactly as it is. Costs nothing.
    Direct,
    /// The video hardware makes a red-green-blue picture, at the size that is needed.
    Card,
    /// The processor makes one, in shared memory.
    Memory,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Way {
    pub decoder: String,
    pub route: Route,
    pub hardware: bool,
    /// The converter on the same graphics card, for [`Route::Card`].
    pub converter: Option<String>,
}

impl std::fmt::Display for Way {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let route = match self.route {
            Route::Direct => "directly",
            Route::Card => "converted by the graphics card",
            Route::Memory => "through memory",
        };
        write!(f, "{}, {route}", self.decoder)
    }
}

/// VA-API's name for a codec, and the decoders that do without it. NVIDIA's hands out pictures in
/// ordinary memory, which is why it only appears here.
fn known(codec: &str) -> Option<(&'static str, &'static [(&'static str, bool)])> {
    Some(match codec {
        "video/x-h264" => ("h264", &[("nvh264dec", true), ("avdec_h264", false), ("openh264dec", false)]),
        "video/x-h265" => ("h265", &[("nvh265dec", true), ("avdec_h265", false)]),
        "video/x-av1" => ("av1", &[("nvav1dec", true), ("dav1ddec", false), ("av1dec", false)]),
        "video/x-vp9" => ("vp9", &[("nvvp9dec", true), ("avdec_vp9", false), ("vp9dec", false)]),
        "video/x-vp8" => ("vp8", &[("avdec_vp8", false), ("vp8dec", false)]),
        _ => return None,
    })
}

/// What the desktop needs from a way.
#[derive(Debug, Clone, Copy)]
pub struct Needs<'a> {
    /// The graphics card that draws the desktop. Another card's pictures do not fit it.
    pub card: Option<&'a Path>,
    /// The desktop takes the decoder's own pictures, and can be told their colours.
    pub direct: bool,
    /// It takes red-green-blue pictures from the graphics card.
    pub converted: bool,
    pub software: bool,
}

/// Names the only route to use ("direct", "card" or "memory"), to look into a fault or to test
/// what other computers need.
const ONLY: &str = "DESKREEL_ROUTE";

/// The ways to try for `caps`, best first. Empty when a decoder is missing.
pub fn ways(caps: &gst::CapsRef, mut needs: Needs) -> Vec<Way> {
    let only = match std::env::var(ONLY).as_deref() {
        Ok("direct") => Route::Direct,
        Ok("card") => Route::Card,
        Ok("memory") => Route::Memory,
        _ => return every_way(caps, needs),
    };
    needs.direct = true;
    every_way(caps, needs).into_iter().filter(|w| w.route == only).collect()
}

/// Every way this computer has.
fn every_way(caps: &gst::CapsRef, needs: Needs) -> Vec<Way> {
    let codec = caps.structure(0).map_or("", |s| s.name().as_str());
    let mut list: Vec<Way> = Vec::new();
    let way = |decoder: &str, route, hardware, converter| Way { decoder: decoder.to_owned(), route, hardware, converter };
    if let Some((short, others)) = known(codec) {
        if !needs.software {
            if let Some(decoder) = on_card(&format!("{short}dec"), needs.card) {
                if needs.direct {
                    list.push(way(&decoder, Route::Direct, true, None));
                }
                if let Some(converter) = on_card("postproc", needs.card).filter(|_| needs.converted) {
                    list.push(way(&decoder, Route::Card, true, Some(converter)));
                }
                list.push(way(&decoder, Route::Memory, true, None));
            }
        }
        for (decoder, hardware) in others {
            if !(needs.software && *hardware) && gst::ElementFactory::find(decoder).is_some() {
                list.push(way(decoder, Route::Memory, *hardware, None));
            }
        }
    }
    if list.is_empty() {
        // an old or rare codec: whatever the system has that does not need special hardware
        let decoders = gst::ElementFactory::factories_with_type(
            gst::ElementFactoryType::DECODER | gst::ElementFactoryType::MEDIA_VIDEO | gst::ElementFactoryType::MEDIA_IMAGE,
            gst::Rank::MARGINAL,
        );
        for factory in decoders {
            let software = !factory.klass().contains("Hardware");
            if software && factory.can_sink_any_caps(&caps.to_owned()) {
                list.push(way(&factory.name(), Route::Memory, false, None));
            }
        }
    }
    list
}

/// The VA-API element for a job on one graphics card. GStreamer calls the first card's plainly
/// "vah264dec" and another one's "varenderD129h264dec", and which one is first changes between
/// computers. So the element itself is asked.
fn on_card(job: &str, card: Option<&Path>) -> Option<String> {
    let plain = format!("va{job}");
    let Some(card) = card else { return gst::ElementFactory::find(&plain).map(|_| plain) };
    let node = card.file_name()?.to_str()?;
    [format!("va{node}{job}"), plain].into_iter().find(|name| {
        let Ok(element) = gst::ElementFactory::make(name).build() else { return false };
        element.property::<Option<String>>("device-path").is_some_and(|path| Path::new(&path) == card)
    })
}

/// Say what is missing in words a person can act on.
pub fn missing_decoder(caps: &gst::CapsRef) -> String {
    let codec = caps.structure(0).map_or("", |s| s.name().as_str());
    let name = match codec {
        "video/x-h264" => "H.264",
        "video/x-h265" => "H.265 (HEVC)",
        "video/x-av1" => "AV1",
        "video/x-vp9" => "VP9",
        "video/x-vp8" => "VP8",
        other => other.trim_start_matches("video/x-"),
    };
    format!(
        "This computer has no decoder for {name} video. Install GStreamer's libav plug-in: gst-libav on Arch and \
         CachyOS, gstreamer1.0-libav on Debian, Ubuntu and Mint, gstreamer1-plugin-libav from RPM Fusion on Fedora, \
         gstreamer-plugins-libav from Packman on openSUSE."
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ANYWHERE: Needs = Needs { card: None, direct: true, converted: true, software: false };

    fn caps(codec: &str) -> gst::Caps {
        gst::init().unwrap();
        gst::Caps::new_empty_simple(codec)
    }

    #[test]
    fn hardware_is_tried_before_software() {
        for codec in ["video/x-h264", "video/x-h265", "video/x-av1", "video/x-vp9", "video/x-vp8"] {
            let list = ways(&caps(codec), ANYWHERE);
            let first_software = list.iter().position(|w| !w.hardware).unwrap_or(list.len());
            assert!(list[first_software..].iter().all(|w| !w.hardware), "{codec}: {list:?}");
        }
    }

    #[test]
    fn a_computer_without_a_video_card_uses_the_processor() {
        // what `software` asks for is also what is left when no hardware decoder is installed
        let list = ways(&caps("video/x-h264"), Needs { software: true, ..ANYWHERE });
        assert!(list.iter().all(|w| !w.hardware && w.route == Route::Memory), "{list:?}");
    }

    #[test]
    fn a_desktop_that_takes_no_pictures_from_the_card_gets_them_through_memory() {
        let list = ways(&caps("video/x-h264"), Needs { direct: false, converted: false, ..ANYWHERE });
        assert!(list.iter().all(|w| w.route == Route::Memory), "{list:?}");
    }

    #[test]
    fn a_card_that_is_not_there_has_no_ways() {
        let list = ways(&caps("video/x-h264"), Needs { card: Some(Path::new("/dev/dri/renderD999")), ..ANYWHERE });
        assert!(list.iter().all(|w| w.route == Route::Memory), "{list:?}");
    }

    #[test]
    fn the_missing_package_is_named() {
        let words = missing_decoder(&caps("video/x-h265"));
        assert!(words.contains("HEVC") && words.contains("gst-libav") && words.contains("gstreamer1.0-libav"));
    }
}
