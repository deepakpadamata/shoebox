//! Grouping evaluation on a labelled face dataset: one folder per person,
//! e.g. LFW (`lfw/<Person>/<Person>_0001.jpg`). Runs the real YuNet + AuraFace
//! pipeline, then `shoebox_search::people::group` / `resolve`, and reports
//! detection rate, pairwise precision/recall, group purity, cosine calibration,
//! and naming accuracy when the first two faces of each person are labelled.
//!
//! `cargo run --release -p shoebox-ml --example face-eval -- <dataset_dir> [limit] [max_per_person]`
//! Models are located with `shoebox_ml::files::locate` (see `cargo xtask models`).

use shoebox_core::hlc::Hlc;
use shoebox_core::ids::{Blake3Hash, EndpointId};
use shoebox_core::merge::{Lww, OrSet};
use shoebox_core::model::{FaceLabel, Person, PersonId};
use shoebox_ml::files::{locate, search_dirs};
use shoebox_ml::{AuraFace, YuNet};
use shoebox_search::encoder::Rgb;
use shoebox_search::faces::{FaceDetector, FaceEmbedder, FaceKey};
use shoebox_search::models::{FACE_DETECT, FACE_EMBED};
use shoebox_search::people::{group, resolve, FaceIn, Who};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

fn hlc() -> Hlc {
    Hlc {
        physical_ms: 1,
        counter: 0,
        device: EndpointId([1; 32]),
    }
}

fn person_id(n: usize) -> PersonId {
    let mut b = [0u8; 16];
    b[0] = (n & 0xff) as u8;
    b[1] = ((n >> 8) & 0xff) as u8;
    PersonId(b)
}

fn person(n: usize, name: &str) -> Person {
    Person {
        id: person_id(n),
        name: Lww::new(name.into(), hlc()),
        hidden: Lww::new(false, hlc()),
        merged_into: Lww::new(None, hlc()),
    }
}

fn label(photo: shoebox_core::model::PhotoId, key: FaceKey, n: usize) -> FaceLabel {
    FaceLabel {
        photo,
        face: key.0,
        is: Lww::new(Some(person_id(n)), hlc()),
        is_not: OrSet::new(),
    }
}

