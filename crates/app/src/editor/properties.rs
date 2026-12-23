//! The settings of the selected layer.

use document::{
    Adjustments, BlendMode, Effects, Filters, FlipAxis, Layer, LayerContent, LayerId, Outline,
    Point, Shadow, Transform,
};
use egui::{DragValue, Ui};
use egui_phosphor::regular as icon;
use pixels::Rgba8;

use super::{
    Editor,
    background::has_background,
    color::color_button,
    geometry::bounds,
    widgets::{Change, SliderRow, icon_button, row_label},
};
use crate::language::{key, tr};

const MAX_SIDE: f32 = 100_000.0;

impl Editor {
    pub(super) fn show_properties(&mut self, ui: &mut Ui, layer: &Layer) {
        ui.spacing_mut().item_spacing.y = 6.0;
        let id = layer.id();
        match &layer.content {
            LayerContent::Text(_) => {
                self.show_text(ui, layer);
                ui.separator();
            }
            LayerContent::Shape(_) => {
                self.show_shape(ui, layer);
                ui.separator();
            }
            LayerContent::Image(_) | LayerContent::Paint(_) => {}
        }
        let hint = tr("How much of the layers below shines through");
        let row = SliderRow::percent(tr("Opacity"), hint, 0.0, 1.0);
        let mut opacity = layer.opacity;
        let change = row.show(ui, &mut opacity);
        self.apply(change, id, "opacity", |layer| layer.opacity = opacity);
        self.show_blending(ui, layer);

        // Nothing but its own header may decide whether a section is open.
        section(ui, tr("Position and size"), true, |ui| {
            self.show_transform(ui, layer);
        });
        let is_drawn = !matches!(layer.content, LayerContent::Image(_));
        let title = with_mark(tr("Adjustments"), !layer.adjustments.is_neutral());
        section(ui, &title, !is_drawn, |ui| {
            self.show_adjustments(ui, layer);
        });
        let has_tones = layer.levels != document::Levels::default()
            || layer.curves != document::Curves::default();
        section(
            ui,
            &with_mark(tr("Levels and curves"), has_tones),
            false,
            |ui| {
                self.show_tones(ui, layer);
            },
        );
        let title = with_mark(tr("Filters"), !layer.filters.is_neutral());
        section(ui, &title, false, |ui| self.show_filters(ui, layer));
        let has_effects = layer.effects != Effects::default();
        let title = with_mark(tr("Outline and shadow"), has_effects);
        section(ui, &title, false, |ui| self.show_effects(ui, layer));
        let title = with_mark(tr("Mask"), layer.mask.is_some());
        section(ui, &title, layer.mask.is_some(), |ui| {
            self.show_mask(ui, layer);
        });
    }

    fn show_blending(&mut self, ui: &mut Ui, layer: &Layer) {
        let mut blend = layer.blend;
        ui.horizontal(|ui| {
            row_label(ui, tr("Blending"));
            egui::ComboBox::from_id_salt("blending")
                .selected_text(blend_name(blend))
                .width(ui.available_width())
                .height(400.0)
                .show_ui(ui, |ui| {
                    for mode in BlendMode::ALL {
                        ui.selectable_value(&mut blend, mode, blend_name(mode))
                            .on_hover_text(blend_hint(mode));
                    }
                })
                .response
                .on_hover_text(blend_hint(layer.blend));
        });
        if blend != layer.blend {
            self.edit_layer(layer.id(), |layer| layer.blend = blend);
        }
    }

