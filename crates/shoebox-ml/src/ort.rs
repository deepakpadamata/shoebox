//! ONNX Runtime backend: same encoders, hardware execution providers.
//!
//! Apple: CoreML EP (Neural Engine). Android: NNAPI EP (NPU) with XNNPACK
//! fallback. Windows/Linux: CUDA EP (CPU EP fallback). PP-OCR on ONNX Runtime too.

use anyhow::{Context, Result};
#[cfg(any(target_os = "macos", target_os = "ios"))]
use ort::ep::CoreML;
#[cfg(any(target_os = "windows", all(target_os = "linux", target_env = "gnu")))]
use ort::ep::CUDA;
#[cfg(target_os = "android")]
use ort::ep::NNAPI;
#[cfg(any(target_os = "macos", target_os = "ios"))]
use ort::ep::coreml::ComputeUnits;
use ort::session::Session;
use shoebox_core::model::ModelId;
use shoebox_search::encoder::{normalize, EncodeError, ImageEncoder, Rgb, TextEncoder};
use shoebox_search::faces::{nms, similarity, warp, Detection, FaceDetector, FaceEmbedder, MIN_SCORE, TEMPLATE};
use shoebox_search::models::CLIP_TOKENIZER;
use std::path::{Path, PathBuf};

pub const DIMS: usize = 768;
pub const SIZE: u32 = 256;

const MEAN: [f32; 3] = [0.5, 0.5, 0.5];
const STD: [f32; 3] = [0.5, 0.5, 0.5];

pub fn preprocess(image: &Rgb) -> Result<Vec<f32>, EncodeError> {
    let img = image::RgbImage::from_raw(image.width, image.height, image.data.clone())
        .ok_or_else(|| err("image buffer does not match its size"))?;
    let scale = SIZE as f32 / image.width.min(image.height) as f32;
    let (w, h) = (
        ((image.width as f32 * scale).round() as u32).max(SIZE),
        ((image.height as f32 * scale).round() as u32).max(SIZE),
    );
    let resized = resize_parallel(&img, w, h, 2.0, catmullrom_kernel);
    let (x0, y0) = ((w - SIZE) / 2, (h - SIZE) / 2);
    let s = SIZE as usize;
    let mut out = vec![0f32; 3 * s * s];
    for y in 0..SIZE {
        for x in 0..SIZE {
            let p = resized.get_pixel(x0 + x, y0 + y).0;
            for c in 0..3 {
                out[c * s * s + y as usize * s + x as usize] =
                    (f32::from(p[c]) / 255.0 - MEAN[c]) / STD[c];
            }
        }
    }
    Ok(out)
}

fn err(e: impl std::fmt::Display) -> EncodeError { EncodeError(e.to_string()) }

fn providers() -> Vec<ort::ep::ExecutionProviderDispatch> {
    let mut eps: Vec<ort::ep::ExecutionProviderDispatch> = vec![];
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    // SHOEBOX_COREML_UNITS=cpu|gpu|ane|all (default all) — profiling knob to
    // measure what the Neural Engine actually buys over CPU-only.
    let units = match std::env::var("SHOEBOX_COREML_UNITS").as_deref() {
        Ok("cpu") => ComputeUnits::CPUOnly,
        Ok("gpu") => ComputeUnits::CPUAndGPU,
        Ok("ane") => ComputeUnits::CPUAndNeuralEngine,
        _ => ComputeUnits::All,
    };
    eps.push(CoreML::default().with_compute_units(units).build());
    #[cfg(target_os = "android")]
    eps.push(NNAPI::default().build());
    #[cfg(any(target_os = "windows", all(target_os = "linux", target_env = "gnu")))]
    // CUDA first, but only if there is GPU memory to run in: a session
    // created with CUDA still fails every run (cublasCreate) when another
    // process holds the GPU, so check free memory once and use CPU then.
    if cuda_available() {
        eps.push(CUDA::default().build());
    }
    eps
}

fn parse_free_mib(out: &str) -> Option<u32> {
    out.trim().split_whitespace().next().map(|x| x.parse().ok()).flatten()
}

