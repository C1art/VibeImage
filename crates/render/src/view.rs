use bytemuck::{Pod, Zeroable};
use pixels::Rgba8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sampling {
    Smooth,
    /// Shows source pixels as crisp squares.
    Sharp,
}

/// Pattern drawn behind transparent pixels.
#[derive(Clone, Copy, Debug)]
pub struct Checkerboard {
    /// Side of one square in physical pixels.
    pub cell: f32,
    pub light: Rgba8,
    pub dark: Rgba8,
}

/// Where an image appears on the render target.
#[derive(Clone, Copy, Debug)]
pub struct ImageView {
    /// Target movement, in physical pixels, for one image pixel to the right.
    pub axis_x: [f32; 2],
    /// Target movement, in physical pixels, for one image pixel down.
    pub axis_y: [f32; 2],
    /// Target position of the image's top left corner, in physical pixels.
    pub origin: [f32; 2],
    pub target_size: [f32; 2],
    pub sampling: Sampling,
    pub checkerboard: Checkerboard,
}

impl ImageView {
    pub(crate) fn enlarges_smoothly(&self) -> bool {
        let [x, y] = self.axis_x;
        self.sampling == Sampling::Smooth && x.hypot(y) > 1.0
    }
}

/// Matches `View` in `image.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct ViewUniform {
    axis_x: [f32; 2],
    axis_y: [f32; 2],
    origin: [f32; 2],
    checker_size: f32,
    sharp: u32,
    checker_light: [f32; 4],
    checker_dark: [f32; 4],
}

impl From<&ImageView> for ViewUniform {
    fn from(view: &ImageView) -> Self {
        let [width, height] = view.target_size;
        let direction = |[x, y]: [f32; 2]| [x * 2.0 / width, -y * 2.0 / height];
        let [x, y] = direction(view.origin);
        let color = |Rgba8(channels): Rgba8| channels.map(|channel| f32::from(channel) / 255.0);
        Self {
            axis_x: direction(view.axis_x),
            axis_y: direction(view.axis_y),
            origin: [x - 1.0, y + 1.0],
            checker_size: view.checkerboard.cell.max(1.0),
            sharp: u32::from(view.sampling == Sampling::Sharp),
            checker_light: color(view.checkerboard.light),
            checker_dark: color(view.checkerboard.dark),
        }
    }
}
