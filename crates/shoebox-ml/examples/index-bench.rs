//! Standalone indexing harness: run the keeper's per-photo pipeline outside
//! Shoebox — decode, CLIP image embedding, YuNet + AuraFace face detection
//! and embedding, and PP-OCR text reading — over a flat folder of photos,
//! timing each stage separately. No keeper, no library, no import.
//!
//! `cargo run --release -p shoebox-ml --example index-bench -- <photos_dir> [options]`
//!
//! Options:
//!   --limit N            first N photos only
//!   --stages a,b,c       subset of `clip,faces,ocr` (default: all found)
//!   --parallel N         worker threads (default 1); models are shared
//!   --ocr-sample N       OCR only the first N photos (default 200; 0 = all)
//!   --models-dir DIR     model search dir (default: exe dir `models/`, `models/build`)
//!   --out DIR            write a visual grouping report (face crops by group)
//!   --recursive          descend into subfolders
//!
//! Stages whose model files are not installed (verified by hash via
//! `shoebox_ml::files::locate`) are skipped with a notice, not an error.
//! OCR re-decodes from the raw bytes, exactly as the keeper's `read_text`
//! does; the keeper only OCRs photos labelled as likely text, this harness
//! OCRs its sample regardless. Decode here uses `image::open` (no EXIF
//! orientation), so timings are comparable but detections are not
//! orientation-corrected. `SHOEBOX_COREML_UNITS` selects the CoreML EP
//! units on Apple (see `ort.rs`).

use shoebox_core::ids::Blake3Hash;
use shoebox_ml::files::{locate, search_dirs};
use shoebox_ml::{AuraFace, ClipImage, PpOcr, YuNet};
use shoebox_search::encoder::{ImageEncoder, Rgb};
use shoebox_search::faces::{FaceDetector, FaceEmbedder};
use shoebox_search::models::{CLIP_IMAGE, CLIP_MODEL, FACE_DETECT, FACE_EMBED};
use shoebox_search::ocr::Ocr;
use shoebox_search::people::{group, FaceIn};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::{Duration, Instant};

fn rss_mb() -> u64 {
    std::process::Command::new("ps")
        .args(["-o", "rss=", "-p", &std::process::id().to_string()])
        .output()
        .ok()
        .and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<u64>().ok())
        .unwrap_or(0)
        / 1024
}

#[derive(Default, Clone, Copy)]
struct StageTimes {
    decode: Duration,
    convert: Duration,
    clip: Duration,
    detect: Duration,
    embed: Duration,
    ocr: Duration,
}

struct PhotoResult {
    name: String,
    times: StageTimes,
    clip_ok: bool,
    faces: Vec<FaceIn>,
    crops: Vec<(PathBuf, [f32; 4])>,
    ocr_text: Option<String>,
}

struct Models {
    clip: Option<ClipImage>,
    det: Option<YuNet>,
    emb: Option<AuraFace>,
    ocr: Option<PpOcr>,
}

fn collect(dir: &Path, recursive: bool, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    let mut subs = vec![];
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            subs.push(p);
        } else if p.extension().is_some_and(|x| {
            matches!(x.to_string_lossy().to_ascii_lowercase().as_str(), "jpg" | "jpeg")
        }) {
            out.push(p);
        }
    }
    if recursive {
        for s in subs {
            collect(&s, true, out);
        }
    }
}