fn cuda_available() -> bool {
    static OK: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OK.get_or_init(|| {
        std::process::Command::new("nvidia-smi")
            .args(["--query-gpu=memory.free", "--format=csv,noheader", "-i", "0"])
            .output()
            .ok()
            .and_then(|o| String::from_utf8(o.stdout).ok())
            .and_then(|s| parse_free_mib(&s))
            .map_or(false, |free_mib| free_mib >= 2048)
    })
}

#[cfg(test)]
mod tests {
    use super::{parse_free_mib, resize_triangle_parallel};
    use image::{ImageBuffer, Rgb};

    #[test]
    fn parse_free_mib_reads_nvidia_smi_output() {
        assert_eq!(parse_free_mib("383 MiB\n"), Some(383));
        assert_eq!(parse_free_mib("  12345 MiB"), Some(12345));
        assert_eq!(parse_free_mib(""), None);
        assert_eq!(parse_free_mib("No devices were found"), None);
    }

    #[test]
    fn parallel_triangle_resize_matches_image_crate() {
        // Deterministic gradient + noise-ish pattern, downscaled ~6x.
        let (w, h) = (1200u32, 900u32);
        let data: Vec<u8> = (0..w * h * 3)
            .map(|i| ((i * 37 + (i / 3) * 11) % 256) as u8)
            .collect();
        let img = ImageBuffer::from_raw(w, h, data).unwrap();
        let reference: ImageBuffer<Rgb<u8>, Vec<u8>> = image::imageops::resize(&img, 200, 150, image::imageops::FilterType::Triangle);
        let ours = resize_triangle_parallel(&ImageBuffer::from_raw(w, h, img.as_raw().as_slice()).unwrap(), 200, 150);
        let max_diff = reference
            .as_raw()
            .iter()
            .zip(ours.as_raw())
            .map(|(a, b)| (*a as i16 - *b as i16).unsigned_abs())
            .max()
            .unwrap();
        assert!(max_diff <= 2, "max channel diff {max_diff}");
    }

    #[test]
    fn parallel_catmullrom_resize_matches_image_crate() {
        let (w, h) = (1200u32, 900u32);
        let data: Vec<u8> = (0..w * h * 3)
            .map(|i| ((i * 37 + (i / 3) * 11) % 256) as u8)
            .collect();
        let img = ImageBuffer::from_raw(w, h, data).unwrap();
        let reference: ImageBuffer<Rgb<u8>, Vec<u8>> =
            image::imageops::resize(&img, 200, 150, image::imageops::FilterType::CatmullRom);
        let ours = super::resize_parallel(
            &ImageBuffer::from_raw(w, h, img.as_raw().as_slice()).unwrap(),
            200,
            150,
            2.0,
            super::catmullrom_kernel,
        );
        let max_diff = reference
            .as_raw()
            .iter()
            .zip(ours.as_raw())
            .map(|(a, b)| (*a as i16 - *b as i16).unsigned_abs())
            .max()
            .unwrap();
        assert!(max_diff <= 2, "max channel diff {max_diff}");
    }
}

pub(crate) fn session(bytes: &[u8]) -> Result<Session> {
    static ENV: std::sync::OnceLock<ort::environment::Environment> = std::sync::OnceLock::new();
    let env = ENV.get_or_init(|| ort::init().build().expect("ONNX Runtime env"));
    let path = std::env::temp_dir().join(format!("shoebox-{}-{}.onnx", std::process::id(), bytes.len()));
    std::fs::write(&path, bytes).with_context(|| format!("writing {}", path.display()))?;
    let mut builder = Session::builder(env).map_err(|e| anyhow::anyhow!("{e}"))?;
    builder = builder.with_execution_providers(providers()).map_err(|e| anyhow::anyhow!("{e}"))?;
    let with_cuda = builder.commit_from_file(path.clone());
    // A CUDA EP that registers but cannot allocate (GPU memory taken by
    // another process) fails the whole session, so retry on CPU only.
    if with_cuda.is_err() && !providers().is_empty() {
        let mut builder = Session::builder(env).map_err(|e| anyhow::anyhow!("{e}"))?;
        let cpu = builder.commit_from_file(path.clone());
        let _ = std::fs::remove_file(&path);
        return cpu.map_err(|e| anyhow::anyhow!("{e}"));
    }
    let _ = std::fs::remove_file(&path);
    with_cuda.map_err(|e| anyhow::anyhow!("{e}"))
}

