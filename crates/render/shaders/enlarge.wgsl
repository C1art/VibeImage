// Follows `image.wgsl` in the same module.

// Catmull-Rom filtering, which doesn't show the grid of the pixels as bilinear filtering does and
// leaves an image at 100% as it is. Graphics cards differ in how precisely their samplers blend,
// so this reads the 16 pixels themselves.
@fragment
fn enlarge(input: VertexOutput) -> @location(0) vec4f {
    let position = input.uv * vec2f(textureDimensions(tile)) - 0.5;
    let pixel = vec2i(floor(position));
    let f = fract(position);
    let across = enlarging_weights(f.x);
    let down = enlarging_weights(f.y);
    let color = enlarged_row(pixel + vec2i(0, -1), across) * down.x
        + enlarged_row(pixel, across) * down.y
        + enlarged_row(pixel + vec2i(0, 1), across) * down.z
        + enlarged_row(pixel + vec2i(0, 2), across) * down.w;

    // The weights can overshoot at hard edges.
    let alpha = saturate(color.a);
    let rgb = clamp(color.rgb, vec3f(0.0), vec3f(alpha));
    return on_checkerboard(vec4f(rgb, alpha), input.position.xy);
}

fn enlarging_weights(f: f32) -> vec4f {
    return vec4f(
        f * (-0.5 + f * (1.0 - 0.5 * f)),
        1.0 + f * f * (-2.5 + 1.5 * f),
        f * (0.5 + f * (2.0 - 1.5 * f)),
        f * f * (-0.5 + 0.5 * f),
    );
}

fn enlarged_row(pixel: vec2i, weights: vec4f) -> vec4f {
    return pixel_at(pixel + vec2i(-1, 0)) * weights.x
        + pixel_at(pixel) * weights.y
        + pixel_at(pixel + vec2i(1, 0)) * weights.z
        + pixel_at(pixel + vec2i(2, 0)) * weights.w;
}

fn pixel_at(place: vec2i) -> vec4f {
    let last = vec2i(textureDimensions(tile)) - 1;
    return textureLoad(tile, clamp(place, vec2i(0), last), 0);
}
