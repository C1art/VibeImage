//! Layers, edits, undo, and the layered project format.

mod adjust;
mod document;
mod error;
mod history;
mod layer;
mod project;
mod retouch;
mod transform;

pub use adjust::{Adjustments, Curves, Effects, Filters, Levels, Outline, Shadow};
pub use document::Document;
pub use error::DocumentError;
pub use history::{EditKey, History};
pub use layer::{
    Alignment, BlendMode, Layer, LayerContent, LayerId, ShapeContent, ShapeKind, TextContent,
};
pub use project::{PROJECT_EXTENSION, read_project, write_project};
pub use retouch::{
    CopySource, CopyStroke, Mask, MaskEdges, Obscure, Region, RegionShape, Retouch, Stroke,
    StrokeMode,
};
pub use transform::{Affine, FlipAxis, Point, Transform, normalized};
