// /numichart/crates/chart-engine-core/src/lib.rs
// Numan Thabit 11.11.2025
//! Core geometry, transforms, and level-of-detail helpers for the NumiCHART
//! rendering engine. Shared between native and WebAssembly front-ends.
#![deny(missing_docs)]

mod geometry;
mod lod;
mod transform;
mod types;

pub use geometry::*;
pub use lod::*;
pub use transform::*;
pub use types::*;