fn pct(sorted: &[f32], p: f32) -> f32 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[((p * (sorted.len() - 1) as f32).round() as usize).min(sorted.len() - 1)]
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = PathBuf::from(&args[0]);
    let limit: usize = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(1000);
    let max_per: usize = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(10);
    let out_dir: Option<PathBuf> = args
        .windows(2)
        .find(|w| w[0] == "--out")
        .map(|w| PathBuf::from(&w[1]));
    let dirs = search_dirs(&[]);
    let (Some(d), Some(e)) = (locate(&FACE_DETECT, &dirs), locate(&FACE_EMBED, &dirs)) else {
        anyhow::bail!("face model files not installed (cargo xtask models)");
    };
    let det = YuNet::load(&d)?;
    let emb = AuraFace::load(&e)?;

    let mut people_dirs: Vec<PathBuf> = std::fs::read_dir(&root)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_dir())
        .collect();
    people_dirs.sort();
    let mut faces: Vec<FaceIn> = vec![];
    let mut truth: Vec<String> = vec![]; // identity per face, parallel to `faces`
    let mut sources: Vec<PathBuf> = vec![]; // source image per face
    let mut tried = 0usize;
    for dir in &people_dirs {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| matches!(p.extension().and_then(|x| x.to_str()), Some("jpg" | "jpeg" | "png")))
            .collect();
        files.sort();
        for path in files.iter().take(max_per) {
            if faces.len() >= limit {
                break;
            }
            tried += 1;
            let img = match image::open(path) {
                Ok(i) => i.to_rgb8(),
                Err(_) => continue,
            };
            let (w, h) = (img.width() as f32, img.height() as f32);
            let rgb = Rgb {
                width: img.width(),
                height: img.height(),
                data: img.into_raw(),
            };
            let found = det.detect(&rgb).map_err(|e| anyhow::anyhow!("{e}"))?;
            if found.is_empty() {
                continue;
            }
            let f = found.iter().max_by(|a, b| a.score.total_cmp(&b.score)).unwrap();
            let v = emb.embed(&rgb, &f.landmarks).map_err(|e| anyhow::anyhow!("{e}"))?;
            let rect = [
                f.bbox[0] / w,
                f.bbox[1] / h,
                f.bbox[2] / w,
                f.bbox[3] / h,
            ];
            faces.push(FaceIn {
                photo: Blake3Hash::of_bytes(path.to_string_lossy().as_bytes()),
                rect,
                quality: (f.score.clamp(0.0, 1.0) * 255.0).round() as u8,
                embedding: v,
            });
            truth.push(dir.file_name().unwrap().to_string_lossy().into_owned());
            sources.push(path.clone());
        }
        if faces.len() >= limit {
            break;
        }
    }
    println!(
        "dataset: {} images tried, {} faces detected ({:.1}%), {} identities",
        tried,
        faces.len(),
        100.0 * faces.len() as f32 / tried.max(1) as f32,
        truth.iter().collect::<BTreeSet<_>>().len()
    );

    // Cosine calibration: same-person vs different-person pairs.
    let mut same: Vec<f32> = vec![];
    let mut diff: Vec<f32> = vec![];
    for i in 0..faces.len() {
        for j in (i + 1)..faces.len() {
            let c: f32 = faces[i]
                .embedding
                .iter()
                .zip(&faces[j].embedding)
                .map(|(a, b)| a * b)
                .sum();
            if truth[i] == truth[j] {
                same.push(c);
            } else {
                diff.push(c);
            }
        }
    }
    same.sort_by(|a, b| a.total_cmp(b));
    diff.sort_by(|a, b| a.total_cmp(b));
    println!(
        "cosine same-person n={} p10={:.3} p50={:.3} p90={:.3} | different n={} p50={:.3} p90={:.3} p99={:.3}",
        same.len(),
        pct(&same, 0.1),
        pct(&same, 0.5),
        pct(&same, 0.9),
        diff.len(),
        pct(&diff, 0.5),
        pct(&diff, 0.9),
        pct(&diff, 0.99)
    );
    for t in [0.3f32, 0.4, 0.45, 0.5, 0.55, 0.6, 0.65, 0.7] {
        let tp = same.iter().filter(|c| **c >= t).count();
        let fp = diff.iter().filter(|c| **c >= t).count();
        let prec = tp as f32 / (tp + fp).max(1) as f32;
        let rec = tp as f32 / same.len().max(1) as f32;
        println!("  threshold {t:.2}: pairwise precision {prec:.3} recall {rec:.3}");
    }

    // Grouping with no labels (the cold-start case).
    let snap = group(&faces, &[], &BTreeMap::new(), None);
    let mut by_group: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (i, f) in faces.iter().enumerate() {
        if let Some(g) = snap.group_of(&f.photo, f.rect) {
            by_group.entry(g).or_default().push(i);
        }
    }
    let mut tp = 0usize;
    let mut fp = 0usize;
    let mut fn_ = 0usize;
    for idx in by_group.values() {
        for a in 0..idx.len() {
            for b in (a + 1)..idx.len() {
                if truth[idx[a]] == truth[idx[b]] {
                    tp += 1;
                } else {
                    fp += 1;
                }
            }
        }
    }
    fn_ = same.len() - tp;
    let largest = by_group.values().map(|v| v.len()).max().unwrap_or(0);
    let singletons = by_group.values().filter(|v| v.len() == 1).count();
    let impure = by_group
        .values()
        .filter(|v| v.iter().map(|&i| &truth[i]).collect::<BTreeSet<_>>().len() > 1)
        .count();
    println!(
        "grouping (no labels): {} groups, largest {}, singletons {}, impure groups {}",
        by_group.len(),
        largest,
        singletons,
        impure
    );
    println!(
        "grouping pairwise: precision {:.3} recall {:.3} (tp={tp} fp={fp} fn={fn_})",
        tp as f32 / (tp + fp).max(1) as f32,
        tp as f32 / (tp + fn_).max(1) as f32
    );

    // Naming: label the first two faces of each identity with >= 3 faces.
    let mut ids: BTreeMap<String, usize> = BTreeMap::new();
    let mut persons: BTreeMap<PersonId, Person> = BTreeMap::new();
    let mut labels: Vec<FaceLabel> = vec![];
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (i, f) in faces.iter().enumerate() {
        let n = seen.entry(truth[i].clone()).or_default();
        if *n < 2 {
            let id = if let Some(id) = ids.get(&truth[i]) {
                *id
            } else {
                let id = ids.len() + 1;
                ids.insert(truth[i].clone(), id);
                persons.insert(person_id(id), person(id, &truth[i]));
                id
            };
            labels.push(label(f.photo, f.key(), id));
            *n += 1;
        }
    }
    let snap2 = group(&faces, &labels, &persons, None);
    let who = resolve(&faces, &labels, &persons, Some(&snap2));
    let (mut correct, mut wrong, mut unnamed) = (0usize, 0usize, 0usize);
    for (i, w) in who.iter().enumerate() {
        match w {
            Who::Person(p) => {
                if persons.get(p).is_some_and(|x| x.name.value == truth[i]) {
                    correct += 1;
                } else {
                    wrong += 1;
                }
            }
            _ => unnamed += 1,
        }
    }
    println!(
        "naming (2 labelled faces/person): correct {correct} wrong {wrong} unnamed {unnamed} — named precision {:.3}",
        correct as f32 / (correct + wrong).max(1) as f32
    );
    let mut shown = 0;
    for (i, w) in who.iter().enumerate() {
        if let Who::Person(p) = w {
            if persons.get(p).is_none_or(|x| x.name.value != truth[i]) && shown < 10 {
                println!(
                    "  WRONG truth={} resolved={:?} labelled={} group={:?}",
                    truth[i],
                    persons.get(p).map(|x| x.name.value.clone()),
                    labels.iter().any(|l| l.photo == faces[i].photo),
                    snap2.group_of(&faces[i].photo, faces[i].rect)
                );
                shown += 1;
            }
        }
    }
    if let Some(out) = &out_dir {
        write_visual(out, &faces, &truth, &sources, &by_group, &who, &persons, correct, wrong, unnamed)?;
        println!("visual report: {}", out.join("report.html").display());
    }
    Ok(())
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn thumbs(idxs: &[usize], truth: &[String]) -> String {
    idxs.iter()
        .map(|&i| format!(
            "<figure><img src=\"img/{i}.jpg\" alt=\"{t}\" loading=\"lazy\"><figcaption>{t}</figcaption></figure>",
            t = esc(&truth[i])
        ))
        .collect()
}