    fn show_transform(&mut self, ui: &mut Ui, layer: &Layer) {
        let id = layer.id();
        let mut transform = layer.transform;
        let mut change = Change::default();
        if let Some(content) = self.content_size(layer) {
            let area = bounds(transform, content);
            let mut number = |ui: &mut Ui, label: &str, hint: &str, value: &mut f32, suffix| {
                ui.label(label).on_hover_text(hint);
                // Rounding errors would show up as "-0.0".
                if value.abs() < 0.05 {
                    *value = 0.0;
                }
                let field = DragValue::new(value).max_decimals(1).suffix(suffix);
                let field = ui.add_sized([72.0, 20.0], field).on_hover_text(hint);
                let field = Change::of(&field);
                change = change.or(field);
                field.changed
            };
            egui::Grid::new("transform")
                .num_columns(5)
                .min_col_width(16.0)
                .spacing([6.0, 6.0])
                .show(ui, |ui| {
                    let mut left = area.min.x;
                    if number(ui, "X", tr("Distance from the left edge"), &mut left, "") {
                        transform.center.x += left - area.min.x;
                    }
                    let mut top = area.min.y;
                    if number(ui, "Y", tr("Distance from the top edge"), &mut top, "") {
                        transform.center.y += top - area.min.y;
                    }
                    ui.end_row();

                    let (scale_x, scale_y) = (transform.scale_x, transform.scale_y);
                    let mut width = content.width as f32 * scale_x.abs();
                    let mut height = content.height as f32 * scale_y.abs();
                    let (old_width, old_height) = (width, height);
                    let mut factor = None;
                    if number(ui, tr("W"), tr("Width in pixels"), &mut width, "") {
                        factor = Some((width.clamp(1.0, MAX_SIDE) / old_width, true));
                    }
                    if number(ui, tr("H"), tr("Height in pixels"), &mut height, "") {
                        factor = Some((height.clamp(1.0, MAX_SIDE) / old_height, false));
                    }
                    if let Some((factor, is_width)) = factor {
                        let both = self.settings.keeps_proportions;
                        if both || is_width {
                            transform.scale_x *= factor;
                        }
                        if both || !is_width {
                            transform.scale_y *= factor;
                        }
                    }
                    let (symbol, hint) = if self.settings.keeps_proportions {
                        (icon::LINK, tr("Width and height change together"))
                    } else {
                        (icon::LINK_BREAK, tr("Width and height change separately"))
                    };
                    let link = egui::Button::new(symbol).frame(false);
                    if ui.add(link).on_hover_text(hint).clicked() {
                        self.settings.keeps_proportions = !self.settings.keeps_proportions;
                    }
                    ui.end_row();

                    let mut degrees = document::normalized(transform.rotation).to_degrees();
                    let hint = tr("Rotation in degrees, clockwise");
                    if number(ui, icon::ANGLE, hint, &mut degrees, "°") {
                        transform.rotation = document::normalized(degrees.to_radians());
                    }
                    let mut scale = transform.scale_x.abs() * 100.0;
                    let hint = tr("Size compared to the original");
                    if number(ui, icon::RESIZE, hint, &mut scale, "%") {
                        let factor = scale.clamp(0.1, 10_000.0) / 100.0 / transform.scale_x.abs();
                        transform.scale_x *= factor;
                        transform.scale_y *= factor;
                    }
                    ui.end_row();
                });
        }
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            let turn = std::f32::consts::FRAC_PI_2;
            let mut is_clicked = false;
            if icon_button(ui, icon::ARROW_COUNTER_CLOCKWISE, tr("Rotate left"), false) {
                transform.rotate(-turn);
                is_clicked = true;
            }
            if icon_button(ui, icon::ARROW_CLOCKWISE, tr("Rotate right"), false) {
                transform.rotate(turn);
                is_clicked = true;
            }
            if icon_button(ui, icon::FLIP_HORIZONTAL, tr("Flip horizontally"), false) {
                transform.flip(FlipAxis::Horizontal);
                is_clicked = true;
            }
            if icon_button(ui, icon::FLIP_VERTICAL, tr("Flip vertically"), false) {
                transform.flip(FlipAxis::Vertical);
                is_clicked = true;
            }
            let hint = tr("Original size, upright and in the middle");
            if ui.button(tr("Reset")).on_hover_text(hint).clicked() {
                transform = Transform::at(self.document().canvas_center());
                is_clicked = true;
            }
            change = change.or(Change::once(is_clicked));
        });
        change.changed = transform != layer.transform;
        self.apply(change, id, "transform", |layer| layer.transform = transform);
    }

    fn show_adjustments(&mut self, ui: &mut Ui, layer: &Layer) {
        type Field = fn(&mut Adjustments) -> &mut f32;
        const FIELDS: [(&str, &str, Field); 8] = [
            (
                key("Brightness"),
                key("Makes everything lighter or darker"),
                |a| &mut a.brightness,
            ),
            (
                key("Contrast"),
                key("Difference between light and dark"),
                |a| &mut a.contrast,
            ),
            (
                key("Exposure"),
                key("As if the photo had been taken with more or less light"),
                |a| &mut a.exposure,
            ),
            (
                key("Highlights"),
                key("Changes only the bright parts"),
                |a| &mut a.highlights,
            ),
            (key("Shadows"), key("Changes only the dark parts"), |a| {
                &mut a.shadows
            }),
            (
                key("Saturation"),
                key("Strength of the colors, down to gray"),
                |a| &mut a.saturation,
            ),
            (key("Warmth"), key("From bluish to yellowish"), |a| {
                &mut a.temperature
            }),
            (key("Tint"), key("From greenish to pinkish"), |a| {
                &mut a.tint
            }),
        ];
        let mut adjustments = layer.adjustments;
        for (label, hint, field) in FIELDS {
            let mut value = *field(&mut adjustments);
            let change = SliderRow::percent(tr(label), tr(hint), -1.0, 0.0).show(ui, &mut value);
            self.apply(change, layer.id(), label, |layer| {
                *field(&mut layer.adjustments) = value;
            });
        }
        if reset_button(ui, !adjustments.is_neutral()) {
            self.edit_layer(layer.id(), |l| l.adjustments = Adjustments::default());
        }
    }

    fn show_filters(&mut self, ui: &mut Ui, layer: &Layer) {
        let id = layer.id();
        let mut filters = layer.filters;
        let hint = tr("Softens the whole layer");
        let blur = SliderRow::length(tr("Blur"), hint, 100.0, 0.0).show(ui, &mut filters.blur);
        self.apply(blur, id, "blur", |layer| layer.filters.blur = filters.blur);
        let hint = tr("Brings out fine details");
        let row = SliderRow::percent(tr("Sharpen"), hint, 0.0, 0.0);
        let sharpen = row.show(ui, &mut filters.sharpen);
        self.apply(sharpen, id, "sharpen", |layer| {
            layer.filters.sharpen = filters.sharpen;
        });
        ui.checkbox(&mut filters.grayscale, tr("Black and white"));
        ui.checkbox(&mut filters.invert, tr("Invert colors"))
            .on_hover_text(tr("Like a photo negative"));
        if (filters.grayscale, filters.invert) != (layer.filters.grayscale, layer.filters.invert) {
            self.edit_layer(id, |l| {
                l.filters.grayscale = filters.grayscale;
                l.filters.invert = filters.invert;
            });
        }
        if reset_button(ui, !filters.is_neutral()) {
            self.edit_layer(id, |l| l.filters = Filters::default());
        }
    }

    fn show_effects(&mut self, ui: &mut Ui, layer: &Layer) {
        let id = layer.id();
        let mut effects = layer.effects;
        // A size that looks right on layers of any size.
        let unit = self.content_size(layer).map_or(4.0, |size| {
            (size.width.min(size.height) as f32 / 40.0)
                .clamp(2.0, 40.0)
                .round()
        });
        let mut change = Change::default();

        let mut has_outline = effects.outline.is_some();
        let hint = tr("A line around everything visible on the layer");
        let toggle = ui.checkbox(&mut has_outline, tr("Outline"));
        if toggle.on_hover_text(hint).changed() {
            effects.outline = has_outline.then_some(Outline {
                width: unit,
                color: Rgba8([255; 4]),
            });
            change = change.or(Change::once(true));
        }
        if let Some(outline) = &mut effects.outline {
            let recent = &mut self.settings.recent_colors;
            change = change.or(color_row(ui, &mut outline.color, recent));
            let hint = tr("How thick the line is, in pixels");
            let row = SliderRow::length(tr("Thickness"), hint, 200.0, unit);
            change = change.or(row.show(ui, &mut outline.width));
        }

        let mut has_shadow = effects.shadow.is_some();
        let hint = tr("Makes the layer look as if it floats above the others");
        let toggle = ui.checkbox(&mut has_shadow, tr("Shadow"));
        if toggle.on_hover_text(hint).changed() {
            effects.shadow = has_shadow.then_some(Shadow {
                offset: Point::new(unit, unit),
                blur: unit,
                color: Rgba8([0, 0, 0, 160]),
            });
            change = change.or(Change::once(true));
        }
        if let Some(shadow) = &mut effects.shadow {
            let recent = &mut self.settings.recent_colors;
            change = change.or(color_row(ui, &mut shadow.color, recent));
            let hint = tr("How soft the shadow is");
            let row = SliderRow::length(tr("Softness"), hint, 100.0, unit);
            change = change.or(row.show(ui, &mut shadow.blur));
            change = change.or(shadow_direction(ui, &mut shadow.offset, unit));
        }
        self.apply(change, id, "effects", |layer| layer.effects = effects);
    }

    fn show_mask(&mut self, ui: &mut Ui, layer: &Layer) {
        let id = layer.id();
        let Some(mask) = &layer.mask else {
            ui.weak(tr("Hides parts of the layer without deleting them."));
            let (text, hint) = if self.selection.is_some() {
                (
                    tr("Mask from selection"),
                    tr("Only the selected area stays visible"),
                )
            } else {
                (
                    tr("Add mask"),
                    tr("Then paint with the eraser to hide and with the brush to show"),
                )
            };
            ui.horizontal_wrapped(|ui| {
                if ui.button(text).on_hover_text(hint).clicked() {
                    self.add_mask(id);
                }
                let hint = tr("Makes a mask that shows only the subject");
                if has_background(layer)
                    && ui
                        .button(tr("Remove background…"))
                        .on_hover_text(hint)
                        .clicked()
                {
                    self.open_background_removal();
                }
            });
            return;
        };
        let mut enabled = mask.enabled;
        ui.checkbox(&mut enabled, tr("Use the mask"))
            .on_hover_text(tr("Turn off to compare"));
        ui.checkbox(
            &mut self.paints_mask,
            tr("Brush and eraser change the mask"),
        )
        .on_hover_text(tr("Turn off to paint on the layer itself"));
        ui.horizontal(|ui| {
            let hint = tr("Start over with everything hidden");
            if ui.button(tr("Hide all")).on_hover_text(hint).clicked() {
                self.reset_mask(id, true);
            }
            let hint = tr("Start over with everything visible");
            if ui.button(tr("Show all")).on_hover_text(hint).clicked() {
                self.reset_mask(id, false);
            }
            let hint = tr("Everything becomes visible again");
            if ui.button(tr("Remove")).on_hover_text(hint).clicked() {
                self.paints_mask = false;
                self.edit_layer(id, |layer| layer.mask = None);
            }
        });
        if enabled != mask.enabled {
            self.edit_layer(id, |layer| {
                if let Some(mask) = &mut layer.mask {
                    mask.enabled = enabled;
                }
            });
        }
    }

    fn reset_mask(&mut self, id: LayerId, starts_hidden: bool) {
        self.edit_layer(id, |layer| {
            if let Some(mask) = &mut layer.mask {
                mask.strokes.clear();
                mask.shape = None;
                mask.starts_hidden = starts_hidden;
            }
        });
    }

    /// Everything that happens to one control until it is let go becomes one step to undo.
    pub(super) fn apply(
        &mut self,
        change: Change,
        id: LayerId,
        what: &'static str,
        edit: impl FnOnce(&mut Layer),
    ) {
        if change.changed {
            self.edit_continuously(id, what, edit);
        }
        if change.done {
            self.finish_edit();
        }
    }
}

