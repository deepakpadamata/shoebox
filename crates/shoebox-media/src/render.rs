//! Decoding, orientation and the thumbnail/preview renditions.

use crate::{AnalyzeError, Rendition};
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageFormat};

/// Square thumbnail edge.
pub const THUMB_SIZE: u32 = 256;
/// Preview long edge (smaller images are kept at their size). Enough for a full-screen view on
/// a phone or laptop; zooming further in shows the original where the device holds it.
pub const PREVIEW_LONG_EDGE: u32 = 1280;
/// AVIF quality (ravif's 0–100 scale) and encoder speed (10 is the fastest) of a preview. About
/// 0.12 of the old JPEG preview's size; 130 ms a 12 MP photo on one Apple M core.
const PREVIEW_AVIF_QUALITY: f32 = 55.0;
const PREVIEW_AVIF_SPEED: u8 = 10;
/// Faces and text are found in pictures brought down to at most this long edge: an original,
/// or a preview (which is smaller).
pub const INDEX_LONG_EDGE: u32 = 2048;
/// Previews made before they were AVIF: JPEG at quality 85, this long edge. Still made again,
/// byte for byte, for photos whose record holds such a preview (`crate::remake_preview`).
const JPEG_PREVIEW_LONG_EDGE: u32 = 2048;
const JPEG_PREVIEW_QUALITY: u8 = 85;

/// JPEG decoders happily return a partly grey picture for a cut-off file; an importer must not
/// accept that. Walk the file's own structure and require that the first image ends with an
/// end-of-image marker. Anything after it is fine: phones append gain maps, motion-photo videos
/// and vendor trailers (so "the file ends with FFD9" is not the test).
pub(crate) fn jpeg_image_end(bytes: &[u8]) -> Option<usize> {
    let mut i = 2; // after SOI
    while i + 1 < bytes.len() {
        if bytes[i] != 0xFF {
            // Entropy-coded data between markers is handled below; here it means damage.
            return None;
        }
        let m = bytes[i + 1];
        match m {
            0xFF => i += 1,
            0xD9 => return Some(i + 2),
            0x01 | 0xD0..=0xD8 => i += 2,
            _ => {
                if i + 3 >= bytes.len() {
                    return None;
                }
                let len = u16::from_be_bytes([bytes[i + 2], bytes[i + 3]]) as usize;
                i += 2 + len;
                if m == 0xDA {
                    // Scan data: runs until a marker that is not a stuffed zero or a restart.
                    while i + 1 < bytes.len() {
                        if bytes[i] == 0xFF
                            && bytes[i + 1] != 0x00
                            && !(0xD0..=0xD7).contains(&bytes[i + 1])
                        {
                            break;
                        }
                        i += 1;
                    }
                }
            }
        }
    }
    None
}

/// System decoders accept a cut-off HEIC and return a partly grey picture, like JPEG decoders
/// do. HEIC and AVIF are ISO box files: the top-level boxes must follow one another and end
/// exactly at the end of the file (a cut lands inside `mdat`, whose size then points past it).
fn bmff_is_complete(bytes: &[u8]) -> bool {
    let mut pos = 0usize;
    while pos < bytes.len() {
        let Some(head) = bytes.get(pos..pos + 8) else {
            return false;
        };
        let size = match u32::from_be_bytes([head[0], head[1], head[2], head[3]]) {
            0 => return true, // runs to the end of the file
            1 => match bytes.get(pos + 8..pos + 16) {
                Some(b) => u64::from_be_bytes(b.try_into().expect("8 bytes")),
                None => return false,
            },
            n => u64::from(n),
        };
        let Some(end) = usize::try_from(size)
            .ok()
            .and_then(|s| pos.checked_add(s))
            .filter(|end| *end <= bytes.len() && size >= 8)
        else {
            return false;
        };
        pos = end;
    }
    true
}

fn jpeg_is_complete(bytes: &[u8]) -> bool {
    jpeg_image_end(bytes).is_some()
}

pub fn decode(bytes: &[u8], format: ImageFormat) -> Result<DynamicImage, AnalyzeError> {
    if format == ImageFormat::Jpeg && !jpeg_is_complete(bytes) {
        return Err(AnalyzeError::Decode(
            "truncated JPEG (missing end-of-image marker)".into(),
        ));
    }
    image::load_from_memory_with_format(bytes, format)
        .map_err(|e| AnalyzeError::Decode(e.to_string()))
}

