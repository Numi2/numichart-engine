// /numichart/crates/chart-engine-core/src/lod.rs
// Numan Thabit 11.11.2025

use crate::geometry::build_minmax_vertical;
use crate::types::LineInstance;
use crate::types::Rgba;
use glam::Vec2;

/// Screen-space min/max binning by `xs` mapping into `width_px` columns given data x range.
/// Returns vectors of centers and min/max. NaNs are ignored.
pub fn bin_minmax_by_x(
    xs: &[f32],
    ys: &[f32],
    xmin: f32,
    xmax: f32,
    width_px: u32,
) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
    debug_assert_eq!(xs.len(), ys.len());
    let n_bins = width_px.max(1) as usize;
    let mut sum_x = vec![0.0f32; n_bins];
    let mut min_y = vec![f32::INFINITY; n_bins];
    let mut max_y = vec![f32::NEG_INFINITY; n_bins];
    let mut counts = vec![0u32; n_bins];

    let inv_dx = 1.0f32 / (xmax - xmin).max(1e-12);
    for i in 0..xs.len() {
        let x = xs[i];
        let y = ys[i];
        if !x.is_finite() || !y.is_finite() {
            continue;
        }
        let t = (x - xmin) * inv_dx;
        if t < 0.0 || t > 1.0 {
            continue;
        }
        // Use floor + clamp to avoid boundary bias and off-by-one at t=1.
        let mut ix_i = (t * n_bins as f32).floor() as i32;
        if ix_i >= n_bins as i32 {
            ix_i = n_bins as i32 - 1;
        }
        if ix_i < 0 {
            ix_i = 0;
        }
        let ix = ix_i as usize;
        let c = &mut counts[ix];
        sum_x[ix] += x;
        if y < min_y[ix] {
            min_y[ix] = y;
        }
        if y > max_y[ix] {
            max_y[ix] = y;
        }
        *c += 1;
    }

    // finalize centers and drop empty bins by writing NaN min/max
    let mut centers = vec![0.0f32; n_bins];
    for i in 0..n_bins {
        if counts[i] > 0 {
            centers[i] = sum_x[i] / counts[i] as f32;
        } else {
            min_y[i] = f32::NAN;
            max_y[i] = f32::NAN;
            centers[i] = xmin + (i as f32 + 0.5) * (xmax - xmin) / n_bins as f32;
        }
    }
    (centers, min_y, max_y)
}

/// Build an exact polyline, treating any non-finite sample as a break between segments.
/// Only consecutive finite samples produce segments; zero-length segments are culled.
pub fn build_polyline_exact(
    xs: &[f32],
    ys: &[f32],
    color: Rgba,
    thickness_px: f32,
    out: &mut Vec<LineInstance>,
) {
    let len = xs.len().min(ys.len());
    if len < 2 {
        return;
    }

    let rgba = color.to_array();
    let mut prev: Option<Vec2> = None;
    for idx in 0..len {
        let x = xs[idx];
        let y = ys[idx];
        if !x.is_finite() || !y.is_finite() {
            prev = None;
            continue;
        }
        let current = Vec2::new(x, y);
        if let Some(p0) = prev {
            if (current - p0).length_squared() > 0.0 {
                out.push(LineInstance {
                    p0: [p0.x, p0.y],
                    p1: [current.x, current.y],
                    rgba,
                    thickness_px,
                    _pad: [0.0; 3],
                });
            }
        }
        prev = Some(current);
    }
}

/// Heuristic LOD polyline builder.
/// If point_count <= 2*width_px: build exact polyline.
/// Else: build vertical min/max impulses with 1px thickness.
pub fn build_polyline_with_lod(
    xs: &[f32],
    ys: &[f32],
    x_range: (f32, f32),
    width_px: u32,
    color: Rgba,
    thickness_px: f32,
    out: &mut Vec<LineInstance>,
) {
    let n = xs.len().min(ys.len());
    if n == 0 {
        return;
    }
    let threshold = (2 * width_px as usize).max(16);
    if n <= threshold {
        build_polyline_exact(xs, ys, color, thickness_px, out);
    } else {
        let (xmin, xmax) = x_range;
        let (centers, ymin, ymax) = bin_minmax_by_x(xs, ys, xmin, xmax, width_px);
        // thin impulses for density
        build_minmax_vertical(&centers, &ymin, &ymax, color, 1.0, out);
    }
}
