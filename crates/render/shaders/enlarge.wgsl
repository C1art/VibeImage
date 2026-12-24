// Follows `image.wgsl` in the same module.

// Catmull-Rom filtering, which doesn't show the grid of the pixels as bilinear filtering does and
// leaves an image at 100% as it is. The two middle pixels of each axis share one filtered sample,
// so 9 samples cover all 16 pixels.
@fragment
fn enlarge(input: VertexOutput) -> @location(0) vec4f {
    let size = vec2f(textureDimensions(tile));
    let position = input.uv * size;
    let before = floor(position - 0.5) + 0.5;
    let f = position - before;

    let w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
    let w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
    let w2 = f * (0.5 + f * (2.0 - 1.5 * f));
    let w3 = f * f * (-0.5 + 0.5 * f);
    let middle = w1 + w2;

    // Left to right, and top to bottom.
    let start = (before - 1.0) / size;
    let center = (before + w2 / middle) / size;
    let end = (before + 2.0) / size;
    let x = vec3f(start.x, center.x, end.x);
    let weights = vec3f(w0.x, middle.x, w3.x);
    let color = enlarged_row(x, start.y, weights) * w0.y
        + enlarged_row(x, center.y, weights) * middle.y
        + enlarged_row(x, end.y, weights) * w3.y;

    // The weights can overshoot at hard edges.
    let alpha = saturate(color.a);
    let rgb = clamp(color.rgb, vec3f(0.0), vec3f(alpha));
    return on_checkerboard(vec4f(rgb, alpha), input.position.xy);
}

fn enlarged_row(x: vec3f, y: f32, weights: vec3f) -> vec4f {
    return textureSampleLevel(tile, smooth_sampler, vec2f(x.x, y), 0.0) * weights.x
        + textureSampleLevel(tile, smooth_sampler, vec2f(x.y, y), 0.0) * weights.y
        + textureSampleLevel(tile, smooth_sampler, vec2f(x.z, y), 0.0) * weights.z;
}
