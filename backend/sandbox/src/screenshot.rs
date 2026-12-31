//! Keep only a bounded, still PNG. Re-encoding removes metadata and trailing
//! bytes. The test author must ensure that the visible pixels are safe to keep.

use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use png::{BitDepth, ColorType};
use std::io::Cursor;

pub(crate) const MAX_BYTES: usize = 4 * 1024 * 1024;

/// A predeclared slot uses the one-based selection row and attempt number.
pub fn is_screenshot(name: &str) -> bool {
    let Some((row, attempt)) = name
        .strip_prefix("screenshot-")
        .and_then(|name| name.strip_suffix(".png"))
        .and_then(|name| name.split_once('-'))
    else {
        return false;
    };
    [row, attempt]
        .iter()
        .all(|n| !n.starts_with(['0', '+']) && n.parse::<u32>().is_ok())
}

/// Encode a sanitized screenshot for the worker's text-only file map.
pub fn encode_screenshot(png: &[u8], max_bytes: usize) -> Result<String> {
    Ok(STANDARD.encode(clean(png, max_bytes.min(MAX_BYTES))?))
}

/// Validate the complete remote or saved payload before writing an image.
pub fn decode_screenshot(encoded: &str, max_bytes: usize) -> Result<Vec<u8>> {
    let limit = max_bytes.min(MAX_BYTES);
    ensure!(encoded.len() <= limit, "screenshot exceeds limit");
    clean(&STANDARD.decode(encoded)?, limit)
}

fn clean(data: &[u8], limit: usize) -> Result<Vec<u8>> {
    ensure!(data.len() <= limit, "screenshot exceeds limit");
    let mut decoder = png::Decoder::new(Cursor::new(data));
    decoder.set_ignore_text_chunk(true);
    decoder.set_ignore_iccp_chunk(true);
    decoder.set_limits(png::Limits { bytes: MAX_BYTES });
    let info = decoder.read_header_info()?;
    ensure!(
        info.width <= 4096
            && info.height <= 4096
            && info.width * info.height <= 4096 * 2160
            && info.bit_depth == BitDepth::Eight
            && matches!(info.color_type, ColorType::Rgb | ColorType::Rgba),
        "unsupported screenshot size or color"
    );
    let mut reader = decoder.read_info()?;
    ensure!(
        reader.info().animation_control.is_none(),
        "animated screenshot"
    );
    let mut pixels = vec![
        0;
        reader
            .output_buffer_size()
            .context("invalid screenshot size")?
    ];
    let frame = reader.next_frame(&mut pixels)?;
    reader.finish()?;
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, frame.width, frame.height);
    encoder.set_color(frame.color_type);
    encoder.set_compression(png::Compression::Fast);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&pixels[..frame.buffer_size()])?;
    writer.finish()?;
    // The remote reply also has to fit the per-file cap after base64 encoding.
    ensure!(
        bytes.len() <= limit / 4 * 3,
        "encoded screenshot exceeds limit"
    );
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_canonical_slot_names_are_valid() {
        assert!(is_screenshot("screenshot-42-1.png"));
        for name in [
            "../screenshot-1-1.png",
            "screenshot-0-1.png",
            "screenshot-1-00.png",
            "screenshot-+1-2.png",
            "screenshot-1-2-3.png",
            "screenshot-1-1.jpg",
            "screenshot-1-4294967296.png",
        ] {
            assert!(!is_screenshot(name));
        }
    }

    fn sample(width: u32) -> Vec<u8> {
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, width, 1);
        encoder.set_color(ColorType::Rgb);
        encoder
            .add_text_chunk("Note".into(), "test metadata".into())
            .unwrap();
        let mut writer = encoder.write_header().unwrap();
        writer
            .write_image_data(&vec![5; width as usize * 3])
            .unwrap();
        writer.finish().unwrap();
        bytes
    }

    #[test]
    fn preserve_pixels_without_metadata() {
        let image = sample(2);
        let payload = encode_screenshot(&image, 1024).unwrap();
        let clean = decode_screenshot(&payload, 1024).unwrap();
        let mut reader = png::Decoder::new(Cursor::new(clean)).read_info().unwrap();
        assert!(reader.info().uncompressed_latin1_text.is_empty());
        let mut pixels = [0; 6];
        reader.next_frame(&mut pixels).unwrap();
        assert_eq!(pixels, [5; 6]);
    }

    #[test]
    fn incomplete_or_oversized_data_is_unavailable() {
        let image = sample(2);
        assert!(encode_screenshot(&image[..image.len() - 2], 1024).is_err());
        assert!(encode_screenshot(&image, 16).is_err());
        assert!(encode_screenshot(&sample(4097), 1024).is_err());
        assert!(decode_screenshot("not base64", 1024).is_err());
        assert!(decode_screenshot(&STANDARD.encode(&image), 8).is_err());
    }
}
