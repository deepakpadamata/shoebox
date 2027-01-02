//! Real-trip indexing bench: run the keeper's face pipeline (YuNet + AuraFace
//! via ONNX Runtime) over a flat folder of photos, time decode / detect /
//! embed separately, then group with `shoebox_search::people::group` (no
//! labels) and report group sizes. No ground truth — this measures speed and
//! shows what grouping looks like on real group photos.
//!
//! `cargo run --release -p shoebox-ml --example trip-bench -- <photos_dir> [--out <dir>]`
//! Set `SHOEBOX_COREML_UNITS=cpu` to compare CPU-only against the Neural
//! Engine (default `all`). Models are located with `shoebox_ml::files::locate`.

use shoebox_core::ids::Blake3Hash;
use shoebox_ml::files::{locate, search_dirs};
use shoebox_ml::{AuraFace, YuNet};
use shoebox_search::encoder::Rgb;
use shoebox_search::faces::{FaceDetector, FaceEmbedder};
use shoebox_search::models::{FACE_DETECT, FACE_EMBED};
use shoebox_search::people::{group, FaceIn};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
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

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let dir = PathBuf::from(&args[0]);
    let out_dir: Option<PathBuf> = args
        .windows(2)
        .find(|w| w[0] == "--out")
        .map(|w| PathBuf::from(&w[1]));
    let dirs = search_dirs(&[]);
    let (Some(d), Some(e)) = (locate(&FACE_DETECT, &dirs), locate(&FACE_EMBED, &dirs)) else {
        anyhow::bail!("face model files not installed (cargo xtask models)");
    };
    println!(
        "CoreML units: {}",
        std::env::var("SHOEBOX_COREML_UNITS").unwrap_or_else(|_| "all".into())
    );
    let t = Instant::now();
    let det = YuNet::load(&d)?;
    let emb = AuraFace::load(&e)?;
    println!("models loaded in {:.2} s, rss {} MB", t.elapsed().as_secs_f64(), rss_mb());

    let mut files: Vec<PathBuf> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .is_some_and(|x| matches!(x.to_string_lossy().to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "mp"))
        })
        .collect();
    files.sort();
    let (mut decode, mut convert, mut detect, mut embed) = (Duration::ZERO, Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let mut faces: Vec<FaceIn> = vec![];
    let mut crops: Vec<(PathBuf, [f32; 4])> = vec![];
    let mut photos_with_faces = 0usize;
    for path in &files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let t = Instant::now();
        let dyn_img = match image::open(path) {
            Ok(i) => i,
            Err(_) => continue,
        };
        decode += t.elapsed();
        let t = Instant::now();
        let img = dyn_img.to_rgb8();
        convert += t.elapsed();
        let (w, h) = (img.width() as f32, img.height() as f32);
        let rgb = Rgb { width: img.width(), height: img.height(), data: img.into_raw() };
        let t = Instant::now();
        let found = det.detect(&rgb).map_err(|e| anyhow::anyhow!("{e}"))?;
        detect += t.elapsed();
        let mut kept = 0usize;
        for f in found {
            if (f.bbox[2] - f.bbox[0]).min(f.bbox[3] - f.bbox[1]) < 40.0 {
                continue;
            }
            let t = Instant::now();
            let v = emb.embed(&rgb, &f.landmarks).map_err(|e| anyhow::anyhow!("{e}"))?;
            embed += t.elapsed();
            faces.push(FaceIn {
                photo: Blake3Hash::of_bytes(name.as_bytes()),
                rect: [f.bbox[0] / w, f.bbox[1] / h, f.bbox[2] / w, f.bbox[3] / h],
                quality: (f.score.clamp(0.0, 1.0) * 255.0).round() as u8,
                embedding: v,
            });
            crops.push((path.clone(), f.bbox));
            kept += 1;
        }
        if kept > 0 {
            photos_with_faces += 1;
        }
    }
    let n = files.len() as f64;
    println!(
        "photos: {} tried, {photos_with_faces} with faces, {} faces total",
        files.len(),
        faces.len()
    );
    println!(
        "decode {:.1} ms/photo, to_rgb8 {:.1} ms/photo, detect {:.1} ms/photo, embed {:.1} ms/face, total {:.1} ms/photo",
        decode.as_secs_f64() * 1000.0 / n,
        convert.as_secs_f64() * 1000.0 / n,
        detect.as_secs_f64() * 1000.0 / n,
        embed.as_secs_f64() * 1000.0 / faces.len().max(1) as f64,
        (decode + convert + detect + embed).as_secs_f64() * 1000.0 / n
    );
    println!(
        "throughput: {:.1} photos/s, rss {} MB",
        n / (decode + detect + embed).as_secs_f64(),
        rss_mb()
    );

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
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><title>Khali Bali — face grouping</title><style>\
         :root{color-scheme:light dark} body{font-family:system-ui,sans-serif;max-width:1000px;margin:0 auto;padding:24px 16px 64px;line-height:1.5} \
         h1{font-size:1.6rem} h2{margin-top:36px;border-bottom:1px solid #8883;padding-bottom:6px} \
         .grid{display:grid;grid-template-columns:repeat(auto-fill,minmax(96px,1fr));gap:12px} \
         figure{margin:0;text-align:center} figure img{width:84px;height:84px;object-fit:cover;border-radius:50%;display:block;margin:0 auto} \
         figcaption{font-size:.72rem;color:#888;margin-top:4px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap} \
         .card{border:1px solid #8883;border-radius:12px;padding:12px} .muted{color:#888} </style></head><body>\
         <h1>Khali Bali — face grouping (no labels)</h1><p class=\"muted\">Real trip photos, indexed on the Mac. Circular crops as in the Shoebox People page; caption is the source photo.</p>",
    );
    html.push_str("<h2>Groups (largest first)</h2>");
    for (g, idxs) in groups.iter().take(20) {
        html.push_str(&format!(
            "<div class=\"card\"><h3>Group {g} — {} faces</h3><div class=\"grid\">{}</div></div>",
            idxs.len(),
            thumbs(idxs)
        ));
    }
    html.push_str("<h2>Singletons (sample of 24)</h2><div class=\"grid\">");
    let singletons: Vec<usize> = groups.iter().filter(|(_, v)| v.len() == 1).take(24).flat_map(|(_, v)| v.iter().copied()).collect();
    html.push_str(&thumbs(&singletons));
    html.push_str("</div></body></html>");
    std::fs::write(out.join("report.html"), html)?;
    Ok(())
}
