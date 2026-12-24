use egui::{Align2, Area, Context, Grid, Id, Label, RichText, Ui, Vec2};
use pixels::Size;

use super::ImageStatus;
use crate::language::tr;
use crate::tf;

/// `distance` is from the top right corner of the window.
pub(super) fn show(context: &Context, image: &ImageStatus<'_>, distance: Vec2) {
    Area::new(Id::unique("image details"))
        .anchor(Align2::RIGHT_TOP, Vec2::new(-distance.x, distance.y))
        .show(context, |ui| {
            style::card_frame().show(ui, |ui| {
                ui.set_max_width(360.0);
                style::section_title(ui, tr("Image details"));
                Grid::new("details")
                    .num_columns(2)
                    .spacing([18.0, 7.0])
                    .show(ui, |ui| show_rows(ui, image));
            });
        });
}

fn show_rows(ui: &mut Ui, image: &ImageStatus<'_>) {
    let Size { width, height } = image.size;
    let megapixels = f64::from(width) * f64::from(height) / 1e6;
    let size = format!("{width} × {height} ({megapixels:.1} MP)");
    row(ui, tr("Size"), &size);
    row(ui, tr("Format"), image.format.name());
    row(ui, tr("File size"), &readable_bytes(image.file_size));
    if let Some(folder) = image.path.parent().filter(|path| path.is_absolute()) {
        row(ui, tr("Folder"), &folder.to_string_lossy());
    }
    for entry in image.details {
        row(ui, tr(entry.label), &entry.value);
    }
}

fn row(ui: &mut Ui, label: &str, value: &str) {
    ui.label(RichText::new(label).color(style::TEXT_DIM));
    ui.add(Label::new(value).truncate());
    ui.end_row();
}

fn readable_bytes(bytes: u64) -> String {
    let bytes = bytes as f64;
    match bytes {
        ..1e3 => tf!("{bytes} bytes", bytes = bytes),
        ..1e6 => format!("{:.0} KB", bytes / 1e3),
        ..1e9 => format!("{:.1} MB", bytes / 1e6),
        _ => format!("{:.2} GB", bytes / 1e9),
    }
}
