//! Where a picture goes on a monitor: which part of it is shown, and how large.
//!
//! The compositor does the cutting and scaling, so these few numbers are all that is needed, and
//! any size or scale of monitor costs nothing extra.

use serde::{Deserialize, Serialize};

use crate::wallpaper::Fit;

/// A width and a height, in whatever unit the caller works in.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Size {
    pub width: u32,
    pub height: u32,
}

impl Size {
    pub const fn new(width: u32, height: u32) -> Self {
        Size { width, height }
    }

    pub fn is_empty(self) -> bool {
        self.width == 0 || self.height == 0
    }

    pub fn turned(self) -> Self {
        Size::new(self.height, self.width)
    }

    fn shape(self) -> f64 {
        f64::from(self.width) / f64::from(self.height)
    }
}

/// The part of the picture that is shown, in the picture's own pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cut {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

/// Where it goes, in the monitor's units.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Place {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
}

/// Lay `picture` out on `monitor`. `pixel_shape` is how wide one of the picture's pixels is
/// compared with its height: 1 for nearly every film, but not for some from DVDs and cameras.
pub fn lay_out(picture: Size, pixel_shape: f64, monitor: Size, fit: Fit) -> (Cut, Place) {
    let whole = Cut { x: 0.0, y: 0.0, width: f64::from(picture.width), height: f64::from(picture.height) };
    let full = Place { x: 0, y: 0, width: monitor.width, height: monitor.height };
    if picture.is_empty() || monitor.is_empty() {
        return (whole, full);
    }
    let shape = picture.shape() * pixel_shape;
    match fit {
        Fit::Stretch => (whole, full),
        Fit::Fill => {
            let mut cut = whole;
            if shape > monitor.shape() {
                cut.width = whole.width * monitor.shape() / shape;
                cut.x = (whole.width - cut.width) / 2.0;
            } else {
                cut.height = whole.height * shape / monitor.shape();
                cut.y = (whole.height - cut.height) / 2.0;
            }
            (cut, full)
        }
        Fit::Fit => {
            let mut place = full;
            if shape > monitor.shape() {
                place.height = (f64::from(monitor.width) / shape).round().max(1.0) as u32;
                place.y = (monitor.height.saturating_sub(place.height) / 2) as i32;
            } else {
                place.width = (f64::from(monitor.height) * shape).round().max(1.0) as u32;
                place.x = (monitor.width.saturating_sub(place.width) / 2) as i32;
            }
            // one unit of bar is a rounding error, not a bar
            if monitor.width - place.width <= 1 && monitor.height - place.height <= 1 {
                place = full;
            }
            (whole, place)
        }
    }
}

/// How large a converted picture has to be: as large as the largest monitor needs it, and never
/// larger than the film is. Converting a 4K film for a 1080p monitor at 4K would cost four times
/// the graphics memory for nothing.
pub fn size_needed(picture: Size, pixel_shape: f64, monitors: &[(Size, Fit)]) -> Size {
    let mut scale: f64 = 0.0;
    for (monitor, fit) in monitors {
        if picture.is_empty() || monitor.is_empty() {
            continue;
        }
        let (cut, place) = lay_out(picture, pixel_shape, *monitor, *fit);
        scale = scale.max(f64::from(place.width) / cut.width).max(f64::from(place.height) / cut.height);
    }
    if scale <= 0.0 || scale >= 1.0 {
        return picture;
    }
    // video hardware works on even numbers
    let even = |n: u32| ((f64::from(n) * scale / 2.0).round() as u32 * 2).max(2);
    Size::new(even(picture.width), even(picture.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    const HD: Size = Size::new(1920, 1080);

    #[test]
    fn the_same_shape_is_shown_whole_whatever_the_fit() {
        for fit in Fit::ALL {
            let (cut, place) = lay_out(Size::new(3840, 2160), 1.0, HD, fit);
            assert_eq!(cut, Cut { x: 0.0, y: 0.0, width: 3840.0, height: 2160.0 });
            assert_eq!(place, Place { x: 0, y: 0, width: 1920, height: 1080 });
        }
    }

    #[test]
    fn fill_cuts_a_wide_film_at_both_sides_alike() {
        let (cut, place) = lay_out(Size::new(2560, 1080), 1.0, HD, Fit::Fill);
        assert_eq!((cut.width.round(), cut.height), (1920.0, 1080.0));
        assert_eq!(cut.x.round(), 320.0);
        assert_eq!((place.width, place.height), (1920, 1080));
    }

    #[test]
    fn fill_cuts_an_upright_film_at_top_and_bottom() {
        let (cut, _) = lay_out(Size::new(1080, 1920), 1.0, HD, Fit::Fill);
        assert_eq!(cut.width, 1080.0);
        assert!((cut.height - 607.5).abs() < 0.01 && (cut.y - 656.25).abs() < 0.01);
    }

    #[test]
    fn fit_leaves_bars_and_shows_everything() {
        let (cut, place) = lay_out(Size::new(1080, 1920), 1.0, HD, Fit::Fit);
        assert_eq!((cut.width, cut.height), (1080.0, 1920.0));
        assert_eq!(place, Place { x: 656, y: 0, width: 608, height: 1080 });
    }

    #[test]
    fn fit_forgives_a_rounding_error() {
        // 1366x768 is not exactly 16:9, and nobody wants a one pixel bar
        let (_, place) = lay_out(HD, 1.0, Size::new(1366, 768), Fit::Fit);
        assert_eq!(place, Place { x: 0, y: 0, width: 1366, height: 768 });
    }

    #[test]
    fn wide_pixels_count() {
        // a widescreen DVD: 720x576 pixels that are shown as 1024x576
        let (_, place) = lay_out(Size::new(720, 576), 64.0 / 45.0, Size::new(1024, 576), Fit::Fit);
        assert_eq!(place, Place { x: 0, y: 0, width: 1024, height: 576 });
    }

    #[test]
    fn converting_never_makes_a_film_larger() {
        let uhd = Size::new(3840, 2160);
        assert_eq!(size_needed(HD, 1.0, &[(uhd, Fit::Fill)]), HD);
        assert_eq!(size_needed(uhd, 1.0, &[(HD, Fit::Fill)]), HD);
        assert_eq!(size_needed(uhd, 1.0, &[(HD, Fit::Fill), (Size::new(2560, 1440), Fit::Fit)]), Size::new(2560, 1440));
        assert_eq!(size_needed(uhd, 1.0, &[]), uhd);
    }

    #[test]
    fn nothing_is_divided_by_nothing() {
        let (cut, place) = lay_out(Size::new(0, 0), 1.0, HD, Fit::Fit);
        assert_eq!((cut.width, place.width), (0.0, 1920));
        assert_eq!(size_needed(HD, 1.0, &[(Size::new(0, 0), Fit::Fill)]), HD);
    }
}
