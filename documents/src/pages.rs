use std::panic::{AssertUnwindSafe, catch_unwind};

use hayro::hayro_interpret::InterpreterSettings;
use hayro::hayro_syntax::{LoadPdfError, Pdf};
use hayro::vello_cpu::color::palette::css::WHITE;
use hayro::{RenderCache, RenderSettings, render};

use crate::Error;

/// Size of the longest side of an image, in pixels.
const MAX_SIDE: f32 = 4_000.0;

/// A PDF, to look at its pages.
pub struct Pages {
    pdf: Pdf,
    sizes: Vec<(f32, f32)>,
}

/// An image without transparency.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// In pixels.
    pub width: u32,
    /// In pixels.
    pub height: u32,
    /// Four bytes by pixel, line after line: blue, green, red and 255.
    pub bgra: Vec<u8>,
}

impl Pages {
    /// Opens a PDF.
    ///
    /// # Errors
    ///
    /// If it is damaged or protected by a password.
    pub fn open(content: Vec<u8>) -> Result<Self, Error> {
        guarded(|| {
            let pdf = Pdf::new(content).map_err(|error| match error {
                LoadPdfError::Decryption(_) => "this PDF is protected",
                LoadPdfError::Invalid => "this PDF can't be read",
            })?;
            let pages = pdf.pages().iter();
            let sizes: Vec<_> = pages.map(|page| page.render_dimensions()).collect();
            match sizes.is_empty() {
                true => Err("this PDF has no page".into()),
                false => Ok(Self { pdf, sizes }),
            }
        })
    }

    /// The width of each page, for a height of 1.
    pub fn ratios(&self) -> Vec<f32> {
        let ratio = |&(width, height): &(f32, f32)| match width / height {
            // Its size makes no sense.
            ratio if !ratio.is_finite() => 1.0,
            ratio => ratio.clamp(0.1, 10.0),
        };
        self.sizes.iter().map(ratio).collect()
    }

    /// Draws a page, with about this width in pixels.
    ///
    /// # Errors
    ///
    /// If it does not exist or can't be drawn.
    pub fn draw(&self, index: usize, width: u32) -> Result<Picture, Error> {
        guarded(|| {
            let page = self.pdf.pages().get(index).ok_or("unknown page")?;
            let (page_width, page_height) = self.sizes[index];
            let scale = (width as f32 / page_width).min(MAX_SIDE / page_width.max(page_height));
            // The image would be empty.
            if !scale.is_finite() || page_width.min(page_height) * scale < 1.0 {
                return Err("this page can't be drawn".into());
            }
            let settings = RenderSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
                ..RenderSettings::default()
            };
            let image = render(
                page,
                &RenderCache::new(),
                &InterpreterSettings::default(),
                &settings,
            );
            let pixels = image.data().iter();
            Ok(Picture {
                width: image.width().into(),
                height: image.height().into(),
                bgra: pixels.flat_map(|it| [it.b, it.g, it.r, 255]).collect(),
            })
        })
    }
}

/// The library may panic on unusual files.
fn guarded<T>(read: impl FnOnce() -> Result<T, Error>) -> Result<T, Error> {
    catch_unwind(AssertUnwindSafe(read)).unwrap_or_else(|_| Err("this PDF can't be read".into()))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A PDF whose pages have these sizes, each with a black square at its bottom left.
    fn pdf(sizes: &[(u32, u32)]) -> Vec<u8> {
        let mut content = String::from("%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R>>endobj\n");
        let mut kids = String::new();
        for (index, (width, height)) in sizes.iter().enumerate() {
            let id = 3 + 2 * index;
            kids += &format!("{id} 0 R ");
            let square = "0 0 50 50 re f";
            content += &format!(
                "{id} 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 {width} {height}]/Contents {} 0 R>>endobj\n\
                 {} 0 obj<</Length {}>>stream\n{square}\nendstream endobj\n",
                id + 1,
                id + 1,
                square.len()
            );
        }
        let count = sizes.len();
        content += &format!("2 0 obj<</Type/Pages/Count {count}/Kids[{kids}]>>endobj\n");
        content += "trailer<</Root 1 0 R>>\n%%EOF";
        content.into_bytes()
    }

    #[test]
    fn pages_are_drawn_one_by_one() {
        let pages = Pages::open(pdf(&[(100, 200), (200, 100)])).unwrap();
        assert_eq!(pages.ratios(), [0.5, 2.0]);
        let picture = pages.draw(0, 50).unwrap();
        assert_eq!((picture.width, picture.height), (50, 100));
        let pixel = |x: usize, y: usize| &picture.bgra[4 * (50 * y + x)..][..4];
        assert_eq!(pixel(5, 95), [0, 0, 0, 255]);
        assert_eq!(pixel(45, 5), [255; 4]);
        assert!(pages.draw(2, 50).is_err());
    }

    #[test]
    fn a_page_never_fills_the_memory() {
        let pages = Pages::open(pdf(&[(1, 14_400), (14_400, 14_400)])).unwrap();
        assert_eq!(pages.ratios(), [0.1, 1.0]);
        assert!(pages.draw(0, 2_000).is_err());
        let picture = pages.draw(1, 100_000).unwrap();
        assert!(picture.width <= 4_000 && picture.height <= 4_000);
    }

    #[test]
    fn damaged_files_are_refused() {
        for content in ["", "%PDF-", "not a PDF"] {
            assert!(Pages::open(content.into()).is_err());
        }
        assert!(Pages::open(pdf(&[])).is_err());
    }
}