/// A HEIC/AVIF decoder the platform provides (macOS ImageIO), registered by the app at start-up.
/// It returns the picture upright, with the file's own rotation and mirroring applied (as libheif
/// does), so the EXIF orientation is never applied on top.
pub trait PlatformDecoder: Send + Sync {
    fn decode(&self, bytes: &[u8]) -> Result<DynamicImage, AnalyzeError>;
}

static PLATFORM: std::sync::OnceLock<Box<dyn PlatformDecoder>> = std::sync::OnceLock::new();

/// Use `decoder` for HEIC and AVIF from now on, ahead of libheif. Only the first call counts.
pub fn set_platform_decoder(decoder: Box<dyn PlatformDecoder>) {
    let _ = PLATFORM.set(decoder);
}

/// HEIC and AVIF: the platform's decoder when one is registered, else libheif (feature `heic`),
/// else the file is reported as unsupported.
pub fn decode_heic(bytes: &[u8]) -> Result<DynamicImage, AnalyzeError> {
    if !bmff_is_complete(bytes) {
        return Err(AnalyzeError::Decode(
            "truncated HEIC/AVIF (a box runs past the end of the file)".into(),
        ));
    }
    match PLATFORM.get() {
        Some(platform) => platform.decode(bytes),
        None => decode_libheif(bytes),
    }
}

#[cfg(feature = "heic")]
fn decode_libheif(bytes: &[u8]) -> Result<DynamicImage, AnalyzeError> {
    use libheif_rs::HeifErrorCode;
    use libheif_rs::{ColorSpace, HeifContext, LibHeif, RgbChroma};
    // A codec this build lacks (AV1 in a static build) is a file to skip, not a broken one.
    let err = |e: libheif_rs::HeifError| match e.code {
        // Plugins are not loaded in our builds, so this one means "no decoder for this codec".
        HeifErrorCode::UnsupportedFeature
        | HeifErrorCode::UnsupportedFileType
        | HeifErrorCode::PluginLoadingError => {
            AnalyzeError::Unsupported(format!("this build cannot decode it ({})", e.message))
        }
        _ => AnalyzeError::Decode(e.to_string()),
    };
    let lib = LibHeif::new();
    let ctx = HeifContext::read_from_bytes(bytes).map_err(err)?;
    let handle = ctx.primary_image_handle().map_err(err)?;
    let img = lib
        .decode(&handle, ColorSpace::Rgb(RgbChroma::Rgb), None)
        .map_err(err)?;
    let plane = img
        .planes()
        .interleaved
        .ok_or_else(|| AnalyzeError::Decode("no interleaved plane".into()))?;
    let (w, h) = (plane.width, plane.height);
    let mut rgb = Vec::with_capacity((w * h * 3) as usize);
    for row in plane.data.chunks(plane.stride).take(h as usize) {
        rgb.extend_from_slice(&row[..(w * 3) as usize]);
    }
    image::RgbImage::from_raw(w, h, rgb)
        .map(DynamicImage::ImageRgb8)
        .ok_or_else(|| AnalyzeError::Decode("bad HEIC pixel buffer".into()))
}

#[cfg(not(feature = "heic"))]
fn decode_libheif(_bytes: &[u8]) -> Result<DynamicImage, AnalyzeError> {
    Err(AnalyzeError::Unsupported(
        "HEIC support is not compiled in (enable the `heic` feature)".into(),
    ))
}

/// Apply an EXIF orientation (1–8) so the pixels are upright.
pub fn orient(mut image: DynamicImage, exif_orientation: u16) -> DynamicImage {
    if let Some(o) = Orientation::from_exif(exif_orientation as u8) {
        image.apply_orientation(o);
    }
    image
}

