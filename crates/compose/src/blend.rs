use document::BlendMode;

/// Color with premultiplied alpha; every channel ranges from 0 to 1.
pub(crate) type Premultiplied = [f32; 4];

pub(crate) fn premultiply([r, g, b, a]: [u8; 4]) -> Premultiplied {
    let alpha = f32::from(a) / 255.0;
    let scale = alpha / 255.0;
    [
        f32::from(r) * scale,
        f32::from(g) * scale,
        f32::from(b) * scale,
        alpha,
    ]
}

pub(crate) fn unpremultiply([r, g, b, a]: Premultiplied) -> [u8; 4] {
    if a <= 0.0 {
        return [0; 4];
    }
    let to_byte = |value: f32| (value * 255.0 + 0.5) as u8;
    [to_byte(r / a), to_byte(g / a), to_byte(b / a), to_byte(a)]
}

/// Puts `top` over `bottom` as defined by the W3C compositing specification.
pub(crate) fn blend(mode: BlendMode, bottom: Premultiplied, top: Premultiplied) -> Premultiplied {
    let (bottom_alpha, top_alpha) = (bottom[3], top[3]);
    if top_alpha <= 0.0 {
        return bottom;
    }
    let uncovered = 1.0 - top_alpha;
    let mut result = [0.0; 4];
    result[3] = top_alpha + bottom_alpha * uncovered;
    for channel in 0..3 {
        let (cb, cs) = (bottom[channel], top[channel]);
        result[channel] = match mode {
            BlendMode::Normal => cs + cb * uncovered,
            BlendMode::Multiply => cs * (1.0 - bottom_alpha) + cb * uncovered + cs * cb,
            BlendMode::Screen => cs + cb - cs * cb,
            BlendMode::Darken => {
                cs * (1.0 - bottom_alpha) + cb * uncovered + (cs * bottom_alpha).min(cb * top_alpha)
            }
            BlendMode::Lighten => {
                cs * (1.0 - bottom_alpha) + cb * uncovered + (cs * bottom_alpha).max(cb * top_alpha)
            }
            BlendMode::Overlay => {
                let mixed = if 2.0 * cb <= bottom_alpha {
                    2.0 * cs * cb
                } else {
                    top_alpha * bottom_alpha - 2.0 * (bottom_alpha - cb) * (top_alpha - cs)
                };
                cs * (1.0 - bottom_alpha) + cb * uncovered + mixed
            }
        };
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opaque(mode: BlendMode, bottom: u8, top: u8) -> u8 {
        let gray = |value| premultiply([value, value, value, 255]);
        unpremultiply(blend(mode, gray(bottom), gray(top)))[0]
    }

    #[test]
    fn opaque_blend_modes_match_their_definitions() {
        assert_eq!(opaque(BlendMode::Normal, 100, 200), 200);
        assert_eq!(opaque(BlendMode::Multiply, 100, 200), 78);
        assert_eq!(opaque(BlendMode::Screen, 100, 200), 222);
        assert_eq!(opaque(BlendMode::Overlay, 100, 200), 157);
        assert_eq!(opaque(BlendMode::Overlay, 200, 100), 188);
        assert_eq!(opaque(BlendMode::Darken, 100, 200), 100);
        assert_eq!(opaque(BlendMode::Lighten, 100, 200), 200);
    }

    #[test]
    fn every_mode_keeps_the_top_color_over_nothing() {
        let top = [200, 100, 50, 128];
        for mode in BlendMode::ALL {
            let result = unpremultiply(blend(mode, [0.0; 4], premultiply(top)));
            assert_eq!(result, top, "{mode:?}");
        }
    }

    #[test]
    fn premultiplying_is_reversible() {
        for alpha in 1..=255 {
            for value in 0..=255 {
                let color = [value, 255 - value, value / 2, alpha];
                assert_eq!(unpremultiply(premultiply(color)), color);
            }
        }
    }
}
