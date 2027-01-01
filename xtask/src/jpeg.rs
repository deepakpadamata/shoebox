//! Tiny synthetic JPEGs with embedded EXIF.

use crate::exifgen::{build_exif_tiff, ExifSpec};
use jpeg_encoder::{ColorType, Encoder};

/// A small JPEG whose pixels depend on `content_seed` (so different seeds → different bytes).
pub fn render_jpeg(spec: &ExifSpec, content_seed: u64) -> Vec<u8> {
    let mut app1 = b"Exif\0\0".to_vec();
    app1.extend(build_exif_tiff(spec));
    encode(spec.width, spec.height, content_seed, Some(app1))
}

/// A small JPEG with no EXIF at all (a saved or messaging-app image).
pub fn render_plain_jpeg(width: u32, height: u32, content_seed: u64) -> Vec<u8> {
    encode(width, height, content_seed, None)
}

fn encode(width: u32, height: u32, content_seed: u64, app1: Option<Vec<u8>>) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let s = content_seed.to_le_bytes();
    let (r0, g0, b0) = (s[0], s[1], s[2]);
    let block = 4 + (s[3] % 8) as usize;
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let checker = (((x / block) + (y / block)) % 2) as u8 * 40;
            rgb.push(r0.wrapping_add((x * 3) as u8).wrapping_add(checker));
            rgb.push(g0.wrapping_add((y * 2) as u8));
            rgb.push(
                b0.wrapping_add(((x + y) / 2) as u8)
                    .wrapping_add(s[4] & 0x1F),
            );
        }
    }
    let mut out = Vec::new();
    let mut enc = Encoder::new(&mut out, 80);
    if let Some(app1) = app1 {
        enc.add_app_segment(1, app1)
            .expect("EXIF fits in an APP1 segment");
    }
    enc.encode(&rgb, w as u16, h as u16, ColorType::Rgb)
        .expect("encode in-memory JPEG");
    out
}

/// A face-like JPEG: skin ellipse + two eyes on a background, seeded so the
/// same identity looks similar and different identities differ. For the
/// generated-faces dataset (docs/notes/testing-framework.md).
pub fn render_face_jpeg(width: u32, height: u32, content_seed: u64, identity: u32) -> Vec<u8> {
    let (w, h) = (width as usize, height as usize);
    let skin = [(220u8, 180u8, 140u8), (180, 130, 100), (240, 200, 170), (160, 110, 80)][(identity % 4) as usize];
    let mut rgb = Vec::with_capacity(w * h * 3);
    for y in 0..h {
        for x in 0..w {
            let cx = x as f64 / w as f64 - 0.5;
            let cy = y as f64 / h as f64 - 0.5;
            let in_face = (cx * cx) / 0.16 + (cy * cy) / 0.25 < 1.0;
            let eye = ((cx.abs() - 0.18).abs() < 0.03 && cy.abs() < 0.03) || (cx.abs() < 0.03 && (cy + 0.12).abs() < 0.03);
            let (r, g, b) = if eye { (20, 20, 20) } else if in_face { skin } else { (100 + (content_seed as u8 & 0x1F), 100, 100) };
            rgb.extend_from_slice(&[r, g, b]);
        }
    }
    let mut out = Vec::new();
    let mut enc = Encoder::new(&mut out, 80);
    enc.encode(&rgb, w as u16, h as u16, ColorType::Rgb).expect("encode face JPEG");
    out
}
