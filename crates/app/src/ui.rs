mod dialog;
mod gallery;

use std::{path::Path, sync::Arc};

use codec::{Format, MetadataEntry};
use egui::{Align, Color32, Context, FontData, FontDefinitions, FontFamily, Layout, RichText, Ui};
use egui_phosphor::regular as icon;
use library::RecentFiles;
use pixels::Size;
use winit::{event::WindowEvent, window::Window};

use crate::language::tr;
use crate::tf;
use crate::{
    command::Command,
    folder::Folder,
    gpu::{Gpu, SURFACE_FORMAT},
    thumbnails::Thumbnails,
};

pub use dialog::Dialog;
pub use gallery::{Gallery, STRIP_HEIGHT};

/// Height of the bottom bar in logical points.
pub const BAR_HEIGHT: f32 = 44.0;

/// Space that the bar needs next to the first two buttons to show everything.
const BAR_WIDTH: f32 = 800.0;

/// What the interface shows about the current image.
#[derive(Debug)]
pub struct ImageStatus<'a> {
    pub path: &'a Path,
    pub size: Size,
    pub format: Format,
    pub file_size: u64,
    pub details: &'a [MetadataEntry],
    /// Position in the folder, counted from one, and the number of images.
    pub place: Option<(usize, usize)>,
    pub zoom: f32,
    pub is_fit: bool,
    /// False for pasted images.
    pub is_file: bool,
    /// Rotated or flipped compared to the file.
    pub is_reoriented: bool,
    /// `None` for still images.
    pub paused: Option<bool>,
}

#[derive(Debug)]
pub struct Status<'a> {
    pub image: Option<ImageStatus<'a>>,
    pub message: Option<&'a str>,
    pub notice: Option<&'a str>,
    pub recent: &'a RecentFiles,
    pub show_info: bool,
    pub show_bar: bool,
    /// Version of an update that can be installed.
    pub update: Option<&'a str>,
    pub folder: &'a Folder,
    pub show_strip: bool,
    /// Done and total images of a running conversion.
    pub conversion: Option<(usize, usize)>,
}

/// The interface drawn over the image.
pub struct Interface {
    context: Context,
    input: egui_winit::State,
    renderer: egui_wgpu::Renderer,
    pixels_per_point: f32,
    primitives: Vec<egui::ClippedPrimitive>,
    freed_textures: Vec<egui::TextureId>,
}

impl Interface {
    pub fn new(gpu: &Gpu, window: &Window) -> Self {
        let context = Context::default();
        context.options_mut(|options| options.zoom_with_keyboard = false);
        context.set_fonts(fonts());
        let input = egui_winit::State::new(
            context.clone(),
            egui::ViewportId::ROOT,
            window,
            Some(window.scale_factor() as f32),
            window.theme(),
            Some(gpu.device.limits().max_texture_dimension_2d as usize),
        );
        Self {
            context,
            input,
            renderer: egui_wgpu::Renderer::new(
                &gpu.device,
                SURFACE_FORMAT,
                egui_wgpu::RendererOptions::default(),
            ),
            pixels_per_point: 1.0,
            primitives: Vec::new(),
            freed_textures: Vec::new(),
        }
    }

    pub fn on_window_event(
        &mut self,
        window: &Window,
        event: &WindowEvent,
    ) -> egui_winit::EventResponse {
        self.input.on_window_event(window, event)
    }

    pub fn set_dark(&self, dark: bool) {
        self.context.set_theme(if dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });
    }

    pub fn wants_pointer(&self) -> bool {
        self.context.egui_wants_pointer_input()
    }

    pub fn wants_keyboard(&self) -> bool {
        self.context.egui_wants_keyboard_input()
    }

    /// Lays out the interface and returns when it wants to be drawn again.
    pub fn update(
        &mut self,
        gpu: &Gpu,
        window: &Arc<Window>,
        mut show: impl FnMut(&mut Ui),
    ) -> std::time::Duration {
        let input = self.input.take_egui_input(window);
        let mut output = self.context.run_ui(input, |ui| show(ui));
        self.input
            .handle_platform_output(window, output.platform_output);
        for (id, deltas) in std::mem::take(&mut output.textures_delta.set) {
            for delta in &deltas {
                self.renderer
                    .update_texture(&gpu.device, &gpu.queue, id, delta);
            }
        }
        self.freed_textures = std::mem::take(&mut output.textures_delta.free)
            .into_iter()
            .collect();
        self.pixels_per_point = output.pixels_per_point;
        self.primitives = self
            .context
            .tessellate(output.shapes, output.pixels_per_point);
        output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(std::time::Duration::MAX, |viewport| viewport.repaint_delay)
    }

    pub fn prepare(&mut self, gpu: &Gpu, encoder: &mut wgpu::CommandEncoder, size: [u32; 2]) {
        let screen = self.screen(size);
        self.renderer
            .update_buffers(&gpu.device, &gpu.queue, encoder, &self.primitives, &screen);
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'static>, size: [u32; 2]) {
        self.renderer
            .render(pass, &self.primitives, &self.screen(size));
    }

    pub fn finish_frame(&mut self) {
        for id in self.freed_textures.drain(..) {
            self.renderer.free_texture(&id);
        }
    }

    fn screen(&self, size_in_pixels: [u32; 2]) -> egui_wgpu::ScreenDescriptor {
        egui_wgpu::ScreenDescriptor {
            size_in_pixels,
            pixels_per_point: self.pixels_per_point,
        }
    }
}

