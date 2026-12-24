use std::{
    f32::consts::{FRAC_PI_2, PI},
    sync::Arc,
};

use pixels::{PixelBuffer, QuarterTurn, Size};

use crate::{
    Adjustments, BlendMode, Curves, Effects, Filters, Layer, LayerContent, LayerId, Levels, Point,
    Transform,
    transform::{FlipAxis, normalized},
};

/// A canvas with layers on it. Cheap to clone, because pixels are shared.
#[derive(Clone, Debug, PartialEq)]
pub struct Document {
    pub(crate) canvas: Size,
    /// Bottom layer first.
    pub(crate) layers: Vec<Layer>,
    pub(crate) next_id: u64,
}

impl Document {
    pub const fn new(canvas: Size) -> Self {
        Self {
            canvas,
            layers: Vec::new(),
            next_id: 0,
        }
    }

    pub fn from_image(name: &str, image: Arc<PixelBuffer>) -> Self {
        let mut document = Self::new(image.size());
        document.add_layer(name, LayerContent::Image(image));
        document
    }

    /// Whether projects can have a canvas of this size.
    pub fn allows(canvas: Size) -> bool {
        crate::project::check_size(canvas).is_ok()
    }

    pub const fn canvas(&self) -> Size {
        self.canvas
    }

    /// Equal apart from the layer ids, which are given out anew when a project is opened.
    pub fn has_same_content(&self, other: &Self) -> bool {
        self.canvas == other.canvas
            && self.layers.len() == other.layers.len()
            && self.layers.iter().zip(&other.layers).all(|(a, b)| {
                let b = Layer {
                    id: a.id,
                    ..b.clone()
                };
                *a == b
            })
    }

    pub fn canvas_center(&self) -> Point {
        Point::new(
            self.canvas.width as f32 / 2.0,
            self.canvas.height as f32 / 2.0,
        )
    }

    pub fn layers(&self) -> &[Layer] {
        &self.layers
    }

    pub fn layer(&self, id: LayerId) -> Option<&Layer> {
        self.layers.iter().find(|layer| layer.id == id)
    }

    pub fn layer_mut(&mut self, id: LayerId) -> Option<&mut Layer> {
        self.layers.iter_mut().find(|layer| layer.id == id)
    }

    pub fn index_of(&self, id: LayerId) -> Option<usize> {
        self.layers.iter().position(|layer| layer.id == id)
    }

    /// Adds a layer on top, centered on the canvas.
    pub fn add_layer(&mut self, name: &str, content: LayerContent) -> LayerId {
        let id = self.take_id();
        self.layers.push(Layer {
            id,
            name: name.to_owned(),
            visible: true,
            opacity: 1.0,
            blend: BlendMode::Normal,
            transform: Transform::at(self.canvas_center()),
            content,
            retouches: Vec::new(),
            adjustments: Adjustments::default(),
            levels: Levels::default(),
            curves: Curves::default(),
            filters: Filters::default(),
            effects: Effects::default(),
            mask: None,
        });
        id
    }

    /// Puts a copy right above the original.
    pub fn duplicate_layer(&mut self, id: LayerId, name: &str) -> Option<LayerId> {
        let index = self.index_of(id)?;
        let mut copy = self.layers[index].clone();
        copy.id = self.take_id();
        name.clone_into(&mut copy.name);
        let copy_id = copy.id;
        self.layers.insert(index + 1, copy);
        Some(copy_id)
    }

    pub fn remove_layer(&mut self, id: LayerId) -> Option<Layer> {
        let index = self.index_of(id)?;
        Some(self.layers.remove(index))
    }

    /// Moves a layer to a position counted from the bottom.
    pub fn move_layer(&mut self, id: LayerId, to: usize) {
        if let Some(from) = self.index_of(id) {
            let layer = self.layers.remove(from);
            self.layers.insert(to.min(self.layers.len()), layer);
        }
    }

