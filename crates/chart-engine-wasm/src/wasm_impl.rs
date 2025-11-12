// /numichart/crates/chart-engine-wasm/src/lib.rs
// Numan Thabit 11.11.2025

use std::collections::BTreeMap;
use wasm_bindgen::prelude::*;

use web_sys::{HtmlCanvasElement, OffscreenCanvas};
use wgpu::{Device, Instance, Queue, SurfaceConfiguration};

use console_error_panic_hook;

use chart_engine_core::{
    build_polyline_exact, build_polyline_with_lod, ortho_clip, LineInstance, Rgba,
};

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Globals {
    view: [[f32; 4]; 4],   // mat4
    viewport_px: [f32; 2], // width,height
    // std140/WGSL layout requires the next vec4 to be 16-byte aligned.
    // Insert padding to place bg_rgba at offset 80 bytes (after 64 + 8 + 8).
    _pad0: [f32; 2],
    bg_rgba: [f32; 4],
}

#[wasm_bindgen]
pub struct ChartEngine {
    _instance: Instance,
    device: Device,
    queue: Queue,
    surface: wgpu::Surface<'static>,
    config: SurfaceConfiguration,

    // pipelines
    line_pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    uniform_bind: wgpu::BindGroup,

    // geometry buffers
    line_vbuf: wgpu::Buffer,
    line_vbuf_bytes: u64,
    line_draws: Vec<DrawCmd>,

    // cpu staging
    line_instances: Vec<LineInstance>,

    // 4-byte aligned staging arena for zero-copy JS writes
    arena: Vec<u32>,

    // series data
    line_series: BTreeMap<u32, LineSeries>,

    // view state
    view_mat: [f32; 16],
    bg_rgba: [f32; 4],
}

#[derive(Clone)]
struct LineSeries {
    color: [f32; 4],
    thickness_px: f32,
    xs: Vec<f32>,
    ys: Vec<f32>,
    xrange: (f32, f32),
    yrange: (f32, f32),
    use_lod: bool,
}

#[derive(Clone, Copy)]
struct DrawCmd {
    first: u32,
    count: u32,
}

enum CanvasTarget {
    Html(HtmlCanvasElement),
    Off(OffscreenCanvas),
}

fn err_to_js<E: core::fmt::Display>(e: E) -> JsValue {
    js_sys::Error::new(&e.to_string()).into()
}

fn make_pipeline(
    device: &Device,
    format: wgpu::TextureFormat,
    bind_layout: &wgpu::BindGroupLayout,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("line.wgsl"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/line.wgsl").into()),
    });

    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("pipeline_layout"),
        bind_group_layouts: &[bind_layout],
        push_constant_ranges: &[],
    });

    let vbuf_layout = wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<LineInstance>() as u64,
        step_mode: wgpu::VertexStepMode::Instance,
        attributes: &[
            wgpu::VertexAttribute {
                offset: 0,
                shader_location: 0,
                format: wgpu::VertexFormat::Float32x2,
            },
            wgpu::VertexAttribute {
                offset: 8,
                shader_location: 1,
                format: wgpu::VertexFormat::Float32x2,
            },
            wgpu::VertexAttribute {
                offset: 16,
                shader_location: 2,
                format: wgpu::VertexFormat::Float32x4,
            },
            wgpu::VertexAttribute {
                offset: 32,
                shader_location: 3,
                format: wgpu::VertexFormat::Float32,
            },
        ],
    };

    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("line_pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            buffers: &[vbuf_layout],
            compilation_options: Default::default(),
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip, // 4 verts per instance
            strip_index_format: None,
            cull_mode: None,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
            front_face: wgpu::FrontFace::Ccw,
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState {
            count: 1,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: Default::default(),
        }),
        multiview: None,
        cache: None,
    })
}

