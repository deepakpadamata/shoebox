//! Generated faces: 10 identities x 20 photos each, labelled by identity.
//! Tests face grouping/merge against a known truth, not a real dataset's
//! quirks. Rendered with `jpeg::render_face_jpeg`.

use crate::jpeg::render_face_jpeg;
use serde::Serialize;
use std::fs;
use std::io;
use std::path::PathBuf;

pub struct Summary { pub faces: usize, pub identities: usize }

#[derive(Serialize)]
struct Row { path: String, person: String, bbox: [u32; 4], blake3: String }

pub fn generate(out: &PathBuf, seed: u64) -> io::Result<Summary> {
    fs::create_dir_all(out)?;
    let mut rows = Vec::new();
    for identity in 0..10u32 {
        for n in 0..20u32 {
            let content_seed = seed ^ ((identity as u64) << 40) ^ (n as u64);
            let bytes = render_face_jpeg(128, 128, content_seed, identity);
            let path = format!("person-{identity:02}/IMG_{identity:02}_{n:02}.jpg",);
            fs::create_dir_all(out.join(format!("person-{identity:02}")))?;
            fs::write(out.join(&path), &bytes)?;
            rows.push(Row {
                path,
                person: format!("person-{identity:02}"),
                bbox: [32, 32, 96, 96],
                blake3: blake3::hash(&bytes).to_hex().to_string(),
            });
        }
    }
    let mut text = String::new();
    for r in &rows { text.push_str(&serde_json::to_string(r).unwrap()); text.push('\n'); }
    fs::write(out.join("manifest.jsonl"), text)?;
    Ok(Summary { faces: rows.len(), identities: 10 })
}
