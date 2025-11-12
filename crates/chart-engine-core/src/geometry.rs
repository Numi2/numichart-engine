// /numichart/crates/chart-engine-core/src/geometry.rs
// Numan Thabit 11.11.2025

use crate::types::{LineInstance, Rgba};
use glam::Vec2;

/// Build per-segment instances for a polyline of points.
/// This is the 'exact' path without LOD. One instance per segment.
/// `points` are world-space positions. `thickness_px` is in screen pixels.
pub fn build_polyline_instances(
    points: &[Vec2],
    color: Rgba,
    thickness_px: f32,
    out: &mut Vec<LineInstance>,
) {
    if points.len() < 2 {
        return;
    }
    // Reserve an upper bound; actual pushed count may be smaller after filtering.
    out.reserve(points.len().saturating_sub(1));
    let rgba = color.to_array();
    for w in points.windows(2) {
        let a = w[0];
        let b = w[1];
        // Skip non-finite and zero-length segments to avoid degenerate shader paths.
        if !(a.x.is_finite() && a.y.is_finite() && b.x.is_finite() && b.y.is_finite()) {
            continue;
        }
        if (b - a).length_squared() == 0.0 {
            continue;
        }
        out.push(LineInstance {
            p0: [a.x, a.y],
            p1: [b.x, b.y],
            rgba,
            thickness_px,
            _pad: [0.0; 3],
        });
    }
}

/// Build vertical min/max 'impulse' instances for LOD bins centered at `xs_center`.
/// Each instance spans (x_center, y_min) to (x_center, y_max) with thin thickness_px.
/// length(xs_center) must equal length(ys_min) and length(ys_max).
pub fn build_minmax_vertical(
    xs_center: &[f32],
    ys_min: &[f32],
    ys_max: &[f32],
    color: Rgba,
    thickness_px: f32,
    out: &mut Vec<LineInstance>,
) {
    assert_eq!(xs_center.len(), ys_min.len());
    assert_eq!(xs_center.len(), ys_max.len());
    let rgba = color.to_array();
    out.reserve(xs_center.len());
    for i in 0..xs_center.len() {
        let x = xs_center[i];
        let y0 = ys_min[i];
        let y1 = ys_max[i];
        if x.is_finite() && y0.is_finite() && y1.is_finite() {
            out.push(LineInstance {
                p0: [x, y0],
                p1: [x, y1],
                rgba,
                thickness_px,
                _pad: [0.0; 3],
            });
        }
    }
}
