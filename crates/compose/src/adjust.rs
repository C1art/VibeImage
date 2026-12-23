use document::{Adjustments, Curves, Levels, Point};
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

/// Levels first, then the curve of each channel, then the common one.
pub(crate) fn apply_tones(image: &mut PixelBuffer, levels: &Levels, curves: &Curves) {
    if *levels == Levels::default() && *curves == Curves::default() {
        return;
    }
    let range = (levels.white - levels.black).max(1e-3);
    let exponent = 1.0 / levels.gamma.clamp(0.05, 20.0);
    let all = Curve::new(&curves.all);
    let tables = [&curves.red, &curves.green, &curves.blue].map(|points| {
        let curve = Curve::new(points);
        let table: [u8; 256] = std::array::from_fn(|value| {
            let value = ((value as f32 / 255.0 - levels.black) / range).clamp(0.0, 1.0);
            (all.at(curve.at(value.powf(exponent))) * 255.0 + 0.5) as u8
        });
        table
    });
    image.pixels_mut().par_iter_mut().for_each(|pixel| {
        for (channel, table) in pixel.iter_mut().zip(&tables) {
            *channel = table[usize::from(*channel)];
        }
    });
}

/// Smooth line through a tone curve's points, from 0 to 1 on both axes.
#[derive(Clone, Debug)]
pub struct Curve {
    points: Vec<Point>,
    slopes: Vec<f32>,
}

impl Curve {
    pub fn new(points: &[Point]) -> Self {
        let mut points: Vec<Point> = points.iter().copied().filter(|p| p.is_finite()).collect();
        points.sort_by(|a, b| a.x.total_cmp(&b.x));
        points.dedup_by(|a, b| a.x - b.x < 1e-4);
        let steepness: Vec<f32> = points
            .windows(2)
            .map(|pair| (pair[1].y - pair[0].y) / (pair[1].x - pair[0].x))
            .collect();
        // Harmonic means keep the line from swinging beyond its points.
        let slopes = (0..points.len())
            .map(|index| {
                let before = index.checked_sub(1).and_then(|i| steepness.get(i));
                match (before, steepness.get(index)) {
                    (Some(&a), Some(&b)) if a * b > 0.0 => 2.0 * a * b / (a + b),
                    (Some(_), Some(_)) => 0.0,
                    (Some(&only), None) | (None, Some(&only)) => only,
                    (None, None) => 0.0,
                }
            })
            .collect();
        Self { points, slopes }
    }

    pub fn at(&self, x: f32) -> f32 {
        let (Some(first), Some(last)) = (self.points.first(), self.points.last()) else {
            return x;
        };
        if self.points.len() < 2 {
            return x;
        }
        if x <= first.x {
            return first.y.clamp(0.0, 1.0);
        }
        if x >= last.x {
            return last.y.clamp(0.0, 1.0);
        }
        let end = self.points.partition_point(|point| point.x <= x);
        let (a, b) = (self.points[end - 1], self.points[end]);
        let width = b.x - a.x;
        let t = (x - a.x) / width;
        let (t2, t3) = (t * t, t * t * t);
        let y = (2.0 * t3 - 3.0 * t2 + 1.0) * a.y
            + (t3 - 2.0 * t2 + t) * width * self.slopes[end - 1]
            + (3.0 * t2 - 2.0 * t3) * b.y
            + (t3 - t2) * width * self.slopes[end];
        y.clamp(0.0, 1.0)
    }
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
    fn curves_pass_through_their_points_without_overshooting() {
        let points = [(0.0, 0.0), (0.3, 0.6), (0.5, 0.6), (1.0, 1.0)].map(|(x, y)| Point { x, y });
        let curve = Curve::new(&points);
        for point in points {
            assert!((curve.at(point.x) - point.y).abs() < 1e-5);
        }
        let mut last = 0.0;
        for step in 0..=1000 {
            let y = curve.at(step as f32 / 1000.0);
            assert!(y >= last - 1e-5, "falls at {step}");
            last = y;
        }
    }

    #[test]
    fn levels_stretch_the_chosen_range() {
        let levels = Levels {
            black: 0.2,
            white: 0.6,
            gamma: 1.0,
        };
        let mut image = PixelBuffer::filled(Size::new(1, 1), Rgba8([51, 101, 153, 9])).unwrap();
        apply_tones(&mut image, &levels, &Curves::default());
        assert_eq!(image.pixels()[0], [0, 125, 255, 9]);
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
