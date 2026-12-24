struct View {
    axis_x: vec2f,
    axis_y: vec2f,
    origin: vec2f,
    checker_size: f32,
    sharp: u32,
    checker_light: vec4f,
    checker_dark: vec4f,
}

@group(0) @binding(0) var<uniform> view: View;
@group(0) @binding(1) var smooth_sampler: sampler;
@group(0) @binding(2) var sharp_sampler: sampler;
@group(1) @binding(0) var tile: texture_2d<f32>;

struct VertexOutput {
    @builtin(position) position: vec4f,
    @location(0) uv: vec2f,
}

@vertex
fn vertex(
    @builtin(vertex_index) index: u32,
    @location(0) image_rect: vec4f,
    @location(1) uv_rect: vec4f,
) -> VertexOutput {
    let corner = vec2f(f32(index & 1u), f32(index >> 1u));
    let image = mix(image_rect.xy, image_rect.zw, corner);
    var output: VertexOutput;
    output.position = vec4f(view.axis_x * image.x + view.axis_y * image.y + view.origin, 0.0, 1.0);
    output.uv = mix(uv_rect.xy, uv_rect.zw, corner);
    return output;
}

// Keeps zoomed-out images crisp; plain trilinear filtering looks soft between mip levels.
const SMOOTH_LOD_BIAS: f32 = -0.5;

@fragment
fn fragment(input: VertexOutput) -> @location(0) vec4f {
    let smoothed = textureSampleBias(tile, smooth_sampler, input.uv, SMOOTH_LOD_BIAS);
    let sharpened = textureSampleLevel(tile, sharp_sampler, input.uv, 0.0);
    let color = select(smoothed, sharpened, view.sharp != 0u);
    return on_checkerboard(color, input.position.xy);
}

fn on_checkerboard(color: vec4f, position: vec2f) -> vec4f {
    let cell = vec2u(position / view.checker_size);
    let checker = select(view.checker_light, view.checker_dark, ((cell.x + cell.y) & 1u) == 1u);
    return vec4f(color.rgb + checker.rgb * (1.0 - color.a), 1.0);
}
