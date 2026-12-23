//! Choosing colors.

use egui::{
    Color32, Popup, PopupCloseBehavior, Pos2, Rect, Sense, Ui, Vec2, color_picker::show_color_at,
};
use pixels::Rgba8;

use super::widgets::Change;
use crate::language::tr;

const PICKER_WIDTH: f32 = 200.0;
const MAX_RECENT_COLORS: usize = 8;

/// Common colors that are tedious to mix.
const SWATCHES: [[u8; 3]; 8] = [
    [0, 0, 0],
    [255, 255, 255],
    [230, 60, 50],
    [250, 160, 40],
    [250, 220, 60],
    [70, 180, 90],
    [50, 130, 240],
    [150, 80, 210],
];

/// Shows a color, and lets the user change it in a popup.
pub fn color_button(
    ui: &mut Ui,
    color: &mut Rgba8,
    recent: &mut Vec<[u8; 4]>,
    hint: &str,
) -> Change {
    let (rect, button) = ui.allocate_exact_size(Vec2::new(36.0, 22.0), Sense::click());
    paint_color(ui, rect, *color, button.hovered());
    let button = button.on_hover_text(hint);
    let id = Popup::default_response_id(&button);
    let mut change = Change::default();
    let popup = Popup::menu(&button)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| change.changed = color_picker(ui, id, color, recent));

    // Only what the user settled on is worth remembering.
    let is_open = popup.is_some();
    let was_open: bool = ui.data_mut(|data| {
        let state = data.get_temp_mut_or_default::<bool>(id.with("open"));
        std::mem::replace(state, is_open)
    });
    if was_open && !is_open {
        change.done = true;
        if !SWATCHES.iter().any(|swatch| *swatch == color.0[..3]) || color.0[3] < u8::MAX {
            recent.retain(|other| *other != color.0);
            recent.insert(0, color.0);
            recent.truncate(MAX_RECENT_COLORS);
        }
    }
    change
}

fn color_picker(ui: &mut Ui, id: egui::Id, color: &mut Rgba8, recent: &[[u8; 4]]) -> bool {
    ui.set_width(PICKER_WIDTH);
    ui.spacing_mut().item_spacing.y = 8.0;
    let before = *color;
    // Black and gray have no hue, but the picker shouldn't forget the one chosen before.
    let known = ui.data(|data| data.get_temp::<(Rgba8, Hsv)>(id));
    let mut hsv = known
        .filter(|(known, _)| *known == *color)
        .map_or_else(|| Hsv::from(*color), |(_, hsv)| hsv);
    let mut alpha = f32::from(color.0[3]) / 255.0;
    if show_shades(ui, &mut hsv) | show_hues(ui, &mut hsv.hue) | show_opacity(ui, hsv, &mut alpha) {
        let [r, g, b] = hsv.to_rgb();
        *color = Rgba8([r, g, b, (alpha * 255.0).round() as u8]);
        ui.data_mut(|data| data.insert_temp(id, (*color, hsv)));
    }

    ui.horizontal(|ui| {
        ui.label("#")
            .on_hover_text(tr("Color as hexadecimal digits"));
        let text_id = id.with("hex");
        let field_id = id.with("hex field");
        let is_typing = ui.memory(|memory| memory.has_focus(field_id));
        let typed = ui.data(|data| data.get_temp::<String>(text_id));
        let mut text = typed.filter(|_| is_typing).unwrap_or_else(|| hex(*color));
        let field = egui::TextEdit::singleline(&mut text)
            .id(field_id)
            .char_limit(9)
            .desired_width(76.0);
        if ui.add(field).changed()
            && let Some(parsed) = parse_hex(&text)
        {
            *color = parsed;
        }
        ui.data_mut(|data| data.insert_temp(text_id, text));
    });

    ui.spacing_mut().item_spacing = Vec2::splat(4.0);
    let swatches = SWATCHES.map(|[r, g, b]| [r, g, b, 255]);
    for colors in [&swatches[..], recent] {
        ui.horizontal(|ui| {
            for swatch in colors {
                let (rect, response) = ui.allocate_exact_size(Vec2::splat(21.0), Sense::click());
                paint_color(ui, rect, Rgba8(*swatch), response.hovered());
                if response
                    .on_hover_text(format!("#{}", hex(Rgba8(*swatch))))
                    .clicked()
                {
                    *color = Rgba8(*swatch);
                }
            }
        });
    }
    *color != before
}

