mod controls;
mod dialog;
mod gallery;
mod info;
pub mod parts;
mod settings;
mod shortcuts;
mod welcome;

use std::{path::Path, sync::Arc};

use codec::{Format, MetadataEntry};
use egui::{
    Align2, Area, CentralPanel, Context, Frame, Id, Label, Popup, ProgressBar, Rect, RichText, Ui,
    Vec2,
};
use egui_phosphor::regular as icon;
use library::{RecentFiles, Settings};
use pixels::Size;
use style::{ColorTheme, Message, UpdateAnswer, UpdateCard};
use winit::{event::WindowEvent, window::Window};

use crate::language::tr;
use crate::{
    command::Command,
    folder::Folder,
    gpu::{Gpu, SURFACE_FORMAT},
    thumbnails::Thumbnails,
};

pub use controls::{BOTTOM_HEIGHT, Controls, REST, TOP_HEIGHT};
pub use dialog::Dialog;
pub use gallery::{Gallery, STRIP_HEIGHT};
pub use settings::UpdateCheck;
pub use shortcuts::Group as ShortcutGroup;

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
    /// Of the file that is open, even if it can't be shown.
    pub name: String,
    pub is_welcome: bool,
    pub error: Option<&'a str>,
    pub recent: &'a RecentFiles,
    pub accent: ColorTheme,
    pub show_info: bool,
    pub controls: Controls,
    pub is_fullscreen: bool,
    pub folder: &'a Folder,
    pub has_strip: bool,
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
        let mut fonts = style::fonts();
        egui_phosphor::add_to_fonts(&mut fonts, egui_phosphor::Variant::Regular);
        context.set_fonts(fonts);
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

    pub fn set_accent(&self, accent: ColorTheme) {
        style::apply(&self.context, accent);
    }

    pub fn has_popup(&self) -> bool {
        Popup::is_any_open(&self.context)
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
        // Some can be left from a frame that couldn't be drawn.
        self.freed_textures
            .extend(std::mem::take(&mut output.textures_delta.free));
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

/// The interface around the viewer. Collects what the user clicked in `commands`, and returns the
/// part of the window that shows the picture.
pub fn show(
    ui: &mut Ui,
    status: &Status<'_>,
    dialog: Option<&mut Dialog>,
    gallery: Option<&mut Gallery>,
    thumbnails: &mut Thumbnails,
    commands: &mut Vec<Command>,
) -> Rect {
    if let Some(dialog) = dialog {
        dialog::show(ui.ctx(), dialog, commands);
    }
    if let Some(progress) = status.conversion {
        show_conversion(ui.ctx(), progress, commands);
    }
    if let Some(gallery) = gallery {
        gallery::show(ui, gallery, status.folder, thumbnails, commands);
        return ui.ctx().content_rect();
    }
    if status.is_welcome {
        CentralPanel::default()
            .frame(Frame::new())
            .show(ui, |ui| welcome::show(ui, status, thumbnails, commands));
        return ui.ctx().content_rect();
    }
    controls::show(ui, status, thumbnails, commands);
    let picture = ui.available_rect_before_wrap();
    if let Some(error) = status.error {
        show_error(ui.ctx(), picture, error);
    }
    if status.show_info
        && let Some(image) = &status.image
    {
        info::show(ui.ctx(), image, Vec2::new(12.0, TOP_HEIGHT + 8.0));
    }
    picture
}

/// For files that can't be shown while there are others to go on with.
fn show_error(context: &Context, picture: Rect, error: &str) {
    Area::new(Id::unique("error"))
        .fixed_pos(picture.center())
        .pivot(Align2::CENTER_CENTER)
        .interactable(false)
        .show(context, |ui| {
            ui.set_max_width((picture.width() - 80.0).clamp(200.0, 520.0));
            ui.vertical_centered(|ui| {
                let symbol = RichText::new(icon::IMAGE_BROKEN).size(48.0);
                ui.label(symbol.color(style::TEXT_DIM));
                ui.add(Label::new(RichText::new(error).size(15.0)).wrap());
            });
        });
}

fn show_conversion(context: &Context, (done, total): (usize, usize), commands: &mut Vec<Command>) {
    Area::new(Id::unique("conversion"))
        .anchor(Align2::LEFT_BOTTOM, [16.0, -BOTTOM_HEIGHT - 16.0])
        .show(context, |ui| {
            style::card_frame().show(ui, |ui| {
                ui.set_width(260.0);
                ui.label(RichText::new(tr("Converting…")).strong());
                let progress = done as f32 / total.max(1) as f32;
                ui.add(ProgressBar::new(progress).desired_height(8.0));
                ui.horizontal(|ui| {
                    let count = RichText::new(format!("{done} / {total}")).small();
                    ui.label(count.color(style::TEXT_DIM));
                    ui.add_space(8.0);
                    if style::text_link(ui, tr("Stop")).clicked() {
                        commands.push(Command::CancelConversion);
                    }
                });
            });
        });
}

/// What can be open over both the viewer and the editor.
#[derive(Debug)]
pub struct Windows<'a> {
    /// `None` while the settings are closed.
    pub settings: Option<&'a mut Settings>,
    pub check: UpdateCheck<'a>,
    pub shows_shortcuts: bool,
    pub in_editor: bool,
    pub update: Option<UpdateCard<'a>>,
    pub message: Option<&'a Message>,
}

impl Windows<'_> {
    pub fn show(&mut self, ui: &Ui, picture: Rect, commands: &mut Vec<Command>) {
        let context = ui.ctx();
        if let Some(settings) = &mut self.settings {
            let mut is_open = true;
            settings::show(context, &mut is_open, settings, self.check, commands);
            if !is_open {
                commands.push(Command::ToggleSettings);
            }
        }
        if self.shows_shortcuts {
            let mut is_open = true;
            shortcuts::show(context, &mut is_open, self.in_editor);
            if !is_open {
                commands.push(Command::ToggleShortcuts);
            }
        }
        if let Some(card) = self.update {
            let answer = card.show(context, Vec2::new(16.0, BOTTOM_HEIGHT + 16.0));
            commands.extend(answer.map(|answer| match answer {
                UpdateAnswer::Update => Command::InstallUpdate,
                UpdateAnswer::Later => Command::PostponeUpdate,
                UpdateAnswer::Skip => Command::SkipUpdate,
                UpdateAnswer::CancelDownload => Command::CancelUpdate,
            }));
        }
        if let Some(message) = self.message {
            message.show(ui, picture);
        }
    }
}