/// Dots mark sections that change the layer, even while they are closed.
fn with_mark(title: &str, is_used: bool) -> String {
    let mark = if is_used { "  •" } else { "" };
    format!("{title}{mark}")
}

fn section(ui: &mut Ui, title: &str, is_open: bool, content: impl FnOnce(&mut Ui)) {
    // The body would otherwise be a little wider than everything above it.
    let width = ui.available_width();
    let name = title.trim_end_matches("  •");
    egui::CollapsingHeader::new(title)
        .id_salt(name)
        .default_open(is_open)
        .show_unindented(ui, |ui| {
            ui.set_max_width(width);
            content(ui);
        });
}

pub fn reset_button(ui: &mut Ui, enabled: bool) -> bool {
    let button = egui::Button::new(tr("Reset"));
    ui.add_enabled(enabled, button)
        .on_hover_text(tr("Back to how it was without these changes"))
        .clicked()
}

fn color_row(ui: &mut Ui, color: &mut Rgba8, recent: &mut Vec<[u8; 4]>) -> Change {
    ui.horizontal(|ui| {
        row_label(ui, tr("Color"));
        color_button(ui, color, recent, tr("Change the color"))
    })
    .inner
}

/// Distance and angle are easier to imagine than two offsets.
fn shadow_direction(ui: &mut Ui, offset: &mut Point, unit: f32) -> Change {
    let mut distance = offset.x.hypot(offset.y);
    let known = ui.scope_id().with("shadow angle");
    let mut degrees = if distance > 0.01 {
        offset.y.atan2(offset.x).to_degrees()
    } else {
        // Without a distance there is no angle, but moving on shouldn't lose it.
        ui.data(|data| data.get_temp(known)).unwrap_or(45.0)
    };
    let hint = tr("How far the shadow is from the layer");
    let row = SliderRow::length(tr("Distance"), hint, 300.0, unit * std::f32::consts::SQRT_2);
    let change = row.show(ui, &mut distance);
    let hint = tr("Where the shadow falls: 0 is right, 90 is down");
    let row = SliderRow {
        label: tr("Angle"),
        hint,
        min: -180.0,
        max: 180.0,
        default: 45.0,
        factor: 1.0,
        decimals: 0,
        suffix: "°",
        logarithmic: None,
    };
    let change = change.or(row.show(ui, &mut degrees));
    if change.changed {
        ui.data_mut(|data| data.insert_temp(known, degrees));
        let (sin, cos) = degrees.to_radians().sin_cos();
        *offset = Point::new(cos * distance, sin * distance);
    }
    change
}