/// All shades of one hue: more color to the right, more light to the top.
fn show_shades(ui: &mut Ui, hsv: &mut Hsv) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(PICKER_WIDTH, 140.0), Sense::click_and_drag());
    let hue = opaque(Hsv {
        saturation: 1.0,
        value: 1.0,
        ..*hsv
    });
    gradient(ui, rect, [Color32::WHITE, hue, hue, Color32::WHITE]);
    let clear = Color32::from_black_alpha(0);
    gradient(ui, rect, [clear, clear, Color32::BLACK, Color32::BLACK]);
    let place = Pos2::new(
        egui::lerp(rect.x_range(), hsv.saturation),
        egui::lerp(rect.y_range(), 1.0 - hsv.value),
    );
    ui.painter()
        .circle(place, 6.0, opaque(*hsv), (3.0, Color32::BLACK));
    ui.painter()
        .circle_stroke(place, 6.0, (1.5, Color32::WHITE));
    let Some(pointer) = response.interact_pointer_pos() else {
        return false;
    };
    hsv.saturation = ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
    hsv.value = ((rect.bottom() - pointer.y) / rect.height()).clamp(0.0, 1.0);
    true
}

fn show_hues(ui: &mut Ui, hue: &mut f32) -> bool {
    let colors = (0..=6).map(|sixth| {
        opaque(Hsv {
            hue: sixth as f32 / 6.0,
            saturation: 1.0,
            value: 1.0,
        })
    });
    show_strip(ui, hue, &colors.collect::<Vec<_>>(), tr("Hue"))
}

fn show_opacity(ui: &mut Ui, hsv: Hsv, alpha: &mut f32) -> bool {
    let [r, g, b] = hsv.to_rgb();
    let clear = Color32::from_rgba_unmultiplied(r, g, b, 0);
    show_strip(ui, alpha, &[clear, opaque(hsv)], tr("Opacity"))
}

/// A slider in front of evenly spaced colors, from 0 to 1.
fn show_strip(ui: &mut Ui, value: &mut f32, colors: &[Color32], hint: &str) -> bool {
    let (rect, response) =
        ui.allocate_exact_size(Vec2::new(PICKER_WIDTH, 16.0), Sense::click_and_drag());
    if colors.iter().any(|color| color.a() < u8::MAX) {
        show_color_at(ui.painter(), Color32::TRANSPARENT, rect);
    }
    let count = (colors.len() - 1) as f32;
    for (index, pair) in (0..).zip(colors.windows(2)) {
        let part = |index: f32| egui::lerp(rect.x_range(), index / count);
        let index = index as f32;
        let part = Rect::from_x_y_ranges(part(index)..=part(index + 1.0), rect.y_range());
        gradient(ui, part, [pair[0], pair[1], pair[1], pair[0]]);
    }
    let x = egui::lerp(rect.x_range(), *value);
    let handle = Rect::from_center_size(Pos2::new(x, rect.center().y), Vec2::new(6.0, 20.0));
    ui.painter().rect(
        handle,
        2.0,
        Color32::WHITE,
        (1.0, Color32::BLACK),
        egui::StrokeKind::Outside,
    );
    let pointer = response.interact_pointer_pos();
    response.on_hover_text(hint);
    if let Some(pointer) = pointer {
        *value = ((pointer.x - rect.left()) / rect.width()).clamp(0.0, 1.0);
    }
    pointer.is_some()
}