async fn init_common(
    canvas_target: CanvasTarget,
    width: u32,
    height: u32,
) -> Result<ChartEngine, JsValue> {
    console_error_panic_hook::set_once();

    let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
        backends: wgpu::Backends::BROWSER_WEBGPU,
        ..Default::default()
    });

    let surface: wgpu::Surface<'static> = match canvas_target {
        CanvasTarget::Html(canvas) => instance
            .create_surface(wgpu::SurfaceTarget::Canvas(canvas))
            .map_err(err_to_js)?,
        CanvasTarget::Off(canvas) => instance
            .create_surface(wgpu::SurfaceTarget::OffscreenCanvas(canvas))
            .map_err(err_to_js)?,
    };

    let adapter = instance
        .request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: Some(&surface),
        })
        .await
        .map_err(|e| js_sys::Error::new(&format!("No adapter: {}", e)))?;

    // Request device with portable limits that still allow large uploads.
    // Create minimal limits using default() and only set what we need.
    // This avoids deprecated fields like maxInterStageShaderComponents that browsers don't recognize.
    let adapter_limits = adapter.limits();
    
    // Start with default limits (minimal, browser-compatible) and only override what we need
    let mut required_limits = wgpu::Limits::default();
    // Ensure minimum buffer sizes for large uploads, but cap at adapter limits
    required_limits.max_storage_buffer_binding_size = (64u32 << 20)
        .min(adapter_limits.max_storage_buffer_binding_size);
    required_limits.max_buffer_size = (256u64 << 20)
        .min(adapter_limits.max_buffer_size);

    let (device, queue) = adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("device"),
            required_features: wgpu::Features::empty(),
            required_limits,
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: Default::default(),
            trace: Default::default(),
        })
        .await
        .map_err(err_to_js)?;

    let caps = surface.get_capabilities(&adapter);
    let format = caps
        .formats
        .iter()
        .copied()
        .find(|f| f.is_srgb())
        .unwrap_or(caps.formats[0]);

    let config = wgpu::SurfaceConfiguration {
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
        format,
        width,
        height,
        present_mode: wgpu::PresentMode::Fifo, // consistent frame pacing
        alpha_mode: caps.alpha_modes[0],
        view_formats: vec![],
        desired_maximum_frame_latency: 2,
    };
    surface.configure(&device, &config);

    // uniforms
    let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("uniforms"),
        size: std::mem::size_of::<Globals>() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("ubo_layout"),
        entries: &[wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    });

    let uniform_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("ubo_bind"),
        layout: &bind_layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform_buf.as_entire_binding(),
        }],
    });

    // pipeline and buffers
    let line_pipeline = make_pipeline(&device, format, &bind_layout);
    let line_vbuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("line_instances"),
        size: 16 << 20, // 16 MB initial
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });

    let view_mat = ortho_clip(0.0, width as f32, 0.0, height as f32);
    let bg_rgba = [0.0, 0.0, 0.0, 1.0];
    let globals = Globals {
        view: to_mat4(view_mat),
        viewport_px: [width as f32, height as f32],
        _pad0: [0.0, 0.0],
        bg_rgba,
    };
    queue.write_buffer(&uniform_buf, 0, bytemuck::bytes_of(&globals));

    Ok(ChartEngine {
        _instance: instance,
        device,
        queue,
        surface,
        config,
        line_pipeline,
        uniform_buf,
        uniform_bind,
        line_vbuf,
        line_vbuf_bytes: 16 << 20,
        line_draws: Vec::new(),
        line_instances: Vec::new(),
        arena: Vec::with_capacity(4096),
        line_series: BTreeMap::new(),
        view_mat,
        bg_rgba,
    })
}

// Convert column-major [f32; 16] to row-major [[f32; 4]; 4]
// The input is column-major (from ortho_clip), but we need to store it
// in a way that when serialized by bytemuck, it matches WGSL's mat4x4<f32>
// column-major expectation in std140 layout.
fn to_mat4(flat: [f32; 16]) -> [[f32; 4]; 4] {
    // flat is column-major: [col0, col1, col2, col3] where each col is 4 elements
    // We need to transpose to row-major for Rust, but when serialized,
    // bytemuck will write rows sequentially, which WGSL expects as columns.
    // Actually, WGSL mat4x4<f32> in std140 expects columns, so we need to
    // store columns in the Rust array. Let's store it column-wise.
    [
        [flat[0], flat[4], flat[8], flat[12]],  // Column 0 -> Row 0
        [flat[1], flat[5], flat[9], flat[13]],  // Column 1 -> Row 1
        [flat[2], flat[6], flat[10], flat[14]], // Column 2 -> Row 2
        [flat[3], flat[7], flat[11], flat[15]],  // Column 3 -> Row 3
    ]
}

