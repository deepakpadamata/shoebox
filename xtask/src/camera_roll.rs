//! Camera-roll seed: the same deterministic corpus, laid out as a phone's
//! roll so `scripts/seed-ios.sh` / `scripts/seed-android.sh` can push it.
//! J5's folder-choice and scan tests start from here, not from a real roll.

use crate::corpus::plan_with;
use crate::jpeg::render_jpeg;
use serde::Serialize;
use std::fs;
use std::io;
use std::path::PathBuf;

pub struct Summary { pub photos: usize }

#[derive(Serialize)]
struct Row { path: String, taken_at: i64, blake3: String }

pub fn generate(out: &PathBuf, seed: u64) -> io::Result<Summary> {
    let specs = plan_with(50, seed, 5, true);
    fs::create_dir_all(out.join("DCIM"))?;
    let mut rows = Vec::new();
    for (i, spec) in specs.iter().enumerate() {
        let path = format!("DCIM/IMG_{:06}.jpg", i);
        let bytes = render_jpeg(&spec.exif, spec.content_seed);
        fs::write(out.join(&path), &bytes)?;
        rows.push(Row { path, taken_at: spec.exif.taken_at_secs, blake3: blake3::hash(&bytes).to_hex().to_string() });
    }
    let mut text = String::new();
    for r in &rows { text.push_str(&serde_json::to_string(r).unwrap()); text.push('\n'); }
    fs::write(out.join("manifest.jsonl"), text)?;
    Ok(Summary { photos: rows.len() })
}
