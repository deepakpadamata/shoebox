//! The search models, run with ONNX Runtime (S1-09): the CLIP text and image encoders behind
//! [`shoebox_search::encoder`]'s traits.
//!
//! Model files live outside the binary (`cargo xtask models`, S1-08) and are loaded lazily.

pub mod ort;
pub mod files;
pub mod ocr;
pub mod reloading;

pub use ort::{AuraFace, ClipImage, ClipText, YuNet};
pub use ocr::PpOcr;
pub use reloading::Reloading;