fn process(path: &Path, models: &Models, want: &[String], ocr_allowed: bool) -> PhotoResult {
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let mut times = StageTimes::default();
    let mut r = PhotoResult {
        name,
        times,
        clip_ok: false,
        faces: vec![],
        crops: vec![],
        ocr_text: None,
    };
    let t = Instant::now();
    let dyn_img = match image::open(path) {
        Ok(i) => i,
        Err(_) => return r,
    };
    r.times.decode = t.elapsed();
    let t = Instant::now();
    let img = dyn_img.to_rgb8();
    r.times.convert = t.elapsed();
    let rgb = Rgb { width: img.width(), height: img.height(), data: img.into_raw() };
    let (w, h) = (rgb.width as f32, rgb.height as f32);

    if want.iter().any(|s| s == "clip") {
        if let Some(clip) = &models.clip {
            let t = Instant::now();
            r.clip_ok = clip.encode_image(&rgb).is_ok();
            r.times.clip = t.elapsed();
        }
    }
    if want.iter().any(|s| s == "faces") {
        if let (Some(det), Some(emb)) = (&models.det, &models.emb) {
            let t = Instant::now();
            let found = det.detect(&rgb).unwrap_or_default();
            r.times.detect = t.elapsed();
            for f in found {
                if (f.bbox[2] - f.bbox[0]).min(f.bbox[3] - f.bbox[1]) < 40.0 {
                    continue;
                }
                let t = Instant::now();
                if let Ok(v) = emb.embed(&rgb, &f.landmarks) {
                    r.times.embed += t.elapsed();
                    r.faces.push(FaceIn {
                        photo: Blake3Hash::of_bytes(r.name.as_bytes()),
                        rect: [f.bbox[0] / w, f.bbox[1] / h, f.bbox[2] / w, f.bbox[3] / h],
                        quality: (f.score.clamp(0.0, 1.0) * 255.0).round() as u8,
                        embedding: v,
                    });
                    r.crops.push((path.to_path_buf(), f.bbox));
                }
            }
        }
    }
    if want.iter().any(|s| s == "ocr") && ocr_allowed {
        if let Some(ocr) = &models.ocr {
            let t = Instant::now();
            if let Ok(bytes) = std::fs::read(path) {
                r.ocr_text = ocr.read_text(&bytes).ok();
            }
            r.times.ocr = t.elapsed();
        }
    }
    r
}