fn session_from(path: &Path) -> Result<Session> {
    let bytes = std::fs::read(path).with_context(|| format!("reading {}", path.display()))?;
    session(&bytes)
}

/// A bounded pool of sessions. `ort::Session::run` needs `&mut self`, so a single session
/// serialises its callers; several sessions let concurrent callers overlap CPU decode and GPU
/// inference (each session gets its own CUDA stream) while keeping VRAM bounded.
struct SessionPool {
    source: SessionSource,
    max: usize,
    idle: std::sync::Mutex<Vec<Session>>,
}

enum SessionSource {
    Path(std::path::PathBuf),
    Bytes(std::sync::Arc<Vec<u8>>),
}

impl SessionSource {
    fn load(&self) -> Result<Session> {
        match self {
            Self::Path(p) => session_from(p),
            Self::Bytes(b) => session(b),
        }
    }
}

struct SessionGuard<'a> {
    pool: &'a SessionPool,
    session: Option<Session>,
}

impl std::ops::Deref for SessionGuard<'_> {
    type Target = Session;
    fn deref(&self) -> &Session { self.session.as_ref().expect("session") }
}
impl std::ops::DerefMut for SessionGuard<'_> {
    fn deref_mut(&mut self) -> &mut Session { self.session.as_mut().expect("session") }
}
impl Drop for SessionGuard<'_> {
    fn drop(&mut self) {
        if let Some(s) = self.session.take() {
            let mut idle = self.pool.idle.lock().unwrap();
            if idle.len() < self.pool.max {
                idle.push(s);
            }
        }
    }
}

impl SessionPool {
    fn new(path: PathBuf, max: usize) -> Result<Self> {
        let source = SessionSource::Path(path);
        let first = source.load()?;
        Ok(Self { source, max: max.max(1), idle: std::sync::Mutex::new(vec![first]) })
    }

    fn from_bytes(bytes: Vec<u8>, max: usize) -> Result<Self> {
        let source = SessionSource::Bytes(std::sync::Arc::new(bytes));
        let first = source.load()?;
        Ok(Self { source, max: max.max(1), idle: std::sync::Mutex::new(vec![first]) })
    }

    fn checkout(&self) -> Result<SessionGuard<'_>> {
        let session = match self.idle.lock().unwrap().pop() {
            Some(s) => s,
            None => self.source.load()?,
        };
        Ok(SessionGuard { pool: self, session: Some(session) })
    }
}

fn run<'i, 'v: 'i, const N: usize>(pool: &SessionPool, inputs: impl Into<ort::session::SessionInputs<'i, 'v, N>>, out: &str) -> Result<Vec<f32>, EncodeError> {
    let mut guard = pool.checkout().map_err(err)?;
    let outputs = guard.run(inputs).map_err(err)?;
    let (_, v) = outputs[out].try_extract_tensor::<f32>().map_err(err)?;
    Ok(v.to_vec())
}

pub struct ClipText { pool: SessionPool, tokenizer: tokenizers::Tokenizer, model: ModelId }

impl ClipText {
    pub fn bundled(dirs: &[std::path::PathBuf]) -> Result<Self> {
        use shoebox_search::models::CLIP_TEXT;
        let path = crate::files::locate(&CLIP_TEXT, dirs)
            .with_context(|| format!("{} is not installed", CLIP_TEXT.name))?;
        let tok_path = crate::files::locate(&CLIP_TOKENIZER, dirs).with_context(|| format!("{} is not installed", CLIP_TOKENIZER.name))?;
        Self::load(&path, tokenizers::Tokenizer::from_file(&tok_path).map_err(|e| anyhow::anyhow!("{e}"))?, shoebox_search::models::CLIP_MODEL)
    }
    pub fn load(path: &Path, tokenizer: tokenizers::Tokenizer, model: ModelId) -> Result<Self> {
        Ok(Self { pool: SessionPool::new(path.to_path_buf(), 1)?, tokenizer, model })
    }
}

