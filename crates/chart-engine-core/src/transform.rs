// /numichart/crates/chart-engine-core/src/transform.rs
// Numan Thabit 11.11.2025

use glam::Mat4;

/// Build an orthographic transform that maps the data rect into clip space [-1,1]^2.
/// Column-major 4x4 matrix suitable for WGSL `mat4x4<f32>`.
pub fn ortho_clip(xmin: f32, xmax: f32, ymin: f32, ymax: f32) -> [f32; 16] {
    // Prevent degenerate ranges.
    let dx = (xmax - xmin).max(1e-9);
    let dy = (ymax - ymin).max(1e-9);
    let sx = 2.0 / dx;
    let sy = 2.0 / dy;
    let tx = -(xmax + xmin) / dx;
    let ty = -(ymax + ymin) / dy;
    let m = Mat4::from_cols_array(&[
        sx, 0.0, 0.0, 0.0, 0.0, sy, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, tx, ty, 0.0, 1.0,
    ]);
    m.to_cols_array()
}