#[wasm_bindgen]
pub async fn new_from_canvas(canvas: HtmlCanvasElement) -> Result<ChartEngine, JsValue> {
    let w = canvas.width();
    let h = canvas.height();
    init_common(CanvasTarget::Html(canvas), w, h).await
}

#[wasm_bindgen]
pub async fn new_from_offscreen(
    canvas: OffscreenCanvas,
    width: u32,
    height: u32,
) -> Result<ChartEngine, JsValue> {
    init_common(CanvasTarget::Off(canvas), width, height).await
}

#[wasm_bindgen]
impl ChartEngine {
    /// Set background color.
    pub fn set_background(&mut self, r: f32, g: f32, b: f32, a: f32) {
        self.bg_rgba = [r, g, b, a];
        self.write_globals();
    }

    /// Set view rectangle in world space. Triggers LOD rebuild.
    pub fn set_view_rect(&mut self, xmin: f32, xmax: f32, ymin: f32, ymax: f32) {
        self.view_mat = ortho_clip(xmin, xmax, ymin, ymax);
        self.write_globals();
        self.rebuild_instances();
    }

    /// Directly set view matrix.
    pub fn set_view_matrix(&mut self, m: &[f32]) {
        assert_eq!(m.len(), 16);
        self.view_mat.copy_from_slice(m);
        self.write_globals();
    }

    /// Legacy per-series upsert (kept for convenience).
    pub fn upsert_line_series(
        &mut self,
        id: u32,
        xs: &[f32],
        ys: &[f32],
        r: f32,
        g: f32,
        b: f32,
        a: f32,
        thickness_px: f32,
    ) {
        let n = xs.len().min(ys.len());
        if n == 0 {
            return;
        }

        let (mut xmin, mut xmax) = (f32::INFINITY, f32::NEG_INFINITY);
        let (mut ymin, mut ymax) = (f32::INFINITY, f32::NEG_INFINITY);
        let mut has_breaks = false;
        let mut finite_pairs = 0usize;
        for i in 0..n {
            let x = xs[i];
            let y = ys[i];
            if !x.is_finite() || !y.is_finite() {
                has_breaks = true;
                continue;
            }
            finite_pairs += 1;
            xmin = xmin.min(x);
            xmax = xmax.max(x);
            ymin = ymin.min(y);
            ymax = ymax.max(y);
        }
        if finite_pairs < 2 {
            self.line_series.remove(&id);
            self.rebuild_instances();
            return;
        }
        if xmin == f32::INFINITY {
            xmin = 0.0;
            xmax = 1.0;
            ymin = 0.0;
            ymax = 1.0;
        }

        let series = LineSeries {
            color: [r, g, b, a],
            thickness_px,
            xs: xs[..n].to_vec(),
            ys: ys[..n].to_vec(),
            xrange: (xmin, xmax),
            yrange: (ymin, ymax),
            use_lod: !has_breaks,
        };
        self.line_series.insert(id, series);
        self.rebuild_instances();
    }

    pub fn remove_line_series(&mut self, id: u32) {
        self.line_series.remove(&id);
        self.rebuild_instances();
    }

    pub fn clear(&mut self) {
        self.line_series.clear();
        self.line_instances.clear();
        self.line_draws.clear();
        self.queue.write_buffer(&self.line_vbuf, 0, &[]);
    }

    /// Returns aggregated data bounds across all active line series.
    /// Result is `[xmin, xmax, ymin, ymax]` in world coordinates.
    /// Returns an empty array when no series are registered.
    pub fn data_bounds(&self) -> Vec<f32> {
        let mut xmin = f32::INFINITY;
        let mut xmax = f32::NEG_INFINITY;
        let mut ymin = f32::INFINITY;
        let mut ymax = f32::NEG_INFINITY;

        for series in self.line_series.values() {
            xmin = xmin.min(series.xrange.0);
            xmax = xmax.max(series.xrange.1);
            ymin = ymin.min(series.yrange.0);
            ymax = ymax.max(series.yrange.1);
        }

        if xmin == f32::INFINITY {
            Vec::new()
        } else {
            vec![xmin, xmax, ymin, ymax]
        }
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.write_globals();
        self.rebuild_instances();
    }

