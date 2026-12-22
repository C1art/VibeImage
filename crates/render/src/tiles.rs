use pixels::Size;

/// Overlap that lets tiles be filtered without visible seams.
const BORDER: u32 = 64;
/// Beyond this, a mip texel would cover more than the border.
const MAX_TILED_LEVELS: u32 = 7;

/// Part of an image that fits in one texture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Tile {
    /// Uploaded area, including the border.
    pub texture_origin: [u32; 2],
    pub texture_size: Size,
    /// Drawn area.
    pub origin: [u32; 2],
    pub size: Size,
    pub mip_levels: u32,
}

pub(crate) fn split(image: Size, max_side: u32) -> Vec<Tile> {
    if image.is_empty() {
        return Vec::new();
    }
    if image.width <= max_side && image.height <= max_side {
        return vec![Tile {
            texture_origin: [0, 0],
            texture_size: image,
            origin: [0, 0],
            size: image,
            mip_levels: full_mip_levels(image),
        }];
    }

    let columns = spans(image.width, max_side);
    spans(image.height, max_side)
        .iter()
        .flat_map(|row| columns.iter().map(move |column| (column, row)))
        .map(|(column, row)| {
            let texture_size = Size::new(column.texture_length, row.texture_length);
            Tile {
                texture_origin: [column.texture_start, row.texture_start],
                texture_size,
                origin: [column.start, row.start],
                size: Size::new(column.length, row.length),
                mip_levels: full_mip_levels(texture_size).min(MAX_TILED_LEVELS),
            }
        })
        .collect()
}

struct Span {
    start: u32,
    length: u32,
    texture_start: u32,
    texture_length: u32,
}

fn spans(length: u32, max_side: u32) -> Vec<Span> {
    let step = max_side - 2 * BORDER;
    (0..length)
        .step_by(step as usize)
        .map(|start| {
            let end = (start + step).min(length);
            let texture_start = start.saturating_sub(BORDER);
            let texture_end = (end + BORDER).min(length);
            Span {
                start,
                length: end - start,
                texture_start,
                texture_length: texture_end - texture_start,
            }
        })
        .collect()
}

fn full_mip_levels(size: Size) -> u32 {
    size.width.max(size.height).ilog2() + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_cover_the_image_exactly_once_within_texture_limits() {
        let image = Size::new(5000, 1300);
        let tiles = split(image, 1024);
        let area: u64 = tiles
            .iter()
            .map(|tile| u64::from(tile.size.width) * u64::from(tile.size.height))
            .sum();
        assert_eq!(area, 5000 * 1300);
        for tile in &tiles {
            assert!(tile.texture_size.width <= 1024 && tile.texture_size.height <= 1024);
            for axis in 0..2 {
                assert!(tile.texture_origin[axis] <= tile.origin[axis]);
            }
            assert!(tile.origin[0] + tile.size.width <= image.width);
            assert!(tile.origin[1] + tile.size.height <= image.height);
        }
    }

    #[test]
    fn images_within_the_limit_stay_whole() {
        assert_eq!(split(Size::new(1024, 10), 1024).len(), 1);
    }
}
