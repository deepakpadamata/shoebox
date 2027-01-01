//! Deterministic pre-created keeper library: fixed root key, device certs
//! and a 20-photo library, so every two-device test starts from known state.
//! Same seed => byte-identical output (no wall clock, sorted keys).
//! J2/J3/J4/J8/J10/J15/J17/J20 all start here.

use crate::corpus::{plan_with, Preset};
use serde::Serialize;
use std::fs;
use std::io;
use std::path::PathBuf;

pub struct Summary { pub photos: usize, pub build_id: String }

#[derive(Serialize)]
struct Fixture {
    format_version: u32,
    build_id: String,
    seed: u64,
    root_key: String,
    library: String,
    devices: Vec<Device>,
    photos: Vec<Photo>,
}
#[derive(Serialize)]
struct Device { id: String, role: &'static str, name: &'static str, revoked: bool }
#[derive(Serialize)]
struct Photo { path: String, blake3: String, taken_at: i64, duplicate_of: Option<String> }

pub fn generate(out: &PathBuf, seed: u64) -> io::Result<Summary> {
    // Fixed epoch + fixed keys: determinism is the point.
    let build_id = format!("fixture-{seed:x}");
    let root_key = format!("{:064x}", seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
    let specs = plan_with(20, seed, 5, false);
    let photos: Vec<Photo> = specs.iter().enumerate().map(|(i, s)| {
        let mut key = b"shoebox-fixture".to_vec();
        key.extend(s.content_seed.to_le_bytes());
        Photo {
            path: format!("photos/IMG_{:06}.jpg", i),
            blake3: blake3::hash(&key).to_hex().to_string(),
            taken_at: s.exif.taken_at_secs,
            duplicate_of: s.duplicate_of.map(|d| format!("photos/IMG_{:06}.jpg", d)),
        }
    }).collect();
    let fixture = Fixture {
        format_version: 1,
        build_id: build_id.clone(),
        seed,
        root_key,
        library: "fixture-library".into(),
        devices: vec![
            Device { id: "keeper".into(), role: "keeper", name: "Mock keeper", revoked: false },
            Device { id: "phone".into(), role: "companion", name: "Mock phone", revoked: false },
            Device { id: "laptop".into(), role: "viewer", name: "Mock laptop", revoked: false },
        ],
        photos,
    };
    fs::create_dir_all(out)?;
    let mut text = serde_json::to_string_pretty(&fixture).unwrap();
    text.push('\n');
    fs::write(out.join("keeper-fixture.json"), text)?;
    Ok(Summary { photos: 20, build_id })
}