    fn write_globals(&self) {
        let g = Globals {
            view: to_mat4(self.view_mat),
            viewport_px: [self.config.width as f32, self.config.height as f32],
            _pad0: [0.0, 0.0],
            bg_rgba: self.bg_rgba,
        };
        self.queue
            .write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&g));
    }

    fn rebuild_instances(&mut self) {
        // Compact all series into a single instances vector.
        self.line_instances.clear();
        self.line_draws.clear();
        let width_px = self.config.width;

        for s in self.line_series.values() {
            let start = self.line_instances.len();
            let color = Rgba::new(s.color[0], s.color[1], s.color[2], s.color[3]);
            if s.use_lod {
                build_polyline_with_lod(
                    &s.xs,
                    &s.ys,
                    s.xrange,
                    width_px,
                    color,
                    s.thickness_px,
                    &mut self.line_instances,
                );
            } else {
                build_polyline_exact(
                    &s.xs,
                    &s.ys,
                    color,
                    s.thickness_px,
                    &mut self.line_instances,
                );
            }
            let end = self.line_instances.len();
            if end > start {
                self.line_draws.push(DrawCmd {
                    first: start as u32,
                    count: (end - start) as u32,
                });
            }
        }

        // Upload once
        let bytes = bytemuck::cast_slice::<LineInstance, u8>(&self.line_instances);
        if self.line_vbuf_bytes < bytes.len() as u64 {
            let new_size = (bytes.len() as u64).next_power_of_two().max(16 << 20);
            self.line_vbuf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("line_instances_resized"),
                size: new_size,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.line_vbuf_bytes = new_size;
        }
        self.queue.write_buffer(&self.line_vbuf, 0, bytes);
    }

    pub fn render(&mut self) -> Result<(), JsValue> {
        let frame = match self.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(e) => {
                match e {
                    wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated => {
                        // Reconfigure the surface and try next frame.
                        self.surface.configure(&self.device, &self.config);
                        return Ok(());
                    }
                    wgpu::SurfaceError::Timeout => {
                        // Skip this frame; will succeed next frame.
                        return Ok(());
                    }
                    wgpu::SurfaceError::OutOfMemory => {
                        return Err(err_to_js("Surface out of memory"))
                    }
                    wgpu::SurfaceError::Other => {
                        return Err(err_to_js("Surface error: Other"))
                    }
                }
            }
        };
        let view = frame.texture.create_view(&Default::default());

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("encoder"),
            });

        {
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("render"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: self.bg_rgba[0] as f64,
                            g: self.bg_rgba[1] as f64,
                            b: self.bg_rgba[2] as f64,
                            a: self.bg_rgba[3] as f64,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            rpass.set_pipeline(&self.line_pipeline);
            rpass.set_bind_group(0, &self.uniform_bind, &[]);
            rpass.set_vertex_buffer(0, self.line_vbuf.slice(..));
            for d in &self.line_draws {
                rpass.draw(0..4, d.first..(d.first + d.count));
            }
        }

        self.queue.submit(Some(encoder.finish()));
        frame.present();
        Ok(())
    }

    // ===== Zero-copy staging arena (4-byte aligned) =====
    // Contract:
    // - Call `arena_reserve_bytes(min)` BEFORE calling `arena_ptr()` to obtain a stable pointer.
    // - Do not call APIs that may resize the arena (including `arena_reserve_bytes`) between taking the pointer
    //   and calling `ingest_packed_from_arena`, otherwise the pointer may be invalidated.
    // - After writing, call `ingest_packed_from_arena(bytes_used, replace_all)` (or `frame_submit_from_arena`) to parse and commit.
    // This enables JS to perform zero-copy writes directly into wasm memory with 4-byte alignment.

    /// Ensure the internal arena has at least `min_bytes` capacity.
    #[wasm_bindgen]
    pub fn arena_reserve_bytes(&mut self, min_bytes: u32) {
        let words = ((min_bytes as usize) + 3) / 4;
        if self.arena.len() < words {
            let mut new_len = self.arena.len().max(4096);
            while new_len < words {
                new_len *= 2;
            }
            self.arena.resize(new_len, 0);
        }
    }

    /// Pointer to the start of the arena buffer in wasm memory. 4-byte aligned.
    #[wasm_bindgen]
    pub fn arena_ptr(&mut self) -> *mut u8 {
        self.arena.as_mut_ptr() as *mut u8
    }

    /// Arena capacity in bytes.
    #[wasm_bindgen]
    pub fn arena_capacity_bytes(&self) -> u32 {
        (self.arena.len() as u32) * 4
    }

    /// Parse packed batch already written into the arena. `used_bytes` must be <= capacity and multiple of 4.
    /// If `replace_all` is true, clears existing series before upserts.
    #[wasm_bindgen]
    pub fn ingest_packed_from_arena(
        &mut self,
        used_bytes: u32,
        replace_all: bool,
    ) -> Result<(), JsValue> {
        let used_words = (used_bytes as usize) / 4;
        if (used_bytes as usize) % 4 != 0 {
            return Err(err_to_js("used_bytes not multiple of 4"));
        }
        if used_words > self.arena.len() {
            return Err(err_to_js("used_bytes exceeds arena capacity"));
        }
        let words = &self.arena[..used_words];
        let (replace_flag, parsed_series) = Self::decode_packed_words(words)?;
        if replace_all || replace_flag {
            self.line_series.clear();
        }
        for (id, series) in parsed_series {
            self.line_series.insert(id, series);
        }
        self.rebuild_instances();
        Ok(())
    }

    /// Convenience: parse packed bytes passed from JS (causes one copy into wasm), then rebuild.
    #[wasm_bindgen]
    pub fn ingest_packed_bytes(&mut self, bytes: &[u8], replace_all: bool) -> Result<(), JsValue> {
        let (replace_flag, parsed_series) = Self::decode_packed_from_u8(bytes)?;
        if replace_all || replace_flag {
            self.line_series.clear();
        }
        for (id, series) in parsed_series {
            self.line_series.insert(id, series);
        }
        self.rebuild_instances();
        Ok(())
    }

    /// One-call submit: set view, parse packed batch from arena, rebuild GPU buffers, render.
    #[wasm_bindgen]
    pub fn frame_submit_from_arena(
        &mut self,
        xmin: f32,
        xmax: f32,
        ymin: f32,
        ymax: f32,
        used_bytes: u32,
        replace_all: bool,
    ) -> Result<(), JsValue> {
        self.view_mat = ortho_clip(xmin, xmax, ymin, ymax);
        self.write_globals();
        self.ingest_packed_from_arena(used_bytes, replace_all)?;
        self.render()
    }

    /// One-call submit with bytes parameter.
    #[wasm_bindgen]
    pub fn frame_submit_bytes(
        &mut self,
        bytes: &[u8],
        xmin: f32,
        xmax: f32,
        ymin: f32,
        ymax: f32,
        replace_all: bool,
    ) -> Result<(), JsValue> {
        self.view_mat = ortho_clip(xmin, xmax, ymin, ymax);
        self.write_globals();
        self.ingest_packed_bytes(bytes, replace_all)?;
        self.render()
    }
}

