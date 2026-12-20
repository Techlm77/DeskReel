//! Still pictures: read, cut, scaled and turned once, to exactly the monitor's pixels.

use std::fs::File;
use std::os::fd::FromRawFd;
use std::path::Path;

use anyhow::{Context, Result, anyhow};
use deskreel_core::fit::{Cut, Place, Size, lay_out};
use deskreel_core::wallpaper::Fit;
use image::imageops::FilterType;
use image::{DynamicImage, ImageDecoder, ImageReader};

/// Larger ones would need gigabytes just to be read.
const PIXELS_AT_MOST: u64 = 200_000_000;

pub fn open(file: &Path) -> Result<DynamicImage> {
    let mut decoder = ImageReader::open(file)
        .context("The picture cannot be opened. Is it still there, and are you allowed to read it?")?
        .with_guessed_format()?
        .into_decoder()
        .map_err(|_| anyhow!("This picture cannot be read. DeskReel knows JPEG, PNG, WebP, BMP and TIFF."))?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > PIXELS_AT_MOST {
        return Err(anyhow!("This picture is too large ({width} × {height}). Please make it smaller."));
    }
    let turn = decoder.orientation()?;
    let mut picture =
        DynamicImage::from_decoder(decoder).map_err(|_| anyhow!("This picture is damaged and cannot be read."))?;
    picture.apply_orientation(turn);
    Ok(picture)
}

/// A picture ready for the screen: blue, green, red and one unused byte for each pixel, in a file
/// that only lives in memory and that another program can map.
pub struct Sheet {
    pub size: Size,
    pub file: File,
}

impl Sheet {
    pub fn stride(size: Size) -> usize {
        size.width as usize * 4
    }

    pub fn bytes(size: Size) -> usize {
        Self::stride(size) * size.height as usize
    }

    /// One black point, to be stretched over whatever a picture does not cover.
    pub fn black() -> Result<Sheet> {
        Self::with(Size::new(1, 1), &[0, 0, 0, 0xff])
    }

    fn with(size: Size, content: &[u8]) -> Result<Sheet> {
        use std::io::Write;
        let mut file = memory_file()?;
        file.write_all(content).context("no memory for the picture")?;
        Ok(Sheet { size, file })
    }

    /// Draw `picture` for a monitor of `size` real pixels, black where it does not reach.
    pub fn draw(picture: &DynamicImage, size: Size, fit: Fit) -> Result<Sheet> {
        let whole = Size::new(picture.width(), picture.height());
        let (cut, place) = lay_out(whole, 1.0, size, fit);
        let part = part(picture, cut, place);
        let mut content = vec![0u8; Self::bytes(size)];
        for (y, row) in part.rows().enumerate() {
            let start = (y + place.y as usize) * Self::stride(size) + place.x as usize * 4;
            for (pixel, out) in row.zip(content[start..].chunks_exact_mut(4)) {
                let [r, g, b] = pixel.0;
                out.copy_from_slice(&[b, g, r, 0xff]);
            }
        }
        Self::with(size, &content)
    }
}

fn part(picture: &DynamicImage, cut: Cut, place: Place) -> image::RgbImage {
    let (x, y) = (cut.x.round() as u32, cut.y.round() as u32);
    let (w, h) = (cut.width.round().max(1.0) as u32, cut.height.round().max(1.0) as u32);
    let cut = picture.crop_imm(x, y, w, h);
    if (cut.width(), cut.height()) == (place.width, place.height) {
        return cut.into_rgb8();
    }
    cut.resize_exact(place.width, place.height, FilterType::CatmullRom).into_rgb8()
}

fn memory_file() -> Result<File> {
    // SAFETY: the name is a valid C string, and the new file belongs to nobody else
    let fd = unsafe { libc::memfd_create(c"deskreel-picture".as_ptr(), libc::MFD_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error()).context("no shared memory");
    }
    Ok(unsafe { File::from_raw_fd(fd) })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Seek};

    /// Two pixels, red on the left and blue on the right.
    fn red_blue() -> DynamicImage {
        let mut picture = image::RgbImage::new(2, 1);
        picture.put_pixel(0, 0, image::Rgb([255, 0, 0]));
        picture.put_pixel(1, 0, image::Rgb([0, 0, 255]));
        picture.into()
    }

    fn content(mut sheet: Sheet) -> Vec<u8> {
        let mut bytes = vec![];
        sheet.file.rewind().unwrap();
        sheet.file.read_to_end(&mut bytes).unwrap();
        bytes
    }

    #[test]
    fn colours_are_in_the_order_the_screen_wants() {
        let bytes = content(Sheet::draw(&red_blue(), Size::new(2, 1), Fit::Fill).unwrap());
        assert_eq!(bytes, [0, 0, 255, 255, 255, 0, 0, 255]);
    }

    #[test]
    fn what_a_picture_does_not_cover_is_black() {
        let bytes = content(Sheet::draw(&red_blue(), Size::new(2, 3), Fit::Fit).unwrap());
        assert_eq!(bytes.len(), 24);
        assert!(bytes[..8].iter().all(|b| *b == 0) && bytes[16..].iter().all(|b| *b == 0));
        assert_eq!(&bytes[8..12], &[0, 0, 255, 255]);
    }

    #[test]
    fn a_file_that_is_no_picture_is_refused_in_plain_words() {
        let file = std::env::temp_dir().join(format!("deskreel-no-picture-{}", std::process::id()));
        std::fs::write(&file, "hello").unwrap();
        let words = open(&file).unwrap_err().to_string();
        std::fs::remove_file(&file).unwrap();
        assert!(words.contains("cannot be read") && words.contains("JPEG"), "{words}");
        assert!(open(&file).unwrap_err().to_string().contains("still there"));
    }
}
