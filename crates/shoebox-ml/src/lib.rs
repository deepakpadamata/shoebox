//! The search models, run with `tract` (S1-09): the CLIP text and image encoders behind
//! [`shoebox_search::encoder`]'s traits.
//!
//! Model files live outside the binary (`cargo xtask models`, S1-08) and are loaded lazily.

pub mod clip;
#[cfg(feature = "ort")]
pub mod ort;
pub mod faces;
pub mod files;
pub mod ocr;
pub mod reloading;

#[cfg(feature = "ort")]
pub use ort::{AuraFace, ClipImage, ClipText, YuNet};
#[cfg(not(feature = "ort"))]
pub use clip::{ClipImage, ClipText};
#[cfg(not(feature = "ort"))]
pub use faces::{AuraFace, YuNet};
pub use ocr::PpOcr;
pub use reloading::Reloading;
