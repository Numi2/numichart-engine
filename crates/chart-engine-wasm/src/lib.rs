#[cfg(not(target_arch = "wasm32"))]
compile_error!("chart-engine-wasm crate must be built for the wasm32-unknown-unknown target");

#[cfg(target_arch = "wasm32")]
mod wasm_impl;

#[cfg(target_arch = "wasm32")]
pub use wasm_impl::*;
