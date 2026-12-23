//! Re-encode one raster at a time. Never flatten transparency or animations.
use image::{
    DynamicImage, ImageDecoder, ImageFormat, ImageReader,
    codecs::{
        jpeg::JpegEncoder,
        png::{CompressionType, FilterType, PngEncoder},
    },
    imageops::FilterType as Resize,
};
use std::io::Cursor;

pub const MAX_FILE: u64 = 96 * 1024 * 1024;
const MAX_SIDE: u32 = 1600;
const QUALITY: u8 = 70;

pub struct Picture {
    pub data: Vec<u8>,
    pub format: ImageFormat,
}

impl Picture {
    pub fn extension(&self) -> &'static str {
        if self.format == ImageFormat::Jpeg {
            "jpg"
        } else {
            "png"
        }
    }
}

pub fn optimize(data: &[u8], format: ImageFormat) -> Option<Picture> {
    if !matches!(
        format,
        ImageFormat::Jpeg | ImageFormat::Png | ImageFormat::Bmp
    ) || image::guess_format(data).ok()? != format
        || (format == ImageFormat::Png && data.windows(4).any(|s| s == b"acTL"))
    {
        return None;
    }
    let mut reader = ImageReader::with_format(Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(32768);
    limits.max_image_height = Some(32768);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let (width, height) = decoder.dimensions();
    if u64::from(width) * u64::from(height) > 64_000_000
        || decoder.total_bytes() > 256 * 1024 * 1024
    {
        return None;
    }
    let orientation = decoder.orientation().ok()?;
    let mut img = DynamicImage::from_decoder(decoder).ok()?;
    img.apply_orientation(orientation);
    if img.width().max(img.height()) > MAX_SIDE {
        img = img.resize(MAX_SIDE, MAX_SIDE, Resize::Triangle);
    }
    let transparent = img.color().has_alpha() && img.to_rgba8().pixels().any(|p| p[3] != 255);
    let mut best = None;
    if !transparent {
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, QUALITY)
            .encode_image(&img.to_rgb8())
            .ok()?;
        best = Some(Picture {
            data: jpeg,
            format: ImageFormat::Jpeg,
        });
    }
    // Charts and screenshots can be much smaller as PNG, with sharper text.
    if format != ImageFormat::Jpeg {
        let mut png = Vec::new();
        let encoder =
            PngEncoder::new_with_quality(&mut png, CompressionType::Best, FilterType::Adaptive);
        if transparent {
            img.to_rgba8().write_with_encoder(encoder).ok()?;
        } else {
            img.to_rgb8().write_with_encoder(encoder).ok()?;
        }
        if best
            .as_ref()
            .is_none_or(|jpeg| png.len() <= jpeg.data.len())
        {
            best = Some(Picture {
                data: png,
                format: ImageFormat::Png,
            });
        }
    }
    best.filter(|p| p.data.len() < data.len())
}