fn pct(d: Duration, total: Duration) -> String {
    if total.is_zero() {
        "—".into()
    } else {
        format!("{:.1}%", d.as_secs_f64() * 100.0 / total.as_secs_f64())
    }
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = PathBuf::from(&args[0]);
    let flag = |name: &str| -> Option<String> {
        args.windows(2).find(|w| w[0] == name).map(|w| w[1].clone())
    };
    let limit: Option<usize> = flag("--limit").and_then(|v| v.parse().ok());
    let parallel: usize = flag("--parallel").and_then(|v| v.parse().ok()).unwrap_or(1).max(1);
    let ocr_sample: usize = flag("--ocr-sample").and_then(|v| v.parse().ok()).unwrap_or(200);
    let recursive = args.iter().any(|a| a == "--recursive");
    let out_dir: Option<PathBuf> = flag("--out").map(PathBuf::from);
    let stages: Vec<String> = flag("--stages")
        .map(|s| s.split(',').map(str::to_string).collect())
        .unwrap_or_else(|| vec!["clip".into(), "faces".into(), "ocr".into()]);

    let mut dirs = vec![];
    if let Some(d) = flag("--models-dir") {
        dirs.push(PathBuf::from(d));
    }
    dirs.extend(search_dirs(&[]));
    let mut models = Models { clip: None, det: None, emb: None, ocr: None };
    if stages.iter().any(|s| s == "clip") {
        match locate(&CLIP_IMAGE, &dirs) {
            Some(p) => models.clip = Some(ClipImage::load(&p, CLIP_MODEL)?),
            None => eprintln!("SKIP clip: {} not installed", CLIP_IMAGE.name),
        }
    }
    if stages.iter().any(|s| s == "faces") {
        if let Some(d) = locate(&FACE_DETECT, &dirs) {
            models.det = Some(YuNet::with_pool(&d, 3)?);
        }
        if let Some(e) = locate(&FACE_EMBED, &dirs) {
            models.emb = Some(AuraFace::with_pool(&e, 3)?);
        }
        if models.det.is_none() || models.emb.is_none() {
            eprintln!("SKIP faces: need both {}/{} installed", FACE_DETECT.name, FACE_EMBED.name);
        }
    }
    if stages.iter().any(|s| s == "ocr") {
        match PpOcr::locate(&dirs)? {
            Some(o) => models.ocr = Some(o),
            None => eprintln!("SKIP ocr: OCR model files not installed"),
        }
    }
    println!(
        "stages: clip={} faces={} ocr={} (CoreML units: {})",
        models.clip.is_some(),
        models.det.is_some() && models.emb.is_some(),
        models.ocr.is_some(),
        std::env::var("SHOEBOX_COREML_UNITS").unwrap_or_else(|_| "all".into())
    );

    let mut files = vec![];
    collect(&dir, recursive, &mut files);
    files.sort();
    if let Some(n) = limit {
        files.truncate(n);
    }
    let n = files.len() as f64;
    println!("photos: {n} (parallel={parallel})");
    let wall = Instant::now();
    let counter = AtomicUsize::new(0);
    let results: Mutex<Vec<PhotoResult>> = Mutex::new(vec![]);
    let (files, models, stages) = (&files, &models, &stages);
    std::thread::scope(|scope| {
        for _ in 0..parallel {
            let results = &results;
            let counter = &counter;
            scope.spawn(move || {
                let mut local = vec![];
                loop {
                    let i = counter.fetch_add(1, Ordering::Relaxed);
                    if i >= files.len() {
                        break;
                    }
                    let ocr_allowed = ocr_sample == 0 || i < ocr_sample;
                    local.push(process(&files[i], &models, &stages, ocr_allowed));
                }
                results.lock().unwrap().extend(local);
            });
        }
    });
    let wall = wall.elapsed();
    let mut results = results.into_inner().unwrap();
    results.sort_by(|a, b| a.name.cmp(&b.name));
    let sum = |f: fn(&StageTimes) -> Duration| -> Duration {
        results.iter().map(|r| f(&r.times)).sum()
    };
    let (decode, convert, clip, detect, embed, ocr) = (
        sum(|t| t.decode),
        sum(|t| t.convert),
        sum(|t| t.clip),
        sum(|t| t.detect),
        sum(|t| t.embed),
        sum(|t| t.ocr),
    );
    let stage_total = decode + convert + clip + detect + embed + ocr;
    let faces: Vec<FaceIn> = results.iter().flat_map(|r| r.faces.iter().cloned()).collect();
    let crops: Vec<(PathBuf, [f32; 4])> = results.iter().flat_map(|r| r.crops.iter().cloned()).collect();
    let photos_with_faces = results.iter().filter(|r| !r.faces.is_empty()).count();
    let ocr_done = results.iter().filter(|r| r.ocr_text.is_some()).count();
    let ocr_with_text = results.iter().filter(|r| r.ocr_text.as_ref().is_some_and(|t| !t.trim().is_empty())).count();
    let clip_ok = results.iter().filter(|r| r.clip_ok).count();
    println!("\n=== index-bench report ===");
    println!("wall: {:.1} s, {:.1} photos/s, rss {} MB", wall.as_secs_f64(), n / wall.as_secs_f64().max(1e-9), rss_mb());
    println!("decode        {:>8.1} ms/photo  ({})", decode.as_secs_f64() * 1000.0 / n, pct(decode, stage_total));
    println!("to_rgb8       {:>8.1} ms/photo  ({})", convert.as_secs_f64() * 1000.0 / n, pct(convert, stage_total));
    if models.clip.is_some() {
        println!("clip encode   {:>8.1} ms/photo  ({})  ok {clip_ok}/{:.0}", clip.as_secs_f64() * 1000.0 / n, pct(clip, stage_total), n);
    }
    if models.det.is_some() && models.emb.is_some() {
        println!("face detect   {:>8.1} ms/photo  ({})  {photos_with_faces} photos with faces, {} faces", detect.as_secs_f64() * 1000.0 / n, pct(detect, stage_total), faces.len());
        println!("face embed    {:>8.1} ms/face    ({})", embed.as_secs_f64() * 1000.0 / faces.len().max(1) as f64, pct(embed, stage_total));
    }
    if models.ocr.is_some() {
        let denom = ocr_done.max(1) as f64;
        println!("ocr read      {:>8.1} ms/photo  ({})  {ocr_done} read, {ocr_with_text} with text", ocr.as_secs_f64() * 1000.0 / denom, pct(ocr, stage_total));
    }
    println!("stage total   {:>8.1} ms/photo (sum of stages; wall differs with --parallel)", stage_total.as_secs_f64() * 1000.0 / n);
    if !faces.is_empty() {
        let snap = group(&faces, &[], &BTreeMap::new(), None);
        let mut by_group: BTreeMap<u32, Vec<usize>> = BTreeMap::new();
        for (i, f) in faces.iter().enumerate() {
            if let Some(g) = snap.group_of(&f.photo, f.rect) {
                by_group.entry(g).or_default().push(i);
            }
        }
        let singletons = by_group.values().filter(|v| v.len() == 1).count();
        println!(
            "grouping (no labels): {} groups, largest {}, singletons {singletons}",
            by_group.len(),
            by_group.values().map(|v| v.len()).max().unwrap_or(0)
        );
        if let Some(out) = &out_dir {
            write_visual(out, &crops, &by_group)?;
            println!("visual report: {}", out.join("report.html").display());
        }
    }
    Ok(())
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn write_visual(out: &Path, crops: &[(PathBuf, [f32; 4])], by_group: &BTreeMap<u32, Vec<usize>>) -> anyhow::Result<()> {
    let img_dir = out.join("img");
    std::fs::create_dir_all(&img_dir)?;
    for (i, (src, bbox)) in crops.iter().enumerate() {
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
            .map(|&i| format!("<figure><img src=\"img/{i}.jpg\" alt=\"\" loading=\"lazy\"><figcaption>{}</figcaption></figure>", esc(&crops[i].0.file_name().unwrap().to_string_lossy())))
            .collect()
    };
    let mut groups: Vec<(&u32, &Vec<usize>)> = by_group.iter().collect();
    groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(b.0)));
    let mut html = String::from(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>index-bench — face grouping</title><style>\
         :root{color-scheme:light dark} body{font-family:system-ui,sans-serif;max-width:1000px;margin:0 auto;padding:24px 16px 64px;line-height:1.5} \
         h1{font-size:1.6rem} h2{margin-top:36px;border-bottom:1px solid #8883;padding-bottom:6px} \
         .grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(96px,1fr));gap:12px} \
         figure{margin:0;text-align:center} figure img{width:84px;height:84px;object-fit:cover;border-radius:50%;display:block;margin:0 auto} \
         figcaption{font-size:.72rem;color:#888;margin-top:4px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap} \
         .card{border:1px solid #8883;border-radius:12px;padding:12px} .muted{color:#888} </style></head><body>\
         <h1>index-bench — face grouping (no labels)</h1><p class=\"muted\">Circular crops as in the Shoebox People page; caption is the source photo.</p>",
    );
    html.push_str("<h2>Groups (largest first)</h2>");
    for (g, idxs) in groups.iter().take(20) {
        html.push_str(&format!("<div class=\"card\"><h3>Group {g} — {} faces</h3><div class=\"grid\">{}</div></div>", idxs.len(), thumbs(idxs)));
    }
    html.push_str("<h2>Singletons (sample of 24)</h2><div class=\"grid\">");
    let singletons: Vec<usize> = groups.iter().filter(|(_, v)| v.len() == 1).take(24).flat_map(|(_, v)| v.iter().copied()).collect();
    html.push_str(&thumbs(&singletons));
    html.push_str("</div></body></html>");
    std::fs::write(out.join("report.html"), html)?;
    Ok(())
}
