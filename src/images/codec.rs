use super::{ImgError, ThumbSize};
use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use std::io::Cursor;

const MAX_DIMENSION: u32 = 8192;
const WEBP_QUALITY: u8 = 80;

pub fn resize(content_type: &str, bytes: &[u8], size: ThumbSize) -> Result<Vec<u8>, ImgError> {
    let format = image_format(content_type).ok_or_else(|| {
        eprintln!("Image proxy unsupported content type: {content_type:?}");
        ImgError::Upstream
    })?;
    if !magic_matches(bytes, format) {
        eprintln!("Image proxy content does not match declared format: {format:?}");
        return Err(ImgError::Upstream);
    }
    let image = decode(bytes, format)?;
    let (width, height) = (image.width(), image.height());
    if width == 0 || height == 0 || width > MAX_DIMENSION || height > MAX_DIMENSION {
        eprintln!("Image proxy dimensions exceed limits: width={width} height={height}");
        return Err(ImgError::Upstream);
    }
    let target = size.width();
    let image = if width > target {
        image.resize(
            target,
            scaled_height(width, height, target),
            image::imageops::FilterType::Lanczos3,
        )
    } else {
        image
    };
    encode(image)
}

fn image_format(content_type: &str) -> Option<ImageFormat> {
    let media = content_type.split(';').next()?.trim();
    if media.eq_ignore_ascii_case("image/jpeg") {
        Some(ImageFormat::Jpeg)
    } else if media.eq_ignore_ascii_case("image/png") {
        Some(ImageFormat::Png)
    } else if media.eq_ignore_ascii_case("image/webp") {
        Some(ImageFormat::WebP)
    } else if media.eq_ignore_ascii_case("image/gif") {
        Some(ImageFormat::Gif)
    } else {
        None
    }
}

fn magic_matches(bytes: &[u8], format: ImageFormat) -> bool {
    match format {
        ImageFormat::Jpeg => bytes.starts_with(&[0xFF, 0xD8, 0xFF]),
        ImageFormat::Png => bytes.starts_with(b"\x89PNG\r\n\x1A\n"),
        ImageFormat::Gif => bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a"),
        ImageFormat::WebP => {
            bytes.len() >= 12 && bytes.starts_with(b"RIFF") && &bytes[8..12] == b"WEBP"
        }
        _ => false,
    }
}

fn decode(bytes: &[u8], format: ImageFormat) -> Result<DynamicImage, ImgError> {
    let mut limits = Limits::default();
    limits.max_alloc = Some(u64::from(MAX_DIMENSION) * u64::from(MAX_DIMENSION) * 4);
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    reader.limits(limits);
    reader.decode().map_err(|error| {
        eprintln!("Image proxy decode failed: format={format:?} error={error}");
        ImgError::Upstream
    })
}

fn scaled_height(width: u32, height: u32, target: u32) -> u32 {
    let scaled = u64::from(height) * u64::from(target) / u64::from(width);
    u32::try_from(scaled).unwrap_or(1).max(1)
}

fn encode(image: DynamicImage) -> Result<Vec<u8>, ImgError> {
    let rgba = image.into_rgba8();
    let mut buffer = Vec::new();
    let mut encoder = image_webp::WebPEncoder::new(&mut buffer);
    let mut params = image_webp::EncoderParams::default();
    params.use_lossy = true;
    params.lossy_quality = WEBP_QUALITY;
    encoder.set_params(params);
    encoder
        .encode(
            rgba.as_raw(),
            rgba.width(),
            rgba.height(),
            image_webp::ColorType::Rgba8,
        )
        .map_err(|error| {
            eprintln!("Image proxy WebP encode failed: {error}");
            ImgError::Upstream
        })?;
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageBuffer, Rgb};

    fn png(width: u32, height: u32) -> Vec<u8> {
        let image: ImageBuffer<Rgb<u8>, Vec<u8>> =
            ImageBuffer::from_pixel(width, height, Rgb([20, 40, 60]));
        let mut bytes = Vec::new();
        DynamicImage::ImageRgb8(image)
            .write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    fn decoded_size(bytes: &[u8]) -> (u32, u32) {
        let image = image::load_from_memory_with_format(bytes, ImageFormat::WebP).unwrap();
        (image.width(), image.height())
    }

    #[test]
    fn narrower_source_keeps_its_width() {
        let bytes = resize("image/png", &png(40, 20), ThumbSize::W500).unwrap();
        assert_eq!(decoded_size(&bytes), (40, 20));
    }

    #[test]
    fn wider_source_scales_down_to_the_thumb_width() {
        let bytes = resize("image/png", &png(1000, 10), ThumbSize::W500).unwrap();
        assert_eq!(decoded_size(&bytes), (500, 5));
    }
}
