//! RGBA8 images and PNG output (with optional text metadata).

use crate::Error;

/// An RGBA8 image.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    /// Width in pixels.
    pub width: u32,
    /// Height in pixels.
    pub height: u32,
    /// Row-major RGBA8 pixels.
    pub pixels: Vec<u8>,
    /// PNG text metadata (keyword, text) written by [`Image::save_png`].
    pub metadata: Vec<(String, String)>,
}

impl Image {
    /// Encodes as PNG bytes, including `tEXt` metadata chunks.
    pub fn to_png(&self) -> Result<Vec<u8>, Error> {
        let mut out = Vec::new();
        image::codecs::png::PngEncoder::new(&mut out).write_image_fn(self).map_err(|e| Error::Image(e.to_string()))?;
        if !self.metadata.is_empty() && out.len() > 12 {
            // Insert tEXt chunks before IEND (the last 12 bytes).
            let iend = out.split_off(out.len() - 12);
            for (k, v) in &self.metadata {
                let mut data = Vec::new();
                data.extend(k.bytes().filter(|b| (32..127).contains(b)).take(79));
                data.push(0);
                data.extend(v.chars().map(|c| if (c as u32) < 256 { c as u8 } else { b'?' }));
                out.extend((data.len() as u32).to_be_bytes());
                let mut chunk = b"tEXt".to_vec();
                chunk.extend(&data);
                out.extend(&chunk);
                out.extend(crc32(&chunk).to_be_bytes());
            }
            out.extend(iend);
        }
        Ok(out)
    }

    /// Saves as PNG.
    pub fn save_png(&self, path: impl AsRef<std::path::Path>) -> Result<(), Error> {
        let bytes = self.to_png()?;
        std::fs::write(path, bytes).map_err(|e| Error::Image(e.to_string()))
    }
}

trait WriteFn {
    fn write_image_fn(self, img: &Image) -> image::ImageResult<()>;
}

impl<W: std::io::Write> WriteFn for image::codecs::png::PngEncoder<W> {
    fn write_image_fn(self, img: &Image) -> image::ImageResult<()> {
        use image::ImageEncoder;
        self.write_image(&img.pixels, img.width, img.height, image::ExtendedColorType::Rgba8)
    }
}

fn crc32(data: &[u8]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for &b in data {
        crc ^= b as u32;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
        }
    }
    !crc
}

#[cfg(test)]
mod tests {
    #[test]
    fn crc_reference() {
        assert_eq!(super::crc32(b"IEND"), 0xAE42_6082);
    }
}