fn blend_name(blend: BlendMode) -> &'static str {
    match blend {
        BlendMode::Normal => tr("Normal"),
        BlendMode::Multiply => tr("Multiply"),
        BlendMode::Screen => tr("Screen"),
        BlendMode::Overlay => tr("Overlay"),
        BlendMode::Darken => tr("Darken"),
        BlendMode::Lighten => tr("Lighten"),
        BlendMode::HardLight => tr("Hard light"),
        BlendMode::SoftLight => tr("Soft light"),
        BlendMode::ColorDodge => tr("Color dodge"),
        BlendMode::ColorBurn => tr("Color burn"),
        BlendMode::Difference => tr("Difference"),
    }
}

fn blend_hint(blend: BlendMode) -> &'static str {
    match blend {
        BlendMode::Normal => tr("Covers what is below"),
        BlendMode::Multiply => tr("Darkens; white disappears"),
        BlendMode::Screen => tr("Lightens; black disappears"),
        BlendMode::Overlay => tr("Strengthens the contrast of what is below"),
        BlendMode::Darken => tr("Keeps the darker color"),
        BlendMode::Lighten => tr("Keeps the lighter color"),
        BlendMode::HardLight => tr("Like a harsh light on what is below"),
        BlendMode::SoftLight => tr("Like a gentle light on what is below"),
        BlendMode::ColorDodge => tr("Makes what is below glow"),
        BlendMode::ColorBurn => tr("Makes what is below darker and richer"),
        BlendMode::Difference => tr("Shows how much the colors differ"),
    }
}
