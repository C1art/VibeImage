use crate::language::{key, tr};
use codec::Format;
use document::ShapeKind;
use egui_phosphor::regular as icon;
use pixels::Rgba8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tool {
    Move,
    Select,
    Crop,
    Brush,
    Eraser,
    Clone,
    Heal,
    Text,
    Shape,
    Picker,
    Hand,
}

impl Tool {
    /// Whether it works like a brush, with a size and hardness.
    pub const fn is_brush(self) -> bool {
        matches!(self, Self::Brush | Self::Eraser | Self::Clone | Self::Heal)
    }

    pub const ALL: [Self; 11] = [
        Self::Move,
        Self::Select,
        Self::Crop,
        Self::Brush,
        Self::Eraser,
        Self::Clone,
        Self::Heal,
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
            Self::Clone => icon::STAMP,
            Self::Heal => icon::BANDAIDS,
            Self::Text => icon::TEXT_T,
            Self::Shape => icon::SHAPES,
            Self::Picker => icon::EYEDROPPER,
            Self::Hand => icon::HAND,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Move => tr("Move and transform"),
            Self::Select => tr("Select an area"),
            Self::Crop => tr("Crop"),
            Self::Brush => tr("Brush"),
            Self::Eraser => tr("Eraser"),
            Self::Clone => tr("Clone other parts of the layer"),
            Self::Heal => tr("Heal spots and scratches"),
            Self::Text => tr("Text"),
            Self::Shape => tr("Shape"),
            Self::Picker => tr("Pick a color"),
            Self::Hand => tr("Move the view"),
        }
    }

    pub const fn key(self) -> egui::Key {
        match self {
            Self::Move => egui::Key::V,
            Self::Select => egui::Key::M,
            Self::Crop => egui::Key::C,
            Self::Brush => egui::Key::B,
            Self::Eraser => egui::Key::E,
            Self::Clone => egui::Key::S,
            Self::Heal => egui::Key::J,
            Self::Text => egui::Key::T,
            Self::Shape => egui::Key::U,
            Self::Picker => egui::Key::I,
            Self::Hand => egui::Key::H,
        }
    }
}

/// Ways to select an area.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Selector {
    Rectangle,
    Ellipse,
    Freeform,
    Wand,
}

/// Width to height; `None` lets both change freely.
pub const ASPECTS: [(&str, Option<f32>); 7] = [
    (key("Free"), None),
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
    pub selector: Selector,
    /// How far colors may differ for the magic wand, from 0 to 1.
    pub tolerance: f32,
    pub wand_everywhere: bool,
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
            selector: Selector::Rectangle,
            tolerance: 0.12,
            wand_everywhere: false,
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