/// Prefers the Windows interface font, which also covers more languages.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
    if let Some(folder) = std::env::var_os("WINDIR")
        && let Ok(bytes) = std::fs::read(Path::new(&folder).join("Fonts").join("segoeui.ttf"))
    {
        fonts
            .font_data
            .insert("system".into(), Arc::new(FontData::from_owned(bytes)));
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            family.insert(0, "system".into());
        }
    }
    fonts
}

/// The interface around the viewer. Collects what the user clicked in `commands`.
pub fn show(
    ui: &mut Ui,
    status: &Status<'_>,
    dialog: Option<&mut Dialog>,
    gallery: Option<&mut Gallery>,
    thumbnails: &mut Thumbnails,
    commands: &mut Vec<Command>,
) {
    if let Some(dialog) = dialog {
        dialog::show(ui.ctx(), dialog, commands);
    }
    if status.show_bar {
        egui::Panel::bottom("bar")
            .exact_size(BAR_HEIGHT)
            .show(ui, |ui| {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    if let Some(version) = status.update {
                        let update = format!("{} {}", icon::DOWNLOAD_SIMPLE, tr("Update"));
                        let hint = tf!("VibeImage {version} is available", version = version);
                        let update = egui::Button::new(update).selected(true);
                        if ui.add(update).on_hover_text(hint).clicked() {
                            commands.push(Command::ShowUpdate);
                        }
                    }
                    let open = tr("Open (Ctrl+O)");
                    button(commands, ui, icon::FOLDER_OPEN, open, false, Command::Open);
                    if status.folder.len() > 0 {
                        button(
                            commands,
                            ui,
                            icon::SQUARES_FOUR,
                            tr("All images in the folder (G)"),
                            gallery.is_some(),
                            Command::ToggleGallery,
                        );
                    }
                    if let (Some(image), None) = (&status.image, &gallery) {
                        show_bar(ui, image, status.show_info, commands);
                    } else {
                        let new = tr("New canvas (Ctrl+N)");
                        button(
                            commands,
                            ui,
                            icon::FILE_PLUS,
                            new,
                            false,
                            Command::NewCanvas,
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            show_settings_button(ui, commands);
                        });
                    }
                });
            });
    }
    if let Some(progress) = status.conversion {
        show_conversion(ui, progress, commands);
    }
    if let Some(gallery) = gallery {
        gallery::show(ui, gallery, status.folder, thumbnails, commands);
    } else {
        if status.show_strip && status.folder.len() > 0 {
            let current = status.image.as_ref().and_then(|image| image.place);
            let current = current.map(|(position, _)| position - 1);
            gallery::show_strip(ui, status.folder, current, thumbnails, commands);
        }
        if status.show_info
            && let Some(image) = &status.image
        {
            show_info(ui.ctx(), image);
        }
    }
    if let Some(notice) = status.notice {
        egui::Area::new(egui::Id::unique("notice"))
            .anchor(egui::Align2::CENTER_BOTTOM, [0.0, -BAR_HEIGHT - 16.0])
            .interactable(false)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| ui.label(notice));
            });
    }
    if let Some(message) = status.message {
        egui::Area::new(egui::Id::unique("message"))
            .anchor(egui::Align2::CENTER_CENTER, [0.0, -BAR_HEIGHT / 2.0])
            .show(ui.ctx(), |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new(message).size(17.0).color(Color32::GRAY));
                    if status.image.is_none() {
                        show_recent(ui, status.recent, commands);
                    }
                });
            });
    }
}