fn write_visual(
    out: &Path,
    faces: &[FaceIn],
    truth: &[String],
    sources: &[PathBuf],
    by_group: &BTreeMap<u32, Vec<usize>>,
    who: &[Who],
    persons: &BTreeMap<PersonId, Person>,
    correct: usize,
    wrong: usize,
    unnamed: usize,
) -> anyhow::Result<()> {
    let img_dir = out.join("img");
    std::fs::create_dir_all(&img_dir)?;
    for (i, src) in sources.iter().enumerate() {
        let _ = std::fs::copy(src, img_dir.join(format!("{i}.jpg")));
    }
    let mut groups: Vec<(&u32, &Vec<usize>)> = by_group.iter().collect();
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
    let mut html = String::from(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Shoebox grouping — visual report</title><style>\
         :root{color-scheme:light dark} body{font-family:system-ui,sans-serif;max-width:1000px;margin:0 auto;padding:24px 16px 64px;line-height:1.5} \
         h1{font-size:1.6rem} h2{margin-top:36px;border-bottom:1px solid #8883;padding-bottom:6px} \
         .grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(96px,1fr));gap:12px} \
         figure{margin:0;text-align:center} figure img{width:84px;height:84px;object-fit:cover;border-radius:50%;display:block;margin:0 auto} \
         figcaption{font-size:.78rem;color:#888;margin-top:4px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap} \
         .impure{border:2px solid #dc2626;border-radius:12px;padding:12px} .impure h3{color:#dc2626;margin:0 0 8px} \
         .muted{color:#888} .card{border:1px solid #8883;border-radius:12px;padding:12px} \
         </style></head><body><h1>Face grouping — visual report</h1>\
         <p class=\"muted\">LFW (funneled), first 10 per person. Circular crops as in the Shoebox People page; caption under each face is the ground-truth identity. Red boxes are impure groups (more than one true person).</p>",
    );
    html.push_str(&format!(
        "<h2>Input sample (first 40 faces, in dataset order)</h2><div class=\"grid\">{}</div>",
        thumbs(&(0..faces.len().min(40)).collect::<Vec<_>>(), truth)
    ));
    html.push_str("<h2>Grouped by Shoebox — no labels (largest groups first)</h2>");
    for (g, idxs) in groups.iter().take(20) {
        let pure = idxs.iter().map(|&i| &truth[i]).collect::<BTreeSet<_>>().len() == 1;
        html.push_str(&format!(
            "<div class=\"card{} \"><h3>Group {g} — {} faces {}</h3><div class=\"grid\">{}</div></div>",
            if pure { "" } else { " impure" },
            idxs.len(),
            if pure { "" } else { "⚠ impure" },
            thumbs(idxs, truth)
        ));
    }
    html.push_str("<h2>Singletons (sample of 24 — faces Shoebox left alone)</h2><div class=\"grid\">");
    let singletons: Vec<usize> = groups
        .iter()
        .filter(|(_, v)| v.len() == 1)
        .take(24)
        .flat_map(|(_, v)| v.iter().copied())
        .collect();
    html.push_str(&thumbs(&singletons, truth));
    html.push_str("</div>");
    // Named people from the 2-label simulation.
    let mut named: BTreeMap<PersonId, Vec<usize>> = BTreeMap::new();
    for (i, w) in who.iter().enumerate() {
        if let Who::Person(p) = w {
            named.entry(*p).or_default().push(i);
        }
    }
    let mut named: Vec<_> = named.into_iter().collect();
    named.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
    html.push_str(&format!(
        "<h2>Named people (2 labelled faces per person) — {correct} correct, {wrong} wrong, {unnamed} unnamed</h2>"
    ));
    for (p, idxs) in named.iter().take(12) {
        let name = persons.get(p).map(|x| x.name.value.clone()).unwrap_or_default();
        let ok = idxs.iter().all(|&i| truth[i] == name);
        html.push_str(&format!(
            "<div class=\"card{} \"><h3>{} — {} faces {}</h3><div class=\"grid\">{}</div></div>",
            if ok { "" } else { " impure" },
            esc(&name),
            idxs.len(),
            if ok { "" } else { "⚠ wrong name" },
            thumbs(idxs, truth)
        ));
    }
    html.push_str("</body></html>");
    std::fs::write(out.join("report.html"), html)?;
    Ok(())
}
