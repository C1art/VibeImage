use codec::Format;
use document::{RegionShape, ShapeKind};
use egui_phosphor::regular as icon;
use pixels::Rgba8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Move,
    Select,
    Crop,
    Brush,
    Eraser,
    Text,
    Shape,
    Picker,
    Hand,
}

impl Tool {
    pub const ALL: [Self; 9] = [
        Self::Move,
        Self::Select,
        Self::Crop,
        Self::Brush,
        Self::Eraser,
        Self::Text,
        Self::Shape,
        Self::Picker,
        Self::Hand,
    ];

    pub const fn icon(self) -> &'static str {
        match self {
            Self::Move => icon::CURSOR,
            Self::Select => icon::SELECTION,
            Self::Crop => icon::CROP,
            Self::Brush => icon::PAINT_BRUSH,
            Self::Eraser => icon::ERASER,
            Self::Text => icon::TEXT_T,
            Self::Shape => icon::SHAPES,
            Self::Picker => icon::EYEDROPPER,
            Self::Hand => icon::HAND,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Move => "Move and transform",
            Self::Select => "Select an area",
            Self::Crop => "Crop",
            Self::Brush => "Brush",
            Self::Eraser => "Eraser",
            Self::Text => "Text",
            Self::Shape => "Shape",
            Self::Picker => "Pick a color",
            Self::Hand => "Move the view",
        }
    }

    pub const fn key(self) -> egui::Key {
        match self {
            Self::Move => egui::Key::V,
            Self::Select => egui::Key::M,
            Self::Crop => egui::Key::C,
            Self::Brush => egui::Key::B,
            Self::Eraser => egui::Key::E,
            Self::Text => egui::Key::T,
            Self::Shape => egui::Key::U,
            Self::Picker => egui::Key::I,
            Self::Hand => egui::Key::H,
        }
    }
}

/// Width to height; `None` lets both change freely.
pub const ASPECTS: [(&str, Option<f32>); 7] = [
    ("Free", None),
    ("1:1", Some(1.0)),
    ("4:3", Some(4.0 / 3.0)),
    ("3:2", Some(1.5)),
    ("16:9", Some(16.0 / 9.0)),
    ("3:4", Some(0.75)),
    ("9:16", Some(9.0 / 16.0)),
];

/// What the tools are set to; shared by all layers.
#[derive(Clone, Debug)]
pub struct ToolSettings {
    pub color: Rgba8,
    pub brush_diameter: f32,
    pub brush_hardness: f32,
    pub brush_opacity: f32,
    pub region: RegionShape,
    pub shape: ShapeKind,
    pub shape_filled: bool,
    pub shape_stroke: f32,
    pub aspect: usize,
}

impl Default for ToolSettings {
    fn default() -> Self {
        Self {
            color: Rgba8([230, 60, 50, 255]),
            brush_diameter: 24.0,
            brush_hardness: 0.8,
            brush_opacity: 1.0,
            region: RegionShape::Rectangle,
            shape: ShapeKind::Rectangle,
            shape_filled: true,
            shape_stroke: 6.0,
            aspect: 0,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ExportSettings {
    pub format: Format,
    pub quality: u8,
    /// In percent of the canvas.
    pub scale: f32,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            format: Format::Png,
            quality: 92,
            scale: 100.0,
        }
    }
}
