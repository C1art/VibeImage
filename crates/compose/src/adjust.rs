use document::Adjustments;
use pixels::PixelBuffer;
use rayon::prelude::*;

const PIXELS_PER_JOB: usize = 1 << 15;

/// Changes that treat each channel on its own, precomputed for all byte values.
struct ChannelTables([[f32; 256]; 3]);

impl ChannelTables {
    fn new(adjustments: &Adjustments) -> Self {
        let warmth = adjustments.temperature * 0.3;
        let magenta = adjustments.tint * 0.2;
        let gains = [
            1.0 + warmth + magenta * 0.5,
            1.0 - magenta,
            1.0 - warmth + magenta * 0.5,
        ];
        let exposure = (adjustments.exposure * 2.0).exp2();
        // Steepness around middle gray, from flat to four times as steep.
        let contrast = if adjustments.contrast >= 0.0 {
            1.0 + adjustments.contrast * 3.0
        } else {
            1.0 + adjustments.contrast
        };
        Self(gains.map(|gain| {
            std::array::from_fn(|value| {
                let linear = to_linear(value as f32 / 255.0) * gain * exposure;
                let encoded = to_srgb(linear.min(1.0)) + adjustments.brightness * 0.5;
                ((encoded - 0.5) * contrast + 0.5).clamp(0.0, 1.0)
            })
        }))
    }
}

pub(crate) fn apply(image: &mut PixelBuffer, adjustments: &Adjustments) {
    if adjustments.is_neutral() {
        return;
    }
    let tables = ChannelTables::new(adjustments);
    let saturation = 1.0 + adjustments.saturation.max(-1.0);
    image
        .pixels_mut()
        .par_chunks_mut(PIXELS_PER_JOB)
        .flatten_iter()
        .for_each(|pixel| {
            let mut color: [f32; 3] =
                std::array::from_fn(|channel| tables.0[channel][usize::from(pixel[channel])]);

            let light = luminance(color);
            // Each only affects its own end of the range and fades out toward the middle.
            let bright = ((light - 0.5) * 2.0).clamp(0.0, 1.0);
            let dark = ((0.5 - light) * 2.0).clamp(0.0, 1.0);
            let shift = adjustments.highlights * 0.4 * bright * (1.0 - bright * 0.5)
                + adjustments.shadows * 0.4 * dark * (1.0 - dark * 0.5);
            color = color.map(|channel| channel + shift);

            let light = luminance(color);
            for (target, channel) in pixel.iter_mut().zip(color) {
                let value = light + (channel - light) * saturation;
                *target = (value.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
            }
        });
}

pub(crate) fn grayscale(image: &mut PixelBuffer) {
    image.pixels_mut().par_iter_mut().for_each(|pixel| {
        let light = luminance([pixel[0], pixel[1], pixel[2]].map(f32::from));
        pixel[..3].fill((light + 0.5) as u8);
    });
}

pub(crate) fn invert(image: &mut PixelBuffer) {
    image.pixels_mut().par_iter_mut().for_each(|pixel| {
        for channel in &mut pixel[..3] {
            *channel = 255 - *channel;
        }
    });
}

fn luminance([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn to_linear(value: f32) -> f32 {
    if value <= 0.040_45 {
        value / 12.92
    } else {
        ((value + 0.055) / 1.055).powf(2.4)
    }
}

fn to_srgb(value: f32) -> f32 {
    if value <= 0.003_130_8 {
        value * 12.92
    } else {
        1.055 * value.powf(1.0 / 2.4) - 0.055
    }
}

#[cfg(test)]
mod tests {
    use pixels::{Rgba8, Size};

    use super::*;

    fn adjusted(color: [u8; 4], change: impl FnOnce(&mut Adjustments)) -> [u8; 4] {
        let mut adjustments = Adjustments::default();
        change(&mut adjustments);
        let mut image = PixelBuffer::filled(Size::new(1, 1), Rgba8(color)).unwrap();
        apply(&mut image, &adjustments);
        image.pixels()[0]
    }

    #[test]
    fn tiny_changes_barely_move_any_color() {
        for value in 0..=255 {
            let color = [value, 255 - value, 90, 77];
            let result = adjusted(color, |a| a.saturation = 1e-4);
            for (before, after) in color.iter().zip(result) {
                assert!(before.abs_diff(after) <= 1, "{color:?} became {result:?}");
            }
        }
    }

    #[test]
    fn adjustments_go_the_expected_way_and_keep_alpha() {
        let color = [160, 120, 80, 77];
        let [r, g, b, a] = adjusted(color, |adjust| adjust.temperature = 1.0);
        assert!(r > 160 && g == 120 && b < 80 && a == 77);
        assert_eq!(adjusted(color, |a| a.saturation = -1.0)[0..3], [126; 3]);
        assert!(adjusted(color, |a| a.exposure = 0.5)[1] > 150);
        // Highlights leave dark colors alone, and shadows leave bright ones alone.
        assert_eq!(adjusted([40, 40, 40, 255], |a| a.highlights = -1.0)[0], 40);
        assert_eq!(adjusted([220; 4], |a| a.shadows = 1.0)[0], 220);
        assert!(adjusted([40, 40, 40, 255], |a| a.shadows = 1.0)[0] > 60);
    }
}