impl ChartEngine {
    /// Decode packed series from an arbitrary u8 slice (handles unaligned memory).
    /// Copies into a temporary Vec<u32> to satisfy alignment, then delegates to words decoder.
    fn decode_packed_from_u8(bytes: &[u8]) -> Result<(bool, Vec<(u32, LineSeries)>), JsValue> {
        if bytes.len() % 4 != 0 {
            return Err(err_to_js("bytes length not multiple of 4"));
        }
        let mut words = Vec::<u32>::with_capacity(bytes.len() / 4);
        let mut i = 0usize;
        while i < bytes.len() {
            let v = u32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
            words.push(v);
            i += 4;
        }
        Self::decode_packed_words(&words)
    }

    // Packed binary format "NCE1" (little-endian)
    // This format is produced by JavaScript's packSeries() function and consumed here.
    //
    // Header (4 u32 words):
    //   magic = 0x3145434E ('N''C''E''1'), flags, series_count, reserved
    // Then per-series (for each non-empty series):
    //   id(u32), n(u32), color rgba (4*f32), thickness_px(f32), xs[n]*f32, ys[n]*f32
    //
    // Note: JavaScript TypedArrays are always little-endian, and bytemuck::try_cast_slice
    // on little-endian systems correctly interprets the bytes without additional conversion.
    // Empty series (n=0) are filtered out by packSeries() before transmission.
    fn decode_packed_words(words: &[u32]) -> Result<(bool, Vec<(u32, LineSeries)>), JsValue> {
        const MAGIC: u32 = 0x3145_434Eu32; // 'N''C''E''1' little-endian
        let mut i = 0usize;
        // JavaScript TypedArrays are always little-endian, and bytemuck::try_cast_slice
        // on little-endian systems correctly interprets the bytes.
        // We use the values directly without endian conversion.
        let next_u32 = |i: &mut usize, words: &[u32]| -> Result<u32, JsValue> {
            if *i >= words.len() {
                return Err(err_to_js("unexpected EOF"));
            }
            let v = words[*i];
            *i += 1;
            Ok(v)
        };
        let next_f32 = |i: &mut usize, words: &[u32]| -> Result<f32, JsValue> {
            let v = next_u32(i, words)?;
            Ok(f32::from_bits(v))
        };

        if words.len() < 4 {
            return Err(err_to_js("buffer too small"));
        }
        let magic = next_u32(&mut i, words)?;
        if magic != MAGIC {
            return Err(err_to_js("bad magic, expected NCE1"));
        }
        let flags = next_u32(&mut i, words)?;
        let series_count = next_u32(&mut i, words)? as usize;
        let _reserved = next_u32(&mut i, words)?;
        let replace = (flags & 1) != 0;
        let mut parsed = Vec::with_capacity(series_count);

        for _ in 0..series_count {
            let id = next_u32(&mut i, words)?;
            let n = next_u32(&mut i, words)? as usize;
            let r = next_f32(&mut i, words)?;
            let g = next_f32(&mut i, words)?;
            let b = next_f32(&mut i, words)?;
            let a = next_f32(&mut i, words)?;
            let thickness = next_f32(&mut i, words)?;

            if i + n > words.len() {
                return Err(err_to_js("xs out of range"));
            }
            let xs_u32 = &words[i..i + n];
            i += n;
            if i + n > words.len() {
                return Err(err_to_js("ys out of range"));
            }
            let ys_u32 = &words[i..i + n];
            i += n;

            let xs: &[f32] = bytemuck::cast_slice(xs_u32);
            let ys: &[f32] = bytemuck::cast_slice(ys_u32);

            let mut xmin = f32::INFINITY;
            let mut xmax = f32::NEG_INFINITY;
            let mut ymin = f32::INFINITY;
            let mut ymax = f32::NEG_INFINITY;
            let mut has_breaks = false;
            let mut finite_pairs = 0usize;
            for j in 0..n {
                let x = xs[j];
                let y = ys[j];
                if !x.is_finite() || !y.is_finite() {
                    has_breaks = true;
                    continue;
                }
                finite_pairs += 1;
                if x < xmin {
                    xmin = x;
                }
                if x > xmax {
                    xmax = x;
                }
                if y < ymin {
                    ymin = y;
                }
                if y > ymax {
                    ymax = y;
                }
            }
            if finite_pairs < 2 {
                continue;
            }
            if xmin == f32::INFINITY {
                xmin = 0.0;
                xmax = 1.0;
                ymin = 0.0;
                ymax = 1.0;
            }

            let mut xs_vec = Vec::with_capacity(n);
            xs_vec.extend_from_slice(xs);
            let mut ys_vec = Vec::with_capacity(n);
            ys_vec.extend_from_slice(ys);
            let series = LineSeries {
                color: [r, g, b, a],
                thickness_px: thickness,
                xs: xs_vec,
                ys: ys_vec,
                xrange: (xmin, xmax),
                yrange: (ymin, ymax),
                use_lod: !has_breaks,
            };
            parsed.push((id, series));
        }
        Ok((replace, parsed))
    }
}