fn show_conversion(ui: &Ui, (done, total): (usize, usize), commands: &mut Vec<Command>) {
    egui::Area::new(egui::Id::unique("conversion"))
        .anchor(egui::Align2::RIGHT_BOTTOM, [-12.0, -BAR_HEIGHT - 12.0])
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    let progress = done as f32 / total.max(1) as f32;
                    let text = format!("{done} / {total}");
                    ui.add(
                        egui::ProgressBar::new(progress)
                            .desired_width(180.0)
                            .text(text),
                    );
                    if ui.button(tr("Stop")).clicked() {
                        commands.push(Command::CancelConversion);
                    }
                });
            });
        });
}

fn show_recent(ui: &mut Ui, recent: &RecentFiles, commands: &mut Vec<Command>) {
    if recent.is_empty() {
        return;
    }
    ui.add_space(20.0);
    for (index, path) in recent.iter().enumerate() {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let button = egui::Button::new(name)
            .truncate()
            .frame_when_inactive(false)
            .min_size([320.0, 26.0].into());
        if ui
            .add(button)
            .on_hover_text(path.to_string_lossy())
            .clicked()
        {
            commands.push(Command::OpenRecent(index));
        }
    }
    ui.add_space(8.0);
    let clear =
        egui::Button::new(RichText::new(tr("Clear list")).weak()).frame_when_inactive(false);
    if ui.add(clear).clicked() {
        commands.push(Command::ClearRecent);
    }
}

fn show_bar(ui: &mut Ui, image: &ImageStatus<'_>, info_shown: bool, commands: &mut Vec<Command>) {
    let saves_rotation = image.is_file && image.is_reoriented;
    // Rare buttons that aren't always there need extra space.
    let needed = BAR_WIDTH
        + if saves_rotation { 150.0 } else { 0.0 }
        + if image.paused.is_some() { 60.0 } else { 0.0 };
    let is_narrow = ui.available_width() < needed;
    button(
        commands,
        ui,
        icon::CARET_LEFT,
        tr("Previous (Left)"),
        false,
        Command::Previous,
    );
    button(
        commands,
        ui,
        icon::CARET_RIGHT,
        tr("Next (Right)"),
        false,
        Command::Next,
    );
    ui.separator();
    button(
        commands,
        ui,
        icon::ARROW_COUNTER_CLOCKWISE,
        tr("Rotate left (Shift+R)"),
        false,
        Command::RotateCounterclockwise,
    );
    button(
        commands,
        ui,
        icon::ARROW_CLOCKWISE,
        tr("Rotate right (R)"),
        false,
        Command::RotateClockwise,
    );
    if !is_narrow {
        button(
            commands,
            ui,
            icon::FLIP_HORIZONTAL,
            tr("Flip horizontally (H)"),
            false,
            Command::FlipHorizontally,
        );
        button(
            commands,
            ui,
            icon::FLIP_VERTICAL,
            tr("Flip vertically (V)"),
            false,
            Command::FlipVertically,
        );
    }
    if saves_rotation {
        let save = egui::Button::new(format!("{} {}", icon::FLOPPY_DISK, tr("Save rotation")))
            .selected(true);
        if ui
            .add(save)
            .on_hover_text(tr("Save to the file (Ctrl+S)"))
            .clicked()
        {
            commands.push(Command::SaveOrientation);
        }
    }
    if let Some(paused) = image.paused {
        ui.separator();
        let (icon, hint) = if paused {
            (icon::PLAY, tr("Play (Space)"))
        } else {
            (icon::PAUSE, tr("Pause (Space)"))
        };
        button(commands, ui, icon, hint, false, Command::TogglePlayback);
    }

    ui.separator();
    let edit = egui::Button::new(if is_narrow {
        icon::PENCIL_SIMPLE.into()
    } else {
        format!("{} {}", icon::PENCIL_SIMPLE, tr("Edit"))
    });
    if ui
        .add(edit)
        .on_hover_text(tr("Open in the editor (E)"))
        .clicked()
    {
        commands.push(Command::Edit);
    }

    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        show_settings_button(ui, commands);
        if !is_narrow {
            button(
                commands,
                ui,
                icon::CORNERS_OUT,
                tr("Fullscreen (F11)"),
                false,
                Command::ToggleFullscreen,
            );
        }
        button(
            commands,
            ui,
            icon::INFO,
            tr("Image details (I)"),
            info_shown,
            Command::ToggleInfo,
        );
        if image.is_file {
            show_menu(ui, is_narrow, commands);
        }
        ui.separator();
        if !is_narrow {
            button(
                commands,
                ui,
                icon::PLUS,
                tr("Zoom in (+)"),
                false,
                Command::ZoomIn,
            );
        }
        let zoom = RichText::new(format!("{:.0}%", image.zoom * 100.0));
        let zoom_command = if image.is_fit {
            Command::ActualSize
        } else {
            Command::Fit
        };
        if ui
            .add(
                egui::Button::new(zoom)
                    .frame(false)
                    .min_size([48.0, 30.0].into()),
            )
            .on_hover_text(tr("Switch between fit (0) and 100% (1)"))
            .clicked()
        {
            commands.push(zoom_command);
        }
        if is_narrow {
            return;
        }
        button(
            commands,
            ui,
            icon::MINUS,
            tr("Zoom out (-)"),
            false,
            Command::ZoomOut,
        );
        ui.separator();
        if let Some((position, count)) = image.place {
            ui.label(RichText::new(format!("{position} / {count}")).weak());
        }
        let name = image.path.file_name().unwrap_or_default().to_string_lossy();
        ui.with_layout(
            Layout::centered_and_justified(egui::Direction::LeftToRight),
            |ui| {
                ui.add(egui::Label::new(name).truncate().selectable(false));
            },
        );
    });
}