impl TextEncoder for ClipText {
    fn model(&self) -> ModelId { self.model }
    fn dims(&self) -> usize { DIMS }
    fn encode_text(&self, text: &str) -> Result<Vec<f32>, EncodeError> {
        let mut ids: Vec<i64> = self.tokenizer.encode(text, true).map_err(|e| err(e.to_string()))?.get_ids().iter().map(|i| *i as i64).collect();
        ids.truncate(64); ids.resize(64, 0);
        let mut v = run(&self.pool, ort::inputs! { "input_ids" => ort::value::Tensor::from_array(([1, 64], ids)).map_err(err)? }, "pooler_output")?;
        normalize(&mut v);
        Ok(v)
    }
}

pub struct ClipImage { pool: SessionPool, model: ModelId }

impl ClipImage {
    pub fn load(path: &Path, model: ModelId) -> Result<Self> { Ok(Self { pool: SessionPool::new(path.to_path_buf(), 1)?, model }) }
    pub fn from_bytes(bytes: &[u8], model: ModelId) -> Result<Self> { Ok(Self { pool: SessionPool::from_bytes(bytes.to_vec(), 1)?, model }) }
}

impl ImageEncoder for ClipImage {
    fn model(&self) -> ModelId { self.model }
    fn dims(&self) -> usize { DIMS }
    fn encode_image(&self, image: &Rgb) -> Result<Vec<f32>, EncodeError> {
        let timing = std::env::var_os("SHOEBOX_ML_TIMING").is_some();
        let t_all = std::time::Instant::now();
        let s = SIZE as usize;
        let input = preprocess(image)?;
        let t_pre = t_all.elapsed();
        let mut v = run(&self.pool, ort::inputs! { "pixel_values" => ort::value::Tensor::from_array(([1, 3, s, s], input)).map_err(err)? }, "pooler_output")?;
        let t_run = t_all.elapsed() - t_pre;
        normalize(&mut v);
        if timing {
            eprintln!(
                "clip {}x{}: preprocess {:.1} ms, run {:.1} ms",
                image.width,
                image.height,
                t_pre.as_secs_f64() * 1000.0,
                t_run.as_secs_f64() * 1000.0
            );
        }
        Ok(v)
    }
}

pub struct YuNet { pool: SessionPool }

impl YuNet {
    pub fn load(path: &Path) -> Result<Self> { Ok(Self { pool: SessionPool::new(path.to_path_buf(), 1)? }) }
    pub fn with_pool(path: &Path, max: usize) -> Result<Self> { Ok(Self { pool: SessionPool::new(path.to_path_buf(), max)? }) }
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> { Ok(Self { pool: SessionPool::from_bytes(bytes.to_vec(), 1)? }) }
}

pub(crate) fn triangle_kernel(x: f32) -> f32 {
    if x.abs() < 1.0 { 1.0 - x.abs() } else { 0.0 }
}

/// Catmull-Rom cubic spline (Mitchell & Netravali, b=0, c=0.5), as in
/// `image::imageops::FilterType::CatmullRom`.
fn catmullrom_kernel(x: f32) -> f32 {
    let a = x.abs();
    let k = if a < 1.0 {
        9.0 * a.powi(3) - 15.0 * a.powi(2) + 6.0
    } else if a < 2.0 {
        -3.0 * a.powi(3) + 15.0 * a.powi(2) - 24.0 * a + 12.0
    } else {
        0.0
    };
    k / 6.0
}