/// Baseline JPEG with 4:2:0 chroma (what cameras write): 13% smaller than the `image` crate's
/// 4:2:2 at the same quality and 2.6 times as fast (2048 px previews of 20 camera photos: 529 →
/// 459 KB, 68 → 27 ms on x86). Not with optimized Huffman tables: zune-jpeg 0.5 (the `image`
/// crate's decoder, so the import of such a file) decodes those 4:2:0 files to the wrong colours.
fn encode_jpeg(image: &DynamicImage, quality: u8) -> Result<Rendition, AnalyzeError> {
    let rgb = image.to_rgb8();
    let (width, height) = (rgb.width(), rgb.height());
    let too_big = || AnalyzeError::Decode(format!("{width}x{height} is too big to encode"));
    let mut bytes = Vec::new();
    let mut encoder = jpeg_encoder::Encoder::new(&mut bytes, quality);
    encoder.set_sampling_factor(jpeg_encoder::SamplingFactor::R_4_2_0);
    encoder
        .encode(
            rgb.as_raw(),
            u16::try_from(width).map_err(|_| too_big())?,
            u16::try_from(height).map_err(|_| too_big())?,
            jpeg_encoder::ColorType::Rgb,
        )
        .map_err(|e| AnalyzeError::Decode(e.to_string()))?;
    Ok(Rendition {
        bytes,
        mime: "image/jpeg".into(),
        width,
        height,
    })
}

/// AVIF (4:4:4, 8 bit, sRGB) of an opaque picture. One thread and so one tile: rav1e splits a
/// picture into a tile per thread, so a fixed count is what keeps the bytes (and the hash in the
/// record) the same on every device. Its assembly and plain-Rust paths give the same bytes.
fn encode_avif(image: &DynamicImage) -> Result<Rendition, AnalyzeError> {
    let rgb = image.to_rgb8();
    let (width, height) = (rgb.width(), rgb.height());
    let pixels: Vec<ravif::RGB8> = rgb
        .as_raw()
        .as_chunks::<3>()
        .0
        .iter()
        .map(|&[r, g, b]| ravif::RGB8::new(r, g, b))
        .collect();
    let encoded = ravif::Encoder::new()
        .with_quality(PREVIEW_AVIF_QUALITY)
        .with_speed(PREVIEW_AVIF_SPEED)
        .with_num_threads(Some(1))
        .encode_rgb(ravif::Img::new(
            &pixels[..],
            width as usize,
            height as usize,
        ))
        .map_err(|e| AnalyzeError::Decode(format!("could not encode the preview: {e}")))?;
    Ok(Rendition {
        bytes: encoded.avif_file,
        mime: "image/avif".into(),
        width,
        height,
    })
}

/// The picture brought down to at most `edge` px on its long side (never up).
fn fit(image: DynamicImage, edge: u32) -> DynamicImage {
    if image.width().max(image.height()) > edge {
        image.resize(edge, edge, FilterType::Triangle)
    } else {
        image
    }
}

/// Center-cropped square thumbnail.
pub fn thumbnail(image: &DynamicImage) -> Result<Rendition, AnalyzeError> {
    encode_jpeg(
        &image.resize_to_fill(THUMB_SIZE, THUMB_SIZE, FilterType::Triangle),
        80,
    )
}

/// The thumbnail of a decoded picture that is not yet upright, cut from the preview-sized
/// picture exactly as [`renditions`] cuts it, so re-making it from an original gives the
/// same bytes the import made.
pub fn thumb_from(image: DynamicImage, exif_orientation: u16) -> Result<Rendition, AnalyzeError> {
    thumbnail(&orient(fit(image, PREVIEW_LONG_EDGE), exif_orientation))
}

/// Triangle resample weights for one axis, matching `image::imageops::resize`
/// with `FilterType::Triangle`: kernel `max(0, 1 - |x|)` scaled by the
/// downscale factor, weights normalized.
fn triangle_weights(src: u32, dst: u32) -> Vec<(u32, Vec<f32>)> {
    let ratio = src as f32 / dst as f32;
    let sratio = ratio.max(1.0);
    (0..dst)
        .map(|d| {
            let mut inputx = (d as f32 + 0.5) * ratio;
            let left = ((inputx - sratio).floor() as i64).clamp(0, src as i64 - 1) as u32;
            let right = ((inputx + sratio).ceil() as i64).clamp(left as i64 + 1, src as i64) as u32;
            inputx -= 0.5;
            let mut ws: Vec<f32> = (left..right)
                .map(|i| (1.0 - ((i as f32 - inputx) / sratio).abs()).max(0.0))
                .collect();
            let sum: f32 = ws.iter().sum();
            for w in &mut ws {
                *w /= sum;
            }
            (left, ws)
        })
        .collect()
}

fn resize_threads(work: u64) -> usize {
    if work < 1_000_000 {
        return 1;
    }
    std::thread::available_parallelism().map_or(4, |n| n.get()).clamp(1, 8)
}

