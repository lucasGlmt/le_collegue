use std::io::Cursor;

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, Rgba, RgbaImage};

use crate::Error;

/// Longest side of an image given to a model, in pixels: they reduce bigger ones anyway.
const MAX_SIDE: u32 = 1568;
/// Longest side of an image that is read.
const MAX_SOURCE_SIDE: u32 = 20_000;
/// Memory that reading an image can take, in bytes.
const MAX_MEMORY: u64 = 256 * 1024 * 1024;
/// Size above which an image is made lighter by losing some details, in bytes.
const MAX_SIZE: usize = 2 * 1024 * 1024;

/// An image that a model can look at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    /// PNG or JPEG.
    pub content: Vec<u8>,
    /// Its width and height, in pixels.
    pub size: (u32, u32),
    /// Those that it had before it was reduced.
    pub original: (u32, u32),
}

/// Whether a file looks like an image that [`image`](fn@image) reads.
pub fn is_image(bytes: &[u8]) -> bool {
    matches!(
        image::guess_format(bytes),
        Ok(ImageFormat::Png | ImageFormat::Jpeg)
    )
}

/// Prepares a PNG or JPEG image for a model: upright, not too big, and without what cameras add
/// to it, such as the place.
///
/// # Errors
///
/// If it is something else, too big or damaged.
pub fn image(bytes: &[u8]) -> Result<Image, Error> {
    if !is_image(bytes) {
        return Err("only PNG and JPEG images can be looked at".into());
    }
    let mut reader = ImageReader::new(Cursor::new(bytes)).with_guessed_format()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_SOURCE_SIDE);
    limits.max_image_height = Some(MAX_SOURCE_SIDE);
    limits.max_alloc = Some(MAX_MEMORY);
    reader.limits(limits);
    let mut decoder = reader.into_decoder()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder)?;
    image.apply_orientation(orientation);

    let original = (image.width(), image.height());
    if original.0.max(original.1) > MAX_SIDE {
        image = image.resize(MAX_SIDE, MAX_SIDE, FilterType::Triangle);
    }
    if image.color().has_alpha() {
        // Dark texts would disappear on what models put behind.
        let white = Rgba([255, 255, 255, 255]);
        let mut page = RgbaImage::from_pixel(image.width(), image.height(), white);
        image::imageops::overlay(&mut page, &image.to_rgba8(), 0, 0);
        image = page.into();
    }
    let image = image.to_rgb8();
    let mut content = Vec::new();
    image.write_to(&mut Cursor::new(&mut content), ImageFormat::Png)?;
    if content.len() > MAX_SIZE {
        content.clear();
        image.write_with_encoder(JpegEncoder::new_with_quality(&mut content, 85))?;
    }
    Ok(Image {
        content,
        size: image.dimensions(),
        original,
    })
}

#[cfg(test)]
mod tests {
    use image::{Rgb, RgbImage};

    use super::*;

    fn encoded(image: impl Into<DynamicImage>, format: ImageFormat) -> Vec<u8> {
        let mut bytes = Vec::new();
        let image = image.into();
        image
            .write_to(&mut Cursor::new(&mut bytes), format)
            .unwrap();
        bytes
    }

    #[test]
    fn big_images_are_reduced() {
        let photo = encoded(RgbImage::new(3136, 1000), ImageFormat::Jpeg);
        let read = image(&photo).unwrap();
        assert_eq!((read.size, read.original), ((1568, 500), (3136, 1000)));
        let again = image::load_from_memory(&read.content).unwrap();
        assert_eq!((again.width(), again.height()), read.size);

        let small = image(&encoded(RgbImage::new(30, 40), ImageFormat::Png)).unwrap();
        assert_eq!((small.size, small.original), ((30, 40), (30, 40)));
    }

    #[test]
    fn transparent_images_are_put_on_white() {
        let clear = RgbaImage::from_pixel(4, 4, Rgba([0, 0, 0, 0]));
        let read = image(&encoded(clear, ImageFormat::Png)).unwrap();
        let read = image::load_from_memory(&read.content).unwrap().to_rgb8();
        assert_eq!(*read.get_pixel(1, 1), Rgb([255, 255, 255]));
    }

    #[test]
    fn detailed_images_are_made_lighter() {
        let mut seed = 1_u32;
        let noise = RgbImage::from_fn(1500, 1500, |_, _| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let [_, a, b, c] = seed.to_le_bytes();
            Rgb([a, b, c])
        });
        let bytes = encoded(noise, ImageFormat::Png);
        assert!(bytes.len() > MAX_SIZE);
        let read = image(&bytes).unwrap().content;
        assert!(read.len() < bytes.len() && read.starts_with(&[0xff, 0xd8]));
    }

    #[test]
    fn others_are_refused() {
        let png = encoded(RgbImage::new(300, 300), ImageFormat::Png);
        for wrong in [b"".as_slice(), b"text", b"GIF89a", &png[..png.len() / 2]] {
            assert!(image(wrong).is_err());
        }
        // The size that it claims, in its header.
        let mut huge = png;
        huge[16..24].copy_from_slice(&[0, 1, 0, 0, 0, 1, 0, 0]);
        assert!(image(&huge).is_err());
    }
}