/// Resample weights for one axis, matching `image::imageops::resize` with
/// the given kernel: the kernel scaled by the downscale factor, weights
/// normalized. Returns per-output-coordinate `(first_source_index, weights)`.
fn filter_weights(src: u32, dst: u32, support: f32, kernel: fn(f32) -> f32) -> Vec<(u32, Vec<f32>)> {
    let ratio = src as f32 / dst as f32;
    let sratio = ratio.max(1.0);
    let src_support = support * sratio;
    (0..dst)
        .map(|d| {
            let mut inputx = (d as f32 + 0.5) * ratio;
            let left = ((inputx - src_support).floor() as i64).clamp(0, src as i64 - 1) as u32;
            let right = ((inputx + src_support).ceil() as i64).clamp(left as i64 + 1, src as i64) as u32;
            inputx -= 0.5;
            let mut ws: Vec<f32> = (left..right)
                .map(|i| kernel((i as f32 - inputx) / sratio))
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

/// Vertical pass: u8 RGB (w x h) -> f32 RGB (w x h_out), parallel over rows.
fn resample_vertical_u8(src: &[u8], w: u32, h: u32, h_out: u32, weights: Vec<(u32, Vec<f32>)>) -> Vec<f32> {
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

/// Horizontal pass: f32 RGB (w x h) -> u8 RGB (w_out x h), parallel over rows.
fn resample_horizontal_f32(src: &[f32], w: u32, h: u32, w_out: u32, weights: Vec<(u32, Vec<f32>)>) -> Vec<u8> {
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

/// Parallel separable resize with the given kernel and support, matching
/// `image::imageops::resize` for that filter. The single-threaded `image`
/// version costs ~54 ms (Triangle) / ~100 ms (CatmullRom) on a 4000x3000
/// photo; this keeps the same kernel and is ~6x faster.
pub(crate) fn resize_parallel<C: std::ops::Deref<Target = [u8]>>(
    img: &image::ImageBuffer<image::Rgb<u8>, C>,
    w: u32,
    h: u32,
    support: f32,
    kernel: fn(f32) -> f32,
) -> image::ImageBuffer<image::Rgb<u8>, Vec<u8>> {
    if img.width() == w && img.height() == h {
        return image::ImageBuffer::from_raw(w, h, img.as_raw().to_vec()).unwrap();
    }
    let mid = resample_vertical_u8(
        img.as_raw(),
        img.width(),
        img.height(),
        h,
        filter_weights(img.height(), h, support, kernel),
    );
    let out = resample_horizontal_f32(&mid, img.width(), h, w, filter_weights(img.width(), w, support, kernel));
    image::ImageBuffer::from_raw(w, h, out).unwrap()
}

fn resize_triangle_parallel(
    img: &image::ImageBuffer<image::Rgb<u8>, &[u8]>,
    w: u32,
    h: u32,
) -> image::ImageBuffer<image::Rgb<u8>, Vec<u8>> {
    resize_parallel(img, w, h, 1.0, triangle_kernel)
}

impl FaceDetector for YuNet {
    fn detect(&self, image: &Rgb) -> Result<Vec<Detection>, EncodeError> {
        let timing = std::env::var_os("SHOEBOX_FACE_TIMING").is_some();
        let t_all = std::time::Instant::now();
        let s = 640usize;
        // Letterbox to 640x640, BGR (as the tract version does).
        let img = image::ImageBuffer::<image::Rgb<u8>, &[u8]>::from_raw(
            image.width,
            image.height,
            image.data.as_slice(),
        )
        .ok_or_else(|| err("image buffer does not match its size"))?;
        let scale = 640f32 / image.width.max(image.height) as f32;
        let (w, h) = (((image.width as f32 * scale).round() as u32).clamp(1, 640), ((image.height as f32 * scale).round() as u32).clamp(1, 640));
        let t_resize = std::time::Instant::now();
        let small = resize_triangle_parallel(&img, w, h);
        let t_tensor = t_resize.elapsed();
        let mut input = vec![0f32; 3 * s * s];
        for (x, y, p) in small.enumerate_pixels() {
            let i = y as usize * s + x as usize;
            input[i] = f32::from(p.0[2]); input[s * s + i] = f32::from(p.0[1]); input[2 * s * s + i] = f32::from(p.0[0]);
        }
        let t_pre = t_all.elapsed();
        let mut guard = self.pool.checkout().map_err(err)?;
        let outputs = guard.run(ort::inputs! { "input" => ort::value::Tensor::from_array(([1, 3, s, s], input)).map_err(err)? }).map_err(err)?;
        let t_run = t_all.elapsed() - t_pre;
        let mut faces = vec![];
        for (k, stride) in [8u32, 16, 32].into_iter().enumerate() {
            let cls = outputs[match k { 0 => "cls_8", 1 => "cls_16", _ => "cls_32" }].try_extract_tensor::<f32>().map_err(err)?;
            let obj = outputs[match k { 0 => "obj_8", 1 => "obj_16", _ => "obj_32" }].try_extract_tensor::<f32>().map_err(err)?;
            let bbox = outputs[match k { 0 => "bbox_8", 1 => "bbox_16", _ => "bbox_32" }].try_extract_tensor::<f32>().map_err(err)?;
            let kps = outputs[match k { 0 => "kps_8", 1 => "kps_16", _ => "kps_32" }].try_extract_tensor::<f32>().map_err(err)?;
            let (cls, obj, bbox, kps) = (cls.1, obj.1, bbox.1, kps.1);
            let cols = 640 / stride;
            let st = stride as f32;
            for idx in 0..cls.len() {
                let score = (cls[idx].clamp(0.0, 1.0) * obj[idx].clamp(0.0, 1.0)).sqrt();
                if score < MIN_SCORE { continue; }
                let (r, c) = ((idx as u32 / cols) as f32, (idx as u32 % cols) as f32);
                let b = &bbox[idx * 4..idx * 4 + 4];
                let (cx, cy) = ((c + b[0]) * st, (r + b[1]) * st);
                let (bw, bh) = (b[2].exp() * st, b[3].exp() * st);
                let kp = &kps[idx * 10..idx * 10 + 10];
                let mut landmarks = [[0f32; 2]; 5];
                for (j, l) in landmarks.iter_mut().enumerate() {
                    *l = [(kp[2 * j] + c) * st / scale, (kp[2 * j + 1] + r) * st / scale];
                }
                faces.push(Detection {
                    bbox: [(cx - bw / 2.0) / scale, (cy - bh / 2.0) / scale, (cx + bw / 2.0) / scale, (cy + bh / 2.0) / scale],
                    landmarks, score,
                });
            }
        }
        let out = nms(faces, 0.3);
        if timing {
            eprintln!(
                "yunet {}x{}: resize {:.1} ms, tensor {:.1} ms, run {:.1} ms, postprocess {:.1} ms, {} faces",
                image.width,
                image.height,
                t_tensor.as_secs_f64() * 1000.0,
                (t_pre - t_tensor).as_secs_f64() * 1000.0,
                t_run.as_secs_f64() * 1000.0,
                (t_all.elapsed() - t_pre - t_run).as_secs_f64() * 1000.0,
                out.len()
            );
        }
        Ok(out)
    }
}

pub struct AuraFace { pool: SessionPool }

impl AuraFace {
    pub fn load(path: &Path) -> Result<Self> { Ok(Self { pool: SessionPool::new(path.to_path_buf(), 1)? }) }
    pub fn with_pool(path: &Path, max: usize) -> Result<Self> { Ok(Self { pool: SessionPool::new(path.to_path_buf(), max)? }) }
    pub fn from_bytes(bytes: &[u8]) -> Result<Self> { Ok(Self { pool: SessionPool::from_bytes(bytes.to_vec(), 1)? }) }
}

impl FaceEmbedder for AuraFace {
    fn dims(&self) -> usize { 512 }
    fn embed(&self, image: &Rgb, landmarks: &[[f32; 2]; 5]) -> Result<Vec<f32>, EncodeError> {
        let face = warp(image, similarity(landmarks, &TEMPLATE), 112);
        let n = 112 * 112;
        let mut input = vec![0f32; 3 * n];
        for (i, px) in face.data.as_chunks::<3>().0.iter().enumerate() {
            for c in 0..3 { input[c * n + i] = f32::from(px[c]) / 255.0; }
        }
        let mut v = run(&self.pool, ort::inputs! { "data" => ort::value::Tensor::from_array(([1, 3, 112, 112], input)).map_err(err)? }, "1333")?;
        normalize(&mut v);
        Ok(v)
    }
}