fn resample_vertical_u8(src: &[u8], w: u32, h: u32, h_out: u32) -> Vec<f32> {
    let weights = triangle_weights(h, h_out);
    let mut out = vec![0f32; w as usize * h_out as usize * 3];
    let row_len = w as usize * 3;
    let threads = resize_threads(w as u64 * h_out as u64);
    let chunk_rows = (h_out as usize).div_ceil(threads).max(1);
    let weights = &weights;
    std::thread::scope(|scope| {
        for (chunk_idx, chunk) in out.chunks_mut(chunk_rows * row_len).enumerate() {
            let base_row = chunk_idx * chunk_rows;
            scope.spawn(move || {
                for (local, row) in chunk.chunks_mut(row_len).enumerate() {
                    let (left, ws) = &weights[base_row + local];
                    for x in 0..w as usize {
                        for (tap, &weight) in ws.iter().enumerate() {
                            let s = ((*left as usize + tap) * w as usize + x) * 3;
                            let d = x * 3;
                            row[d] += f32::from(src[s]) * weight;
                            row[d + 1] += f32::from(src[s + 1]) * weight;
                            row[d + 2] += f32::from(src[s + 2]) * weight;
                        }
                    }
                }
            });
        }
    });
    out
}

fn resample_horizontal_f32(src: &[f32], w: u32, h: u32, w_out: u32) -> Vec<u8> {
    let weights = triangle_weights(w, w_out);
    let mut out = vec![0u8; w_out as usize * h as usize * 3];
    let row_len = w_out as usize * 3;
    let threads = resize_threads(w_out as u64 * h as u64);
    let chunk_rows = (h as usize).div_ceil(threads).max(1);
    let weights = &weights;
    std::thread::scope(|scope| {
        for (chunk_idx, chunk) in out.chunks_mut(chunk_rows * row_len).enumerate() {
            let base_row = chunk_idx * chunk_rows;
            scope.spawn(move || {
                for (local, row) in chunk.chunks_mut(row_len).enumerate() {
                    let y = (base_row + local) * w as usize;
                    for (dx, (left, ws)) in weights.iter().enumerate() {
                        let (mut r, mut g, mut b) = (0f32, 0f32, 0f32);
                        for (tap, &weight) in ws.iter().enumerate() {
                            let s = (y + *left as usize + tap) * 3;
                            r += src[s] * weight;
                            g += src[s + 1] * weight;
                            b += src[s + 2] * weight;
                        }
                        let d = dx * 3;
                        row[d] = r.round().clamp(0.0, 255.0) as u8;
                        row[d + 1] = g.round().clamp(0.0, 255.0) as u8;
                        row[d + 2] = b.round().clamp(0.0, 255.0) as u8;
                    }
                }
            });
        }
    });
    out
}

/// [`fit`], but with a parallel separable Triangle resize. Used only by
/// [`upright`] (faces and text): the single-threaded `image` version costs
/// ~130 ms on a 12 MP photo, and `thumb_from`/`renditions` must stay
/// byte-identical, so they keep [`fit`].
fn fit_parallel(image: DynamicImage, edge: u32) -> DynamicImage {
    if image.width().max(image.height()) <= edge {
        return image;
    }
    let rgb = image.to_rgb8();
    let scale = edge as f32 / rgb.width().max(rgb.height()) as f32;
    let (w, h) = (
        ((rgb.width() as f32 * scale).round() as u32).max(1),
        ((rgb.height() as f32 * scale).round() as u32).max(1),
    );
    let mid = resample_vertical_u8(rgb.as_raw(), rgb.width(), rgb.height(), h);
    let out = resample_horizontal_f32(&mid, rgb.width(), h, w);
    DynamicImage::ImageRgb8(image::ImageBuffer::from_raw(w, h, out).unwrap())
}

/// A decoded picture brought down to at most `max_edge` px on its long side (never up), then
/// turned upright.
pub fn upright(image: DynamicImage, exif_orientation: u16, max_edge: u32) -> DynamicImage {
    orient(fit_parallel(image, max_edge), exif_orientation)
}