    /// Replaces a run of layers with one that already looks like all of them together.
    ///
    /// `pixels` must cover the canvas.
    pub fn merge_layers(
        &mut self,
        ids: &[LayerId],
        name: &str,
        pixels: Arc<PixelBuffer>,
    ) -> Option<LayerId> {
        let index = self
            .layers
            .iter()
            .position(|layer| ids.contains(&layer.id))?;
        self.layers.retain(|layer| !ids.contains(&layer.id));
        let id = self.add_layer(name, LayerContent::Image(pixels));
        self.move_layer(id, index);
        Some(id)
    }

    /// Changes the canvas without scaling the layers.
    ///
    /// `origin` is where the new top left corner lies on the old canvas. Layer parts outside
    /// the canvas are hidden, not deleted.
    pub fn crop(&mut self, origin: Point, size: Size) {
        self.canvas = size;
        for layer in &mut self.layers {
            layer.transform.center.x -= origin.x;
            layer.transform.center.y -= origin.y;
        }
    }

    /// Scales the canvas together with everything on it.
    pub fn resize(&mut self, size: Size) {
        let factor_x = size.width as f32 / self.canvas.width as f32;
        let factor_y = size.height as f32 / self.canvas.height as f32;
        self.canvas = size;
        for layer in &mut self.layers {
            let transform = &mut layer.transform;
            transform.center.x *= factor_x;
            transform.center.y *= factor_y;
            // A rotated layer can't be stretched along the canvas axes without shearing it,
            // so each of its axes gets the factor of the canvas direction it points in.
            let (sin, cos) = transform.rotation.sin_cos();
            transform.scale_x *= (factor_x * cos).hypot(factor_y * sin);
            transform.scale_y *= (factor_x * sin).hypot(factor_y * cos);
        }
    }

    /// Turns everything clockwise around the canvas center, without changing the canvas.
    pub fn straighten(&mut self, radians: f32) {
        let center = self.canvas_center();
        let (sin, cos) = radians.sin_cos();
        for layer in &mut self.layers {
            let transform = &mut layer.transform;
            let (x, y) = (transform.center.x - center.x, transform.center.y - center.y);
            transform.center =
                Point::new(center.x + x * cos - y * sin, center.y + x * sin + y * cos);
            transform.rotation += radians;
        }
    }

    /// Turns the canvas with everything on it clockwise.
    pub fn rotate(&mut self, turn: QuarterTurn) {
        let (width, height) = (self.canvas.width as f32, self.canvas.height as f32);
        let (radians, swaps) = match turn {
            QuarterTurn::None => return,
            QuarterTurn::Quarter => (FRAC_PI_2, true),
            QuarterTurn::Half => (PI, false),
            QuarterTurn::ThreeQuarters => (-FRAC_PI_2, true),
        };
        for layer in &mut self.layers {
            let transform = &mut layer.transform;
            let Point { x, y } = transform.center;
            transform.center = match turn {
                QuarterTurn::None => Point::new(x, y),
                QuarterTurn::Quarter => Point::new(height - y, x),
                QuarterTurn::Half => Point::new(width - x, height - y),
                QuarterTurn::ThreeQuarters => Point::new(y, width - x),
            };
            transform.rotation = normalized(transform.rotation + radians);
        }
        if swaps {
            self.canvas = self.canvas.transposed();
        }
    }

    /// Mirrors the canvas with everything on it.
    pub fn flip(&mut self, axis: FlipAxis) {
        for layer in &mut self.layers {
            let transform = &mut layer.transform;
            match axis {
                FlipAxis::Horizontal => {
                    transform.center.x = self.canvas.width as f32 - transform.center.x;
                }
                FlipAxis::Vertical => {
                    transform.center.y = self.canvas.height as f32 - transform.center.y;
                }
            }
            transform.flip(axis);
        }
    }

    fn take_id(&mut self) -> LayerId {
        let id = LayerId(self.next_id);
        self.next_id += 1;
        id
    }
}
