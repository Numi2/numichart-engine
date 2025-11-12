// /numichart/crates/chart-engine-core/src/types.rs
// Numan Thabit 11.11.2025

use bytemuck::{Pod, Zeroable};

/// RGBA color in linear space.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, Pod, Zeroable)]
pub struct Rgba {
    /// Red channel in linear [0, 1] space.
    pub r: f32,
    /// Green channel in linear [0, 1] space.
    pub g: f32,
    /// Blue channel in linear [0, 1] space.
    pub b: f32,
    /// Alpha channel in linear [0, 1] space.
    pub a: f32,
}

impl Rgba {
    /// Construct a new color from linear RGBA components.
    #[inline]
    pub const fn new(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }
    /// Convert the color to a `[f32; 4]` array in RGBA order.
    #[inline]
    pub const fn to_array(self) -> [f32; 4] {
        [self.r, self.g, self.b, self.a]
    }
}

/// Instance data for a thick line segment extruded in screen space to `thickness_px`.
/// p0 and p1 are world-space endpoints before view transform.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct LineInstance {
    /// First endpoint of the segment in world space.
    pub p0: [f32; 2],
    /// Second endpoint of the segment in world space.
    pub p1: [f32; 2],
    /// Segment color in linear RGBA space.
    pub rgba: [f32; 4],
    /// Thickness of the segment in screen pixels.
    pub thickness_px: f32,
    /// Padding to keep the struct 16-byte aligned; reserved for future use.
    pub _pad: [f32; 3],
}
