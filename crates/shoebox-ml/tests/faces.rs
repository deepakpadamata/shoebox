//! Face detection + embedding, isolated from the keeper: needs only the two
//! face model files (`cargo xtask models`, or `models/build`); without them
//! the tests say so and pass. Run: `cargo test -p shoebox-ml --test faces`.

use shoebox_ml::files::{locate, search_dirs};
use shoebox_ml::{AuraFace, YuNet};
use shoebox_search::encoder::Rgb;
use shoebox_search::faces::{FaceDetector, FaceEmbedder};
use shoebox_search::models::{FACE_DETECT, FACE_EMBED};

fn models() -> Option<(YuNet, AuraFace)> {
    let dirs = search_dirs(&[]);
    let (Some(d), Some(e)) = (locate(&FACE_DETECT, &dirs), locate(&FACE_EMBED, &dirs)) else {
        eprintln!("the face model files are not installed: skipped");
        return None;
    };
    Some((YuNet::load(&d).expect("yunet loads"), AuraFace::load(&e).expect("auraface loads")))
}

fn fixture(name: &str) -> Rgb {
    let img = image::open(format!("{}/../../fixtures/faces/{name}", env!("CARGO_MANIFEST_DIR")))
        .expect("face fixture exists")
        .to_rgb8();
    Rgb { width: img.width(), height: img.height(), data: img.into_raw() }
}

fn embed_first(det: &YuNet, emb: &AuraFace, rgb: &Rgb) -> Vec<f32> {
    let found = det.detect(rgb).expect("detect runs");
    assert!(!found.is_empty(), "a face is found in the fixture");
    emb.embed(rgb, &found[0].landmarks).expect("embed runs")
}

#[test]
fn different_people_are_not_the_same_face() {
    let Some((det, emb)) = models() else { return };
    let a = embed_first(&det, &emb, &fixture("face-a.jpg"));
    let b = embed_first(&det, &emb, &fixture("face-b.jpg"));
    let cos = |x: &[f32], y: &[f32]| -> f32 { x.iter().zip(y).map(|(a, b)| a * b).sum() };
    // With 0-255 input the two people scored 0.94; with 0-1 input ~0.09.
    assert!(cos(&a, &b) < 0.3, "different people: cos {}", cos(&a, &b));
    let again = embed_first(&det, &emb, &fixture("face-a.jpg"));
    assert!(cos(&a, &again) > 0.99, "same photo: cos {}", cos(&a, &again));
}
