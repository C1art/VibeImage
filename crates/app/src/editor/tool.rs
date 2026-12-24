use crate::language::{key, tr};
use codec::Format;
use document::ShapeKind;
use egui_phosphor::regular as icon;
use library::EditorSettings;
use pixels::{Rgba8, Size};

use super::background::RemovalSettings;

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

    /// What it does and how it is used.
    pub fn hint(self) -> &'static str {
        match self {
            Self::Move => tr("Drag layers to move them, and their handles to resize and turn them"),
            Self::Select => tr("Limit painting, copying and clearing to a part of the picture"),
            Self::Crop => tr("Cut off the edges and straighten the picture"),
            Self::Brush => tr("Paint on the layer. Shift+click draws a straight line"),
            Self::Eraser => tr("Make parts of the layer transparent"),
            Self::Clone => tr("Paint with another part of the same layer"),
            Self::Heal => tr("Paint over spots and scratches to make them disappear"),
            Self::Text => tr("Click to add text, or click existing text to change it"),
            Self::Shape => tr("Draw rectangles, ellipses, lines and arrows"),
            Self::Picker => tr("Use a color from the picture"),
            Self::Hand => tr("Drag to look at another part. Holding Space does the same"),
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

/// Proportions that a crop can be held to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Aspect {
    Free,
    /// Those of the canvas.
    Original,
    /// Width to height.
    Fixed(f32),
}

pub const ASPECTS: [(&str, Aspect); 11] = [
    (key("Free"), Aspect::Free),
    (key("Original"), Aspect::Original),
    ("1:1", Aspect::Fixed(1.0)),
    ("5:4", Aspect::Fixed(1.25)),
    ("4:3", Aspect::Fixed(4.0 / 3.0)),
    ("3:2", Aspect::Fixed(1.5)),
    ("16:9", Aspect::Fixed(16.0 / 9.0)),
    ("4:5", Aspect::Fixed(0.8)),
    ("3:4", Aspect::Fixed(0.75)),
    ("2:3", Aspect::Fixed(2.0 / 3.0)),
    ("9:16", Aspect::Fixed(9.0 / 16.0)),
];

impl Aspect {
    pub fn ratio(self, canvas: Size) -> Option<f32> {
        match self {
            Self::Free => None,
            Self::Original => Some(canvas.width as f32 / canvas.height as f32),
            Self::Fixed(ratio) => Some(ratio),
        }
    }
}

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
    pub removal: RemovalSettings,
    pub shape: ShapeKind,
    pub shape_filled: bool,
    pub shape_stroke: f32,
    /// Index into [`ASPECTS`].
    pub aspect: usize,
    pub recent_colors: Vec<[u8; 4]>,
    pub font: String,
    /// Whether layers line up with the canvas and each other when they are moved.
    pub snaps: bool,
    pub keeps_proportions: bool,
}

impl ToolSettings {
    pub fn restore(saved: &EditorSettings) -> Self {
        let percent = |value: u8| f32::from(value.min(100)) / 100.0;
        Self {
            color: Rgba8(saved.color),
            brush_diameter: f32::from(saved.brush_size).clamp(1.0, MAX_BRUSH),
            brush_hardness: percent(saved.brush_hardness),
            brush_opacity: percent(saved.brush_opacity).max(0.01),
            selector: Selector::Rectangle,
            tolerance: 0.12,
            wand_everywhere: false,
            removal: RemovalSettings::new(saved.background_removal),
            shape: ShapeKind::Rectangle,
            shape_filled: true,
            shape_stroke: f32::from(saved.thickness).clamp(1.0, 500.0),
            aspect: 0,
            recent_colors: saved.recent_colors.clone(),
            font: if saved.font.is_empty() {
                DEFAULT_FONT.into()
            } else {
                saved.font.clone()
            },
            snaps: saved.snapping,
            keeps_proportions: true,
        }
    }
}

const DEFAULT_FONT: &str = if cfg!(windows) {
    "Segoe UI"
} else {
    "DejaVu Sans"
};
pub const MAX_BRUSH: f32 = 1000.0;

#[derive(Clone, Copy, Debug)]
pub struct ExportSettings {
    pub format: Format,
    pub quality: u8,
    /// In percent of the canvas.
    pub scale: f32,
}

pub const EXPORT_FORMATS: [Format; 5] = [
    Format::Png,
    Format::Jpeg,
    Format::WebP,
    Format::Bmp,
    Format::Tiff,
];

impl ExportSettings {
    pub fn restore(saved: &EditorSettings) -> Self {
        let format = EXPORT_FORMATS
            .into_iter()
            .find(|format| file_extension(*format) == saved.export_format);
        Self {
            format: format.unwrap_or(Format::Png),
            quality: saved.export_quality.clamp(1, 100),
            scale: 100.0,
        }
    }
}

fn file_extension(format: Format) -> &'static str {
    format.extensions().first().copied().unwrap_or_default()
}

/// What to remember for the next time the editor is opened.
pub fn to_save(tools: &ToolSettings, export: &ExportSettings) -> EditorSettings {
    let percent = |value: f32| (value * 100.0).round() as u8;
    EditorSettings {
        color: tools.color.0,
        recent_colors: tools.recent_colors.clone(),
        brush_size: tools.brush_diameter.round() as u16,
        brush_hardness: percent(tools.brush_hardness),
        brush_opacity: percent(tools.brush_opacity),
        thickness: tools.shape_stroke.round() as u16,
        font: tools.font.clone(),
        snapping: tools.snaps,
        export_format: file_extension(export.format).into(),
        export_quality: export.quality,
        background_removal: tools.removal.method,
    }
}