fn show_settings_button(ui: &mut Ui, commands: &mut Vec<Command>) {
    button(
        commands,
        ui,
        icon::GEAR_SIX,
        tr("Settings (Ctrl+,)"),
        false,
        Command::ShowSettings,
    );
}

fn show_menu(ui: &mut Ui, is_narrow: bool, commands: &mut Vec<Command>) {
    let label = RichText::new(icon::DOTS_THREE).size(18.0);
    ui.menu_button(label, |ui| {
        ui.set_min_width(210.0);
        let mut item = |ui: &mut Ui, text: &str, shortcut: &str, command: Command| {
            if ui
                .add(egui::Button::new(text).shortcut_text(shortcut))
                .clicked()
            {
                commands.push(command);
                ui.close();
            }
        };
        if is_narrow {
            item(ui, tr("Flip horizontally"), "H", Command::FlipHorizontally);
            item(ui, tr("Flip vertically"), "V", Command::FlipVertically);
            item(ui, tr("Fullscreen"), "F11", Command::ToggleFullscreen);
            ui.separator();
        }
        item(ui, tr("Copy image"), "Ctrl+C", Command::CopyImage);
        item(ui, tr("Copy path"), "Ctrl+Shift+C", Command::CopyPath);
        item(ui, tr("Paste image"), "Ctrl+V", Command::Paste);
        item(ui, tr("New canvas"), "Ctrl+N", Command::NewCanvas);
        ui.separator();
        item(ui, tr("Show in Explorer"), "Ctrl+E", Command::ShowInFolder);
        item(ui, tr("Convert or resize"), "", Command::Convert);
        item(ui, tr("Print"), "Ctrl+P", Command::Print);
        ui.separator();
        item(ui, tr("Filmstrip"), "T", Command::ToggleFilmstrip);
        item(ui, tr("Slideshow"), "F5", Command::ToggleSlideshow);
        ui.separator();
        item(ui, tr("Rename"), "F2", Command::Rename);
        item(ui, tr("Delete"), tr("Del"), Command::Delete);
    });
}

fn button(
    commands: &mut Vec<Command>,
    ui: &mut Ui,
    icon: &str,
    hint: &str,
    selected: bool,
    command: Command,
) {
    let label = RichText::new(icon).size(18.0);
    let button = egui::Button::selectable(selected, label).min_size([32.0, 30.0].into());
    if ui.add(button).on_hover_text(hint).clicked() {
        commands.push(command);
    }
}

fn show_info(context: &Context, image: &ImageStatus<'_>) {
    egui::Window::new(tr("Image details"))
        .anchor(egui::Align2::RIGHT_TOP, [-12.0, 12.0])
        .collapsible(false)
        .resizable(false)
        .title_bar(false)
        .show(context, |ui| {
            egui::Grid::new("details")
                .num_columns(2)
                .spacing([16.0, 6.0])
                .show(ui, |ui| {
                    let Size { width, height } = image.size;
                    let megapixels = f64::from(width) * f64::from(height) / 1e6;
                    row(
                        ui,
                        tr("Size"),
                        &format!("{width} × {height} ({megapixels:.1} MP)"),
                    );
                    row(ui, tr("Format"), image.format.name());
                    row(ui, tr("File size"), &readable_bytes(image.file_size));
                    if let Some(folder) = image.path.parent().filter(|p| p.is_absolute()) {
                        row(ui, tr("Folder"), &folder.to_string_lossy());
                    }
                    for entry in image.details {
                        row(ui, tr(entry.label), &entry.value);
                    }
                });
        });
}

fn row(ui: &mut Ui, label: &str, value: &str) {
    ui.label(RichText::new(label).weak());
    ui.add(egui::Label::new(value).truncate());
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
