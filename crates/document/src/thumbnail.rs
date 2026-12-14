//! Document thumbnails for library list/grid icons: the first page of
//! a PDF (see `pdf::first_page_thumbnail_png`) and the first frame of
//! an image document, downscaled once and cached by the host app
//! (content-addressed document ids make thumbnails immutable).

use hippo_core::*;
use image::ImageReader;
use std::io::Cursor;

/// Downscale an image document's bytes (PNG/JPEG/GIF first frame) to a
/// JPEG thumbnail at most `max_width` px wide (tall images keep their
/// aspect within a square bound so covers stay reasonable). Returns
/// the encoded bytes; the host serves them as `image/jpeg`.
/// Decoding is bounded by the caller's byte cap — thumbnail callers
/// pass already size-capped blob bytes.
pub fn image_thumbnail(bytes: &[u8], max_width: u32) -> CoreResult<Vec<u8>> {
    let img = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| CoreError::Parse(format!("thumbnail decode: {e}")))?
        .decode()
        .map_err(|e| CoreError::Parse(format!("thumbnail decode: {e}")))?;
    // thumbnail() scales to fill the bound (upscaling small images);
    // only shrink when actually over the bound.
    let thumb = if img.width() > max_width {
        img.thumbnail(max_width, max_width)
    } else {
        img
    };
    let mut out = Vec::new();
    thumb
        .write_to(&mut Cursor::new(&mut out), image::ImageFormat::Jpeg)
        .map_err(|e| CoreError::Parse(format!("thumbnail encode: {e}")))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbaImage::from_pixel(w, h, image::Rgba([200, 40, 40, 255]));
        let mut bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn large_image_downscales_to_bound() {
        let out = image_thumbnail(&sample_png(800, 400), 320).unwrap();
        let decoded = image::load_from_memory(&out).unwrap();
        assert!(decoded.width() <= 320);
        assert_eq!(decoded.height(), 160);
    }

    #[test]
    fn small_image_unchanged_size() {
        let out = image_thumbnail(&sample_png(100, 50), 320).unwrap();
        let decoded = image::load_from_memory(&out).unwrap();
        assert_eq!((decoded.width(), decoded.height()), (100, 50));
    }

    #[test]
    fn garbage_bytes_error() {
        assert!(image_thumbnail(b"not an image", 320).is_err());
    }
}