/// A `size` × `size` JPEG around a face in a decoded picture that is not yet upright. `rect` is
/// the face box (left, top, right, bottom) as fractions of the upright picture; the square has
/// room around the face, as the people screens show it, and stays inside the picture.
pub fn face_crop(
    image: DynamicImage,
    exif_orientation: u16,
    rect: [f32; 4],
    size: u32,
) -> Result<Rendition, AnalyzeError> {
    let image = upright(image, exif_orientation, INDEX_LONG_EDGE);
    let (w, h) = (image.width() as f32, image.height() as f32);
    let [x1, y1, x2, y2] = rect.map(|v| v.clamp(0.0, 1.0));
    let side = ((x2 - x1) * w).max((y2 - y1) * h) * 1.5;
    let side = side.clamp(1.0, w.min(h));
    let left = (((x1 + x2) / 2.0) * w - side / 2.0).clamp(0.0, w - side);
    let top = (((y1 + y2) / 2.0) * h - side / 2.0).clamp(0.0, h - side);
    let square = image.crop_imm(left as u32, top as u32, side as u32, side as u32);
    encode_jpeg(&square.resize_exact(size, size, FilterType::Triangle), 85)
}

/// The thumbnail and the preview (AVIF, long edge at most [`PREVIEW_LONG_EDGE`], never upscaled)
/// of a decoded picture that is not yet upright, and its upright size. The work is done on the
/// smallest picture that serves: the preview is cut from the full image and turned upright, the
/// thumbnail is cut from the preview. (For a 12 MP photo, cutting the thumbnail from the full
/// image cost 21 ms against 6, and turning it upright 12 ms against 4.)
pub fn renditions(
    image: DynamicImage,
    exif_orientation: u16,
) -> Result<(Rendition, Rendition, (u32, u32)), AnalyzeError> {
    let (w, h) = (image.width(), image.height());
    // Orientations 5 to 8 turn the picture a quarter.
    let upright = if (5..=8).contains(&exif_orientation) {
        (h, w)
    } else {
        (w, h)
    };
    let small = orient(fit(image, PREVIEW_LONG_EDGE), exif_orientation);
    Ok((thumbnail(&small)?, encode_avif(&small)?, upright))
}

/// The preview of a decoded picture that is not yet upright, as `mime` says it was made: AVIF
/// as [`renditions`] makes it now, or the JPEG (2048 px, quality 85) of photos imported before.
pub fn preview_as(
    image: DynamicImage,
    exif_orientation: u16,
    mime: &str,
) -> Result<Rendition, AnalyzeError> {
    match mime {
        "image/avif" => encode_avif(&orient(fit(image, PREVIEW_LONG_EDGE), exif_orientation)),
        "image/jpeg" => encode_jpeg(
            &orient(fit(image, JPEG_PREVIEW_LONG_EDGE), exif_orientation),
            JPEG_PREVIEW_QUALITY,
        ),
        other => Err(AnalyzeError::Unsupported(format!(
            "no preview recipe for {other}"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{Rgb, RgbImage};

    #[test]
    fn face_crop_is_a_square_around_the_face_in_the_upright_picture() {
        // 400 × 200, stored on its side (EXIF 6: turn a quarter clockwise to be upright, 200 × 400).
        // The red face is at the top left of the upright picture.
        let mut stored = RgbImage::from_pixel(400, 200, Rgb([0, 0, 255]));
        for x in 0..80 {
            for y in 120..200 {
                stored.put_pixel(x, y, Rgb([255, 0, 0]));
            }
        }
        let crop = face_crop(DynamicImage::ImageRgb8(stored), 6, [0.0, 0.0, 0.4, 0.2], 64).unwrap();
        assert_eq!((crop.width, crop.height), (64, 64));
        let img = image::load_from_memory(&crop.bytes).unwrap().to_rgb8();
        let top_left = img.get_pixel(8, 8);
        assert!(top_left[0] > 200 && top_left[2] < 60, "{top_left:?}");
    }

    #[test]
    fn parallel_fit_matches_image_crate_triangle() {
        let (w, h) = (1200u32, 900u32);
        let data: Vec<u8> = (0..w * h * 3)
            .map(|i| ((i * 37 + (i / 3) * 11) % 256) as u8)
            .collect();
        let img = DynamicImage::ImageRgb8(image::ImageBuffer::from_raw(w, h, data).unwrap());
        let reference = fit(img.clone(), 200);
        let ours = fit_parallel(img, 200);
        assert_eq!((ours.width(), ours.height()), (reference.width(), reference.height()));
        let max_diff = reference
            .to_rgb8()
            .as_raw()
            .iter()
            .zip(ours.to_rgb8().as_raw())
            .map(|(a, b)| (*a as i16 - *b as i16).unsigned_abs())
            .max()
            .unwrap();
        assert!(max_diff <= 2, "max channel diff {max_diff}");
    }
}
