//! Sums over the square around every pixel, which take the same time for squares of any size.

use rayon::prelude::*;

/// Rows that one thread sums up in one go, unless the squares are larger.
const STRIP: usize = 64;

/// Squares reach `radius` in all directions. What lies outside of the image counts as 0.
pub fn sums<const N: usize>(values: &[[f32; N]], width: usize, radius: usize) -> Vec<[f32; N]> {
    let height = values.len() / width;
    let mut across = vec![[0.0; N]; values.len()];
    across
        .par_chunks_exact_mut(width)
        .zip(values.par_chunks_exact(width))
        .for_each(|(target, row)| {
            // Rounding errors would add up in 32 bits.
            let mut sum = [0.0; N];
            for value in &row[..radius.min(width)] {
                add(&mut sum, value, 1.0);
            }
            for (x, target) in target.iter_mut().enumerate() {
                if let Some(value) = row.get(x + radius) {
                    add(&mut sum, value, 1.0);
                }
                *target = sum.map(|sum| sum as f32);
                if let Some(x) = x.checked_sub(radius) {
                    add(&mut sum, &row[x], -1.0);
                }
            }
        });

    let row = |y: usize| &across[y * width..][..width];
    let strip = STRIP.max(radius * 4);
    let mut result = vec![[0.0; N]; values.len()];
    result
        .par_chunks_mut(strip * width)
        .enumerate()
        .for_each(|(index, target)| {
            let top = index * strip;
            let mut sums = vec![[0.0; N]; width];
            let change = |sums: &mut [[f64; N]], y: usize, sign: f64| {
                for (sum, value) in sums.iter_mut().zip(row(y)) {
                    add(sum, value, sign);
                }
            };
            for y in top.saturating_sub(radius)..(top + radius).min(height) {
                change(&mut sums, y, 1.0);
            }
            for (y, target) in target.chunks_exact_mut(width).enumerate() {
                let y = top + y;
                if y + radius < height {
                    change(&mut sums, y + radius, 1.0);
                }
                for (target, sum) in target.iter_mut().zip(&sums) {
                    *target = sum.map(|sum| sum as f32);
                }
                if let Some(y) = y.checked_sub(radius) {
                    change(&mut sums, y, -1.0);
                }
            }
        });
    result
}

fn add<const N: usize>(sum: &mut [f64; N], value: &[f32; N], sign: f64) {
    for (sum, value) in sum.iter_mut().zip(value) {
        *sum += f64::from(*value) * sign;
    }
}

/// How many pixels lie in the square around one.
pub fn count(index: usize, width: usize, height: usize, radius: usize) -> f32 {
    let reach = |position: usize, length: usize| {
        (position + radius + 1).min(length) - position.saturating_sub(radius)
    };
    (reach(index % width, width) * reach(index / width, height)) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sums_match_adding_up_every_square() {
        for (width, height, radius) in [(7, 200, 3), (90, 5, 9), (1, 1, 2)] {
            let values: Vec<[f32; 1]> = (0..width * height)
                .map(|index| [(index * 37 % 101) as f32])
                .collect();
            let fast = sums(&values, width, radius);
            for (index, fast) in fast.iter().enumerate() {
                let (x, y) = (index % width, index / width);
                let mut slow = 0.0;
                let mut pixels = 0.0;
                for y in y.saturating_sub(radius)..(y + radius + 1).min(height) {
                    for x in x.saturating_sub(radius)..(x + radius + 1).min(width) {
                        slow += values[y * width + x][0];
                        pixels += 1.0;
                    }
                }
                assert_eq!(fast[0], slow);
                assert_eq!(count(index, width, height, radius), pixels);
            }
        }
    }
}
