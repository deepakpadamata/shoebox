//! Gallagher Collection evaluation: real group photos, all detections per photo.
//! Internal use only — the dataset is non-commercial research-only and must not
//! be redistributed. `cargo run --release -p shoebox-ml --example gallagher-eval
//! -- <images_dir> <gt_file> [--out <dir>]`
//!
//! Ground truth gives eye coordinates per face; detections are matched to a GT
//! face by eye-midpoint distance (<60 px). Reports detection recall/precision,
//! grouping pairwise precision/recall on matched faces, and naming accuracy
//! when the first two faces of each identity are labelled.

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

struct GtFace {
    file: String,
    lx: f32,
    ly: f32,
    rx: f32,
    ry: f32,
    identity: String,
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let images_dir = PathBuf::from(&args[0]);
    let gt_file = &args[1];
    let out_dir: Option<PathBuf> = args
        .windows(2)
        .find(|w| w[0] == "--out")
        .map(|w| PathBuf::from(&w[1]));
    let mut gt: Vec<GtFace> = vec![];
    for line in std::fs::read_to_string(gt_file)?.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != 6 {
            continue;
        }
        gt.push(GtFace {
            file: f[0].to_string(),
            lx: f[1].parse().unwrap_or(0.0),
            ly: f[2].parse().unwrap_or(0.0),
            rx: f[3].parse().unwrap_or(0.0),
            ry: f[4].parse().unwrap_or(0.0),
            identity: f[5].to_string(),
        });
    }
    let by_file: BTreeMap<&str, Vec<usize>> = {
        let mut m: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
        for (i, g) in gt.iter().enumerate() {
            m.entry(&g.file).or_default().push(i);
        }
        m
    };
    let dirs = search_dirs(&[]);
    let (Some(d), Some(e)) = (locate(&FACE_DETECT, &dirs), locate(&FACE_EMBED, &dirs)) else {
        anyhow::bail!("face model files not installed");
    };
    let det = YuNet::load(&d)?;
    let emb = AuraFace::load(&e)?;

    let mut files: Vec<PathBuf> = std::fs::read_dir(&images_dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .collect();
    files.sort();
    let mut faces: Vec<FaceIn> = vec![];
    let mut truth: Vec<String> = vec![]; // identity, or "unmatched"
    let mut crops: Vec<(PathBuf, [f32; 4])> = vec![]; // source + bbox px, for the visual report
    let (mut gt_total, mut gt_matched, mut det_total, mut det_matched) = (0usize, 0usize, 0usize, 0usize);
    for path in &files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let gt_idxs = by_file.get(name.as_str()).cloned().unwrap_or_default();
        gt_total += gt_idxs.len();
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
        let mut kept = vec![];
        for f in found {
            if (f.bbox[2] - f.bbox[0]).min(f.bbox[3] - f.bbox[1]) < 40.0 {
                continue;
            }
            kept.push(f);
        }
        det_total += kept.len();
        // Greedy one-to-one match by eye-midpoint distance.
        let mut pairs: Vec<(f32, usize, usize)> = vec![];
        for (di, f) in kept.iter().enumerate() {
            let mx = (f.landmarks[0][0] + f.landmarks[1][0]) / 2.0;
            let my = (f.landmarks[0][1] + f.landmarks[1][1]) / 2.0;
            for (gi, &g) in gt_idxs.iter().enumerate() {
                let gx = (gt[g].lx + gt[g].rx) / 2.0;
                let gy = (gt[g].ly + gt[g].ry) / 2.0;
                let dist = ((mx - gx).powi(2) + (my - gy).powi(2)).sqrt();
                if dist < 60.0 {
                    pairs.push((dist, di, gi));
                }
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut used_d: BTreeSet<usize> = BTreeSet::new();
        let mut used_g: BTreeSet<usize> = BTreeSet::new();
        let mut matched: BTreeMap<usize, usize> = BTreeMap::new(); // det -> gt index
        for (_, di, gi) in pairs {
            if used_d.insert(di) && used_g.insert(gi) {
                matched.insert(di, gi);
            }
        }
        gt_matched += used_g.len();
        det_matched += matched.len();
        for (di, f) in kept.iter().enumerate() {
            let v = emb.embed(&rgb, &f.landmarks).map_err(|e| anyhow::anyhow!("{e}"))?;
            faces.push(FaceIn {
                photo: Blake3Hash::of_bytes(name.as_bytes()),
                rect: [f.bbox[0] / w, f.bbox[1] / h, f.bbox[2] / w, f.bbox[3] / h],
                quality: (f.score.clamp(0.0, 1.0) * 255.0).round() as u8,
                embedding: v,
            });
            truth.push(
                matched
                    .get(&di)
                    .map(|&gi| gt[gt_idxs[gi]].identity.clone())
                    .unwrap_or_else(|| "unmatched".into()),
            );
            crops.push((path.clone(), f.bbox));
        }
    }
    println!(
        "detection: {det_matched}/{det_total} detections matched a GT face, {gt_matched}/{gt_total} GT faces found ({:.1}% recall, {:.1}% precision)",
        100.0 * gt_matched as f32 / gt_total.max(1) as f32,
        100.0 * det_matched as f32 / det_total.max(1) as f32
    );
    // Grouping on matched faces only.
    let matched_idx: Vec<usize> = (0..faces.len()).filter(|&i| truth[i] != "unmatched").collect();
    let mfaces: Vec<FaceIn> = matched_idx.iter().map(|&i| faces[i].clone()).collect();
    let mtruth: Vec<String> = matched_idx.iter().map(|&i| truth[i].clone()).collect();
    let snap = group(&mfaces, &[], &BTreeMap::new(), None);
    let mut by_group: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
    for (i, f) in mfaces.iter().enumerate() {
        if let Some(g) = snap.group_of(&f.photo, f.rect) {
            by_group.entry(g).or_default().push(i);
        }
    }
    let (mut tp, mut fp, mut fn_) = (0usize, 0usize, 0usize);
    let mut same_pairs = 0usize;
    for i in 0..mfaces.len() {
        for j in (i + 1)..mfaces.len() {
            if mtruth[i] == mtruth[j] {
                same_pairs += 1;
            }
        }
    }
    for idx in by_group.values() {
        for a in 0..idx.len() {
            for b in (a + 1)..idx.len() {
                if mtruth[idx[a]] == mtruth[idx[b]] {
                    tp += 1;
                } else {
                    fp += 1;
                }
            }
        }
    }
    fn_ = same_pairs - tp;
    println!(
        "grouping (matched faces): {} groups, largest {}, precision {:.3} recall {:.3} (tp={tp} fp={fp} fn={fn_})",
        by_group.len(),
        by_group.values().map(|v| v.len()).max().unwrap_or(0),
        tp as f32 / (tp + fp).max(1) as f32,
        tp as f32 / (tp + fn_).max(1) as f32
    );
    // Per-identity split: how many groups each true person ended up in.
    {
        let mut by_id: BTreeMap<String, BTreeMap<u32, usize>> = BTreeMap::new();
        for (g, idxs) in &by_group {
            for &i in idxs {
                *by_id.entry(mtruth[i].clone()).or_default().entry(*g).or_default() += 1;
            }
        }
        let mut split = 0usize;
        for (id, gs) in &by_id {
            let total: usize = gs.values().sum();
            let mut sizes: Vec<usize> = gs.values().copied().collect();
            sizes.sort_unstable_by(|a, b| b.cmp(a));
            if gs.len() > 1 {
                split += 1;
            }
            println!("  identity {id}: {total} faces in {} groups, sizes {:?}", gs.len(), sizes);
        }
        println!("split identities: {split}/{} (more than one group)", by_id.len());
    }
    // Naming: first two matched faces per identity.
    let mut ids: BTreeMap<String, usize> = BTreeMap::new();
    let mut persons: BTreeMap<PersonId, Person> = BTreeMap::new();
    let mut labels: Vec<FaceLabel> = vec![];
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (i, f) in mfaces.iter().enumerate() {
        let n = seen.entry(mtruth[i].clone()).or_default();
        if *n < 2 {
            let id = if let Some(id) = ids.get(&mtruth[i]) {
                *id
            } else {
                let id = ids.len() + 1;
                ids.insert(mtruth[i].clone(), id);
                persons.insert(person_id(id), person(id, &mtruth[i]));
                id
            };
            labels.push(label(f.photo, f.key(), id));
            *n += 1;
        }
    }
    let snap2 = group(&mfaces, &labels, &persons, None);
    let who = resolve(&mfaces, &labels, &persons, Some(&snap2));
    let (mut correct, mut wrong, mut unnamed) = (0usize, 0usize, 0usize);
    for (i, w) in who.iter().enumerate() {
        match w {
            Who::Person(p) => {
                if persons.get(p).is_some_and(|x| x.name.value == mtruth[i]) {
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
    if let Some(out) = &out_dir {
        write_visual(out, &mfaces, &mtruth, &crops, &matched_idx, &by_group, &who, &persons, correct, wrong, unnamed)?;
        println!("visual report: {}", out.join("report.html").display());
    }
    Ok(())
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn write_visual(
    out: &Path,
    faces: &[FaceIn],
    truth: &[String],
    crops: &[(PathBuf, [f32; 4])],
    matched_idx: &[usize],
    by_group: &BTreeMap<u32, Vec<usize>>,
    who: &[Who],
    persons: &BTreeMap<PersonId, Person>,
    correct: usize,
    wrong: usize,
    unnamed: usize,
) -> anyhow::Result<()> {
    let img_dir = out.join("img");
    std::fs::create_dir_all(&img_dir)?;
    // Crop each matched face (with margin) from its source photo.
    for (i, &mi) in matched_idx.iter().enumerate() {
        let (src, bbox) = &crops[mi];
        if let Ok(img) = image::open(src) {
            let pad = ((bbox[2] - bbox[0]).max(bbox[3] - bbox[1]) * 0.25) as u32;
            let x0 = bbox[0].max(0.0) as u32;
            let y0 = bbox[1].max(0.0) as u32;
            let x1 = ((bbox[2] as u32).saturating_add(pad)).min(img.width());
            let y1 = ((bbox[3] as u32).saturating_add(pad)).min(img.height());
            let x0 = x0.saturating_sub(pad).min(x1.saturating_sub(1));
            let y0 = y0.saturating_sub(pad).min(y1.saturating_sub(1));
            if x1 > x0 && y1 > y0 {
                let _ = img.crop_imm(x0, y0, x1 - x0, y1 - y0).save(img_dir.join(format!("{i}.jpg")));
            }
        }
    }
    let thumbs = |idxs: &[usize]| -> String {
        idxs.iter()
            .map(|&i| format!("<figure><img src=\"img/{i}.jpg\" alt=\"{t}\" loading=\"lazy\"><figcaption>{t}</figcaption></figure>", t = esc(&truth[i])))
            .collect()
    };
    let mut groups: Vec<(&u32, &Vec<usize>)> = by_group.iter().collect();
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
    let mut html = String::from(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Gallagher grouping — visual report</title><style>\
         :root{color-scheme:light dark} body{font-family:system-ui,sans-serif;max-width:1000px;margin:0 auto;padding:24px 16px 64px;line-height:1.5} \
         h1{font-size:1.6rem} h2{margin-top:36px;border-bottom:1px solid #8883;padding-bottom:6px} \
         .grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(96px,1fr));gap:12px} \
         figure{margin:0;text-align:center} figure img{width:84px;height:84px;object-fit:cover;border-radius:50%;display:block;margin:0 auto} \
         figcaption{font-size:.78rem;color:#888;margin-top:4px} .impure{border:2px solid #dc2626;border-radius:12px;padding:12px} \
         .card{border:1px solid #8883;border-radius:12px;padding:12px} .muted{color:#888} </style></head><body>\
         <h1>Gallagher Collection — visual report</h1><p class=\"muted\">Internal evaluation only. Face crops cut from the original group photos; caption is the ground-truth identity index. Red boxes are impure groups.</p>",
    );
    html.push_str("<h2>Grouped by Shoebox — no labels (largest groups first)</h2>");
    for (g, idxs) in groups.iter().take(20) {
        let pure = idxs.iter().map(|&i| &truth[i]).collect::<BTreeSet<_>>().len() == 1;
        html.push_str(&format!(
            "<div class=\"card{} \"><h3>Group {g} — {} faces {}</h3><div class=\"grid\">{}</div></div>",
            if pure { "" } else { " impure" },
            idxs.len(),
            if pure { "" } else { "⚠ impure" },
            thumbs(idxs)
        ));
    }
    // Split identities: same true person in 2+ groups (each >=2 faces, or >=3 groups).
    {
        let mut by_id: BTreeMap<String, BTreeMap<u32, Vec<usize>>> = BTreeMap::new();
        for (g, idxs) in by_group {
            for &i in idxs {
                by_id.entry(truth[i].clone()).or_default().entry(*g).or_default().push(i);
            }
        }
        let mut splits: Vec<(&String, Vec<(&u32, &Vec<usize>)>)> = by_id
            .iter()
            .filter(|(_, gs)| gs.len() >= 2 && gs.values().filter(|v| v.len() >= 2).count() >= 2)
            .map(|(id, gs)| {
                let mut v: Vec<_> = gs.iter().collect();
                v.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
                (id, v)
            })
            .collect();
        splits.sort_by(|a, b| b.1.iter().map(|(_, v)| v.len()).sum::<usize>().cmp(&a.1.iter().map(|(_, v)| v.len()).sum::<usize>()));
        html.push_str(&format!(
            "<h2>Split identities — same person in multiple groups ({} shown)</h2><p class=\"muted\">Each sub-block is one Shoebox group for the same ground-truth identity. This is the aging / appearance-drift failure mode.</p>",
            splits.len()
        ));
        for (id, gs) in splits.iter().take(12) {
            html.push_str(&format!("<h3>Identity {id} — {} groups</h3>", gs.len()));
            for (g, idxs) in gs.iter().take(4) {
                html.push_str(&format!(
                    "<div class=\"card\"><h4>Group {g} — {} faces</h4><div class=\"grid\">{}</div></div>",
                    idxs.len(),
                    thumbs(idxs)
                ));
            }
        }
    }
    let mut named: BTreeMap<PersonId, Vec<usize>> = BTreeMap::new();
    for (i, w) in who.iter().enumerate() {
        if let Who::Person(p) = w {
            named.entry(*p).or_default().push(i);
        }
    }
    let mut named: Vec<_> = named.into_iter().collect();
    named.sort_by(|a, b| b.1.len().cmp(&a.1.len()));
    html.push_str(&format!(
        "<h2>Named people (2 labelled faces/person) — {correct} correct, {wrong} wrong, {unnamed} unnamed</h2>"
    ));
    for (p, idxs) in named.iter().take(12) {
        let name = persons.get(p).map(|x| x.name.value.clone()).unwrap_or_default();
        let ok = idxs.iter().all(|&i| truth[i] == name);
        html.push_str(&format!(
            "<div class=\"card{} \"><h3>Person {name} — {} faces {}</h3><div class=\"grid\">{}</div></div>",
            if ok { "" } else { " impure" },
            idxs.len(),
            if ok { "" } else { "⚠ wrong name" },
            thumbs(idxs)
        ));
    }
    html.push_str("</body></html>");
    std::fs::write(out.join("report.html"), html)?;
    Ok(())
}