/// Colors go clockwise from the top left corner.
fn gradient(ui: &Ui, rect: Rect, colors: [Color32; 4]) {
    let mut mesh = egui::Mesh::default();
    let corners = [
        rect.left_top(),
        rect.right_top(),
        rect.right_bottom(),
        rect.left_bottom(),
    ];
    for (corner, color) in corners.into_iter().zip(colors) {
        mesh.colored_vertex(corner, color);
    }
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    ui.painter().add(mesh);
}

/// Hue, saturation and value, each from 0 to 1.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hsv {
    hue: f32,
    saturation: f32,
    value: f32,
}

impl From<Rgba8> for Hsv {
    fn from(Rgba8([r, g, b, _]): Rgba8) -> Self {
        let [r, g, b] = [r, g, b].map(|channel| f32::from(channel) / 255.0);
        let max = r.max(g).max(b);
        let range = max - r.min(g).min(b);
        let hue = if range == 0.0 {
            0.0
        } else if max == r {
            ((g - b) / range).rem_euclid(6.0)
        } else if max == g {
            (b - r) / range + 2.0
        } else {
            (r - g) / range + 4.0
        };
        Self {
            hue: hue / 6.0,
            saturation: if max == 0.0 { 0.0 } else { range / max },
            value: max,
        }
    }
}

impl Hsv {
    fn to_rgb(self) -> [u8; 3] {
        [5.0, 3.0, 1.0].map(|offset: f32| {
            let position = (offset + self.hue * 6.0) % 6.0;
            let amount = position.min(4.0 - position).clamp(0.0, 1.0);
            let channel = self.value * (1.0 - self.saturation * amount);
            (channel * 255.0).round() as u8
        })
    }
}

fn opaque(hsv: Hsv) -> Color32 {
    let [r, g, b] = hsv.to_rgb();
    Color32::from_rgb(r, g, b)
}

fn paint_color(ui: &Ui, rect: Rect, color: Rgba8, is_hovered: bool) {
    let Rgba8([r, g, b, a]) = color;
    show_color_at(
        ui.painter(),
        Color32::from_rgba_unmultiplied(r, g, b, a),
        rect,
    );
    let visuals = if is_hovered {
        ui.visuals().widgets.hovered
    } else {
        ui.visuals().widgets.inactive
    };
    let line = egui::Stroke::new(1.0, visuals.fg_stroke.color.gamma_multiply(0.6));
    ui.painter()
        .rect_stroke(rect, 2.0, line, egui::StrokeKind::Inside);
}

pub fn hex(Rgba8([r, g, b, a]): Rgba8) -> String {
    if a == u8::MAX {
        format!("{r:02X}{g:02X}{b:02X}")
    } else {
        format!("{r:02X}{g:02X}{b:02X}{a:02X}")
    }
}

/// Six digits, or eight with the opacity.
fn parse_hex(text: &str) -> Option<Rgba8> {
    let digits = text.trim().trim_start_matches('#');
    let value = u32::from_str_radix(digits, 16).ok()?;
    match digits.len() {
        6 => Some(Rgba8((value << 8 | 0xFF).to_be_bytes())),
        8 => Some(Rgba8(value.to_be_bytes())),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hexadecimal_colors_round_trip() {
        for color in [Rgba8([1, 2, 3, 255]), Rgba8([250, 0, 17, 128])] {
            assert_eq!(parse_hex(&hex(color)), Some(color));
        }
        assert_eq!(parse_hex("#ff8000"), Some(Rgba8([255, 128, 0, 255])));
        for wrong in ["", "ff80", "ff800g", "é00000"] {
            assert_eq!(parse_hex(wrong), None);
        }
    }

    #[test]
    fn hues_convert_back_to_the_same_color() {
        for color in [
            [230, 60, 50],
            [12, 200, 90],
            [40, 50, 250],
            [255, 0, 254],
            [128, 128, 128],
            [0, 0, 0],
        ] {
            let [r, g, b] = color;
            assert_eq!(Hsv::from(Rgba8([r, g, b, 255])).to_rgb(), color);
        }
    }
}
