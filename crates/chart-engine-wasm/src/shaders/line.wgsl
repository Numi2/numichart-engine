struct Globals {
  view: array<vec4<f32>, 4>,
  viewport_px: vec2<f32>,
  _pad0: vec2<f32>,
  bg_rgba: vec4<f32>
};
@group(0) @binding(0) var<uniform> globals: Globals;

struct VSOut {
  @builtin(position) pos: vec4<f32>,
  @location(0) color: vec4<f32>,
  @location(1) edge_dist: f32
};

struct Instance {
  p0: vec2<f32>,
  p1: vec2<f32>,
  rgba: vec4<f32>,
  thickness_px: f32,
  _pad: vec3<f32>
};

fn mat4_mul_vec4(m: array<vec4<f32>, 4>, v: vec4<f32>) -> vec4<f32> {
  return vec4<f32>(
    dot(m[0], v),
    dot(m[1], v),
    dot(m[2], v),
    dot(m[3], v),
  );
}

@vertex
fn vs_main(
  @builtin(vertex_index) vid: u32,
  @location(0) p0: vec2<f32>,
  @location(1) p1: vec2<f32>,
  @location(2) rgba: vec4<f32>,
  @location(3) thickness_px: f32
) -> VSOut {
  // Map world -> clip
  let P0 = mat4_mul_vec4(globals.view, vec4<f32>(p0, 0.0, 1.0));
  let P1 = mat4_mul_vec4(globals.view, vec4<f32>(p1, 0.0, 1.0));
  // Convert to screen px
  let s0 = 0.5 * (P0.xy / max(P0.w, 1e-6)) * globals.viewport_px + 0.5 * globals.viewport_px;
  let s1 = 0.5 * (P1.xy / max(P1.w, 1e-6)) * globals.viewport_px + 0.5 * globals.viewport_px;

  let delta = (s1 - s0);
  let len = max(length(delta), 1e-6);
  let dir = delta / len;
  let n = vec2<f32>(-dir.y, dir.x);
  let halfw = 0.5 * thickness_px;

  // 4 vertices arranged as triangle strip:
  // 0: -n at p0, 1: +n at p0, 2: -n at p1, 3: +n at p1
  var corner = vec2<f32>(0.0, 0.0);
  var ed: f32 = 0.0;
  if (vid == 0u) { corner = -n * halfw + s0; ed = -halfw; }
  if (vid == 1u) { corner =  n * halfw + s0; ed =  halfw; }
  if (vid == 2u) { corner = -n * halfw + s1; ed = -halfw; }
  if (vid == 3u) { corner =  n * halfw + s1; ed =  halfw; }

  // back to clip
  let uv = (corner / globals.viewport_px) * 2.0 - vec2<f32>(1.0,1.0);

  var out: VSOut;
  out.pos = vec4<f32>(uv, 0.0, 1.0);
  out.color = rgba;
  // Signed distance from center line in pixels for AA
  out.edge_dist = ed;
  return out;
}

@fragment
fn fs_main(in: VSOut) -> @location(0) vec4<f32> {
  // Screen-space AA: fade over ~1 px at the edge.
  let halfw = abs(in.edge_dist);
  let alpha = clamp(1.0 - smoothstep(0.5, 1.5, halfw), 0.0, 1.0);
  return vec4<f32>(in.color.rgb, in.color.a * alpha);
}
