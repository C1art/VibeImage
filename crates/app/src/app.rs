mod browsing;
mod editing;
mod file_actions;
mod updating;

use std::{
    collections::HashMap,
    env, io,
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use codec::{CodecError, MetadataEntry};
use library::{Library, ThemeChoice, WheelAction};
use pixels::Rgba8;
use render::{Checkerboard, ImageView, Sampling};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy},
    keyboard::ModifiersState,
    window::{CursorIcon, Fullscreen, Theme, Window, WindowId},
};

use crate::language::{key, tr};
use crate::tf;
use crate::{
    command::Command,
    editor::{Close, Editor, EditorSource},
    files,
    folder::Folder,
    gpu::{Gpu, GpuError, WindowSurface},
    language,
    loader::{AppEvent, LoadedImage, Loader},
    platform,
    player::Player,
    thumbnails::Thumbnails,
    ui::{self, BAR_HEIGHT, Dialog, Gallery, ImageStatus, Interface, STRIP_HEIGHT, Status},
    view::{Placement, Point, View},
};

use browsing::Conversion;
use updating::UpdateState;

const ZOOM_STEP: f32 = 1.25;
const NOTICE_DURATION: Duration = Duration::from_secs(3);
const FRAME_RETRY: Duration = Duration::from_millis(250);
const DOUBLE_CLICK: Duration = Duration::from_millis(400);
/// From here on, single pixels are worth seeing as squares.
const SHARP_FROM_SCALE: f32 = 2.0;
const WELCOME: &str = key("Drop an image here, or press Ctrl+O to open one");
/// Makes the app report its startup time and quit; used by the startup benchmark.
pub const BENCHMARK_VARIABLE: &str = "VIBEIMAGE_STARTUP_BENCHMARK";

/// The image being looked at.
struct Shown {
    /// Only a display name if this isn't a file.
    path: PathBuf,
    is_file: bool,
    image: LoadedImage,
    details: Vec<MetadataEntry>,
    view: View,
}

/// An image next to the current one.
enum Preloaded {
    /// Dropping the token cancels loading that hasn't started yet.
    Waiting {
        _token: Arc<()>,
    },
    Ready(LoadedImage),
}

#[derive(Default)]
struct Pointer {
    position: Point,
    dragging: bool,
    /// Scrolling that wasn't enough for a whole step yet; touchpads report tiny ones.
    scrolled: f32,
    last_click: Option<(Instant, Point)>,
}

pub struct App {
    started: Instant,
    benchmark: bool,
    loader: Loader,
    window: Option<Arc<Window>>,
    gpu: Option<Gpu>,
    surface: Option<WindowSurface>,
    /// Created after the first image is on screen, so it doesn't delay it.
    interface: Option<Interface>,
    /// What the user asked to see; `shown` follows once it has loaded.
    requested: Option<PathBuf>,
    shown: Option<Shown>,
    preloaded: HashMap<PathBuf, Preloaded>,
    folder: Folder,
    thumbnails: Thumbnails,
    /// Open while the user looks at the whole folder.
    gallery: Option<Gallery>,
    /// When the next image follows, while a slideshow runs.
    slideshow: Option<Instant>,
    conversion: Option<Conversion>,
    message: Option<String>,
    /// Short-lived feedback, and when it disappears.
    notice: Option<(String, Instant)>,
    dialog: Option<Dialog>,
    editor: Option<Editor>,
    /// Tells editors apart, as results can arrive after theirs was closed.
    editor_session: u64,
    /// Set once the user has decided to close the window from within the editor.
    quitting: bool,
    /// A project that was read before the graphics device was ready.
    waiting_project: Option<EditorSource>,
    update: UpdateState,
    proxy: EventLoopProxy<AppEvent>,
    library: Library,
    show_info: bool,
    pointer: Pointer,
    modifiers: ModifiersState,
    interface_wake: Option<Instant>,
    failure: Option<GpuError>,
}

impl App {
    pub fn new(
        started: Instant,
        path: Option<PathBuf>,
        proxy: EventLoopProxy<AppEvent>,
    ) -> io::Result<Self> {
        let loader = Loader::start(&proxy)?;
        match &path {
            Some(path) if files::is_project(path) => {
                let path = path.clone();
                loader.run_file_job(move || Some(files::open_project(path)));
            }
            Some(path) => loader.load(path),
            None => {}
        }
        let path = path.filter(|path| !files::is_project(path));
        loader.run_file_job(|| Some(files::load_library()));
        Ok(Self {
            started,
            benchmark: env::var_os(BENCHMARK_VARIABLE).is_some(),
            loader,
            window: None,
            gpu: None,
            surface: None,
            interface: None,
            message: path.is_none().then(|| WELCOME.to_owned()),
            requested: path,
            shown: None,
            preloaded: HashMap::new(),
            folder: Folder::default(),
            thumbnails: Thumbnails::new(proxy.clone()),
            gallery: None,
            slideshow: None,
            conversion: None,
            notice: None,
            dialog: None,
            editor: None,
            editor_session: 0,
            quitting: false,
            waiting_project: None,
            update: UpdateState::default(),
            proxy,
            library: Library::default(),
            show_info: false,
            pointer: Pointer::default(),
            modifiers: ModifiersState::empty(),
            interface_wake: None,
            failure: None,
        })
    }

    /// Hides the window and completes whatever is still being written.
    pub fn finish(mut self) -> Result<(), GpuError> {
        self.interface = None;
        self.editor = None;
        self.surface = None;
        self.window = None;
        if let Some(error) = self.failure {
            return Err(error);
        }
        if let Some(conversion) = self.conversion {
            conversion.finish();
        }
        self.loader.finish();
        Ok(())
    }

    fn open(&mut self, path: PathBuf) {
        if files::is_project(&path) {
            self.loader
                .run_file_job(move || Some(files::open_project(path)));
            return;
        }
        self.gallery = None;
        self.requested = Some(path.clone());
        match self.preloaded.remove(&path) {
            Some(Preloaded::Ready(image)) => self.show(path, image, true),
            Some(waiting) => {
                self.preloaded.insert(path, waiting);
            }
            None => self.loader.load(&path),
        }
    }

    fn show(&mut self, path: PathBuf, image: LoadedImage, is_file: bool) {
        if is_file && self.folder.position(&path).is_none() {
            self.loader.list_folder(&path);
        }
        let replaced = self.shown.replace(Shown {
            view: View::new(image.gpu.size(), self.viewport()),
            details: image.metadata.entries(),
            image,
            is_file,
            path,
        });
        self.update_title();
        if is_file
            && !self.benchmark
            && let Some(shown) = &self.shown
        {
            self.remember(&shown.path);
        }
        if let Some(replaced) = replaced.filter(|replaced| replaced.is_file)
            && !self.is_shown(&replaced.path)
        {
            self.preloaded
                .insert(replaced.path, Preloaded::Ready(replaced.image));
        }
        self.message = None;
        self.preload_neighbors();
        self.request_redraw();
    }

    fn is_shown(&self, path: &Path) -> bool {
        self.shown.as_ref().is_some_and(|shown| shown.path == path)
    }

    fn update_title(&self) {
        let Some(window) = &self.window else { return };
        if let Some(editor) = &self.editor {
            window.set_title(&format!("{} - VibeImage", editor.name));
            return;
        }
        match self.shown.as_ref().and_then(|shown| shown.path.file_name()) {
            Some(name) => window.set_title(&format!("{} - VibeImage", name.to_string_lossy())),
            None => window.set_title("VibeImage"),
        }
    }

    fn is_dark(&self) -> bool {
        match self.library.settings.theme {
            ThemeChoice::Dark => true,
            ThemeChoice::Light => false,
            ThemeChoice::System => {
                self.window.as_ref().and_then(|window| window.theme()) != Some(Theme::Light)
            }
        }
    }

    fn apply_settings(&self) {
        language::set(self.library.settings.language);
        self.apply_theme();
    }

    fn apply_theme(&self) {
        let theme = match self.library.settings.theme {
            ThemeChoice::System => None,
            ThemeChoice::Light => Some(Theme::Light),
            ThemeChoice::Dark => Some(Theme::Dark),
        };
        if let Some(window) = &self.window {
            window.set_theme(theme);
        }
        if let Some(interface) = &self.interface {
            interface.set_dark(self.is_dark());
        }
    }

    fn notify(&mut self, text: String) {
        self.notice = Some((text, Instant::now() + NOTICE_DURATION));
    }

    fn preload_neighbors(&mut self) {
        let Some(shown) = self.shown.as_ref().filter(|shown| shown.is_file) else {
            return;
        };
        let neighbors: Vec<PathBuf> = [1, -1]
            .into_iter()
            .filter_map(|step| self.folder.neighbor(&shown.path, step))
            .map(Path::to_owned)
            .collect();
        self.preloaded
            .retain(|path, _| neighbors.contains(path) || self.requested.as_ref() == Some(path));
        for path in neighbors {
            if !self.preloaded.contains_key(&path) {
                let token = Arc::new(());
                self.loader.preload(&path, Arc::downgrade(&token));
                self.preloaded
                    .insert(path, Preloaded::Waiting { _token: token });
            }
        }
    }

    fn browse(&mut self, step: isize) {
        let current = self
            .requested
            .as_deref()
            .or(self.shown.as_ref().map(|shown| shown.path.as_path()));
        let neighbor = current.and_then(|path| self.folder.neighbor(path, step));
        if let Some(path) = neighbor.map(Path::to_owned) {
            if self.slideshow.is_some() {
                self.slideshow = Some(Instant::now() + browsing::SLIDE_DURATION);
            }
            self.open(path);
        }
    }

    fn run(&mut self, command: Command) {
        match command {
            Command::Next => self.browse(1),
            Command::Previous => self.browse(-1),
            Command::ToggleInfo => self.show_info = !self.show_info,
            Command::ToggleFullscreen => self.set_fullscreen(!self.is_fullscreen()),
            Command::LeaveFullscreen => {
                self.slideshow = None;
                self.set_fullscreen(false);
            }
            Command::TogglePlayback => {
                if let Some(player) = self.shown.as_mut().and_then(|s| s.image.player.as_mut()) {
                    player.toggle_paused();
                }
            }
            _ if self.run_file_command(command) || self.run_browsing_command(command) => {}
            _ => {
                if let Some(Shown { view, .. }) = &mut self.shown {
                    change_view(view, command);
                }
            }
        }
        self.request_redraw();
    }

    fn is_fullscreen(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|window| window.fullscreen().is_some())
    }

    fn set_fullscreen(&self, on: bool) {
        if let Some(window) = &self.window {
            window.set_fullscreen(on.then_some(Fullscreen::Borderless(None)));
        }
    }

    fn request_redraw(&self) {
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    /// The part of the window that belongs to the image.
    fn viewport(&self) -> [f32; 2] {
        let Some(window) = &self.window else {
            return [1.0, 1.0];
        };
        let size = window.inner_size();
        let bar = if self.is_fullscreen() {
            0.0
        } else {
            let strip = if self.library.settings.filmstrip {
                STRIP_HEIGHT
            } else {
                0.0
            };
            ((BAR_HEIGHT + strip) * window.scale_factor() as f32).round()
        };
        [
            (size.width as f32).max(1.0),
            (size.height as f32 - bar).max(1.0),
        ]
    }

    fn update_viewport(&mut self) {
        let viewport = self.viewport();
        if let Some(shown) = &mut self.shown {
            shown.view.set_viewport(viewport);
        }
    }

    fn draw(&mut self, event_loop: &ActiveEventLoop) {
        self.update_viewport();
        let (Some(window), Some(gpu)) = (self.window.clone(), self.gpu.clone()) else {
            return;
        };
        if self.editor.is_none()
            && self.gallery.is_none()
            && let Some(shown) = &mut self.shown
            && let Some(player) = &mut shown.image.player
            && let Some(frame) = player.advance(Instant::now())
        {
            shown.image.gpu = frame;
        }
        let commands = self.update_interface(&gpu, &window);
        if self.quitting {
            event_loop.exit();
            return;
        }
        let dark = self.is_dark();

        let Some(surface) = &mut self.surface else {
            return;
        };
        let Some(frame) = surface.next_frame(&gpu) else {
            if surface.failed() {
                self.interface_wake = Some(Instant::now() + FRAME_RETRY);
            }
            // Clicks count even if their effect can't be shown yet.
            for command in commands {
                self.run(command);
            }
            return;
        };

        let size = surface.size();
        let pixel_size = [size[0] as u32, size[1] as u32];
        let images: Vec<_> = match &self.editor {
            Some(editor) => editor.canvas_images().collect(),
            None if self.gallery.is_some() => Vec::new(),
            None => self
                .shown
                .as_ref()
                .map(|shown| (&shown.image.gpu, shown.view.placement(), shown.view.scale()))
                .into_iter()
                .collect(),
        };
        for &(image, placement, scale) in &images {
            let scale_factor = window.scale_factor() as f32;
            let view = image_view(placement, scale, size, scale_factor, dark);
            gpu.renderer.set_view(image, &view);
        }

        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        if let Some(interface) = &mut self.interface {
            interface.prepare(&gpu, &mut encoder, pixel_size);
        }
        {
            let target = frame.texture.create_view(&Default::default());
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("window"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &target,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(background(dark)),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            for (image, ..) in &images {
                gpu.renderer.draw(&mut pass, image);
            }
            if let Some(interface) = &self.interface {
                interface.draw(&mut pass, pixel_size);
            }
        }
        gpu.queue.submit([encoder.finish()]);
        window.pre_present_notify();
        gpu.queue.present(frame);
        if let Some(interface) = &mut self.interface {
            interface.finish_frame();
        } else {
            self.after_first_frame(event_loop, &gpu, &window);
        }
        for command in commands {
            self.run(command);
        }
    }

    fn after_first_frame(&mut self, event_loop: &ActiveEventLoop, gpu: &Gpu, window: &Window) {
        window.set_visible(true);
        if self.benchmark {
            println!("{}", self.started.elapsed().as_micros());
            event_loop.exit();
            return;
        }
        self.interface = Some(Interface::new(gpu, window));
        self.apply_settings();
        window.request_redraw();
    }

    fn update_interface(&mut self, gpu: &Gpu, window: &Arc<Window>) -> Vec<Command> {
        let show_bar = !self.is_fullscreen();
        self.notice.take_if(|(_, end)| *end <= Instant::now());
        let Some(interface) = &mut self.interface else {
            return Vec::new();
        };
        if let Some(editor) = &mut self.editor {
            let notice = self.notice.as_ref().map(|(text, _)| text.as_str());
            let mut actions = Vec::new();
            let repaint_after = interface.update(gpu, window, |ui| {
                actions.extend(editor.show(ui, notice));
            });
            self.interface_wake = Instant::now().checked_add(repaint_after);
            for action in actions {
                self.run_editor_action(action);
            }
            return Vec::new();
        }
        let image = self.shown.as_ref().map(|shown| ImageStatus {
            path: &shown.path,
            size: shown.image.gpu.size(),
            format: shown.image.format,
            file_size: shown.image.file_size,
            details: &shown.details,
            place: self
                .folder
                .position(&shown.path)
                .map(|position| (position + 1, self.folder.len())),
            zoom: shown.view.scale(),
            is_fit: shown.view.is_fit(),
            is_file: shown.is_file,
            is_reoriented: shown.view.is_reoriented(),
            paused: shown.image.player.as_ref().and_then(Player::paused),
        });
        let status = Status {
            image,
            message: self.message.as_deref().map(|message| {
                // Set before the language is known.
                if message == WELCOME {
                    tr(WELCOME)
                } else {
                    message
                }
            }),
            notice: self.notice.as_ref().map(|(text, _)| text.as_str()),
            recent: &self.library.recent,
            show_info: self.show_info,
            show_bar,
            update: self.update.available(),
            folder: &self.folder,
            show_strip: self.library.settings.filmstrip && show_bar,
            conversion: self.conversion.as_ref().map(Conversion::state),
        };
        let mut commands = Vec::new();
        let repaint_after = interface.update(gpu, window, |ui| {
            ui::show(
                ui,
                &status,
                self.dialog.as_mut(),
                self.gallery.as_mut(),
                &mut self.thumbnails,
                &mut commands,
            );
        });
        self.thumbnails.finish_frame();
        self.interface_wake = Instant::now().checked_add(repaint_after);
        commands
    }

    /// There is something to show, or nothing that is worth waiting for.
    fn is_ready_to_appear(&self) -> bool {
        self.surface.is_some()
            && (self.shown.is_some() || self.message.is_some() || self.gallery.is_some())
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: GpuError) {
        self.failure = Some(error);
        event_loop.exit();
    }

    fn on_mouse_button(&mut self, state: ElementState, button: MouseButton) {
        match (button, state) {
            (MouseButton::Left, ElementState::Pressed) => {
                let now = Instant::now();
                let position = self.pointer.position;
                let is_double = self.pointer.last_click.is_some_and(|(time, place)| {
                    now - time < DOUBLE_CLICK
                        && (0..2).all(|axis| (place[axis] - position[axis]).abs() < 6.0)
                });
                self.pointer.dragging = !is_double;
                self.pointer.last_click = (!is_double).then_some((now, position));
                if is_double && let Some(shown) = &mut self.shown {
                    shown.view.toggle_actual_size(position);
                    self.request_redraw();
                }
            }
            (MouseButton::Left, ElementState::Released) => self.pointer.dragging = false,
            (MouseButton::Back, ElementState::Pressed) => self.browse(-1),
            (MouseButton::Forward, ElementState::Pressed) => self.browse(1),
            _ => {}
        }
        self.update_cursor();
    }

    fn on_cursor_moved(&mut self, position: Point) {
        let previous = self.pointer.position;
        self.pointer.position = position;
        if self.pointer.dragging
            && let Some(shown) = &mut self.shown
        {
            shown
                .view
                .pan([position[0] - previous[0], position[1] - previous[1]]);
            self.request_redraw();
        }
    }

    fn on_scroll(&mut self, delta: MouseScrollDelta) {
        let steps = match delta {
            MouseScrollDelta::LineDelta(_, y) => y,
            MouseScrollDelta::PixelDelta(delta) => delta.y as f32 / 60.0,
        };
        let browses =
            (self.library.settings.wheel == WheelAction::Browse) != self.modifiers.control_key();
        if browses {
            let scrolled = &mut self.pointer.scrolled;
            if *scrolled * steps < 0.0 {
                *scrolled = 0.0;
            }
            *scrolled += steps;
            if scrolled.abs() >= 1.0 {
                let step = if *scrolled > 0.0 { -1 } else { 1 };
                *scrolled = 0.0;
                self.browse(step);
            }
        } else if let Some(shown) = &mut self.shown {
            shown
                .view
                .zoom_by(ZOOM_STEP.powf(steps), self.pointer.position);
            self.request_redraw();
        }
    }

    fn update_cursor(&self) {
        if let Some(window) = &self.window {
            let grabbing =
                self.pointer.dragging && self.shown.as_ref().is_some_and(|s| s.view.can_pan());
            window.set_cursor(if grabbing {
                CursorIcon::Grabbing
            } else {
                CursorIcon::Default
            });
        }
    }
}

impl ApplicationHandler<AppEvent> for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        // Hidden until the first frame is ready, which avoids a flash of empty window.
        let attributes = Window::default_attributes()
            .with_title("VibeImage")
            .with_inner_size(LogicalSize::new(1200.0, 800.0))
            .with_min_inner_size(LogicalSize::new(640.0, 400.0))
            .with_visible(false);
        match event_loop.create_window(platform::with_icon(attributes)) {
            Ok(window) => {
                platform::set_dialog_owner(&window);
                self.window = Some(Arc::new(window));
            }
            Err(error) => self.fail(event_loop, GpuError::Surface(error.to_string())),
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: AppEvent) {
        match event {
            AppEvent::GpuReady(Err(error)) => return self.fail(event_loop, error),
            AppEvent::GpuReady(Ok(gpu)) => {
                let Some(window) = self.window.clone() else {
                    return;
                };
                match WindowSurface::new(&gpu, window) {
                    Ok(surface) => self.surface = Some(surface),
                    Err(error) => return self.fail(event_loop, error),
                }
                self.gpu = Some(gpu);
                if let Some(project) = self.waiting_project.take() {
                    self.start_editor(project);
                }
            }
            AppEvent::ImageLoaded { path, result } => {
                if self.requested.as_ref() == Some(&path) {
                    self.preloaded.remove(&path);
                    match result {
                        Ok(image) => self.show(path, image, true),
                        Err(error) => {
                            if let CodecError::Io(cause) = &error
                                && cause.kind() == io::ErrorKind::NotFound
                            {
                                self.forget_recent(&path);
                            }
                            let name = path.file_name().unwrap_or_default().to_string_lossy();
                            self.message = Some(tf!(
                                "Can't open {name}: {error}",
                                name = name,
                                error = error
                            ));
                            self.shown = None;
                            if self.folder.position(&path).is_none() {
                                self.loader.list_folder(&path);
                            }
                        }
                    }
                } else if let (Some(waiting), Ok(image)) = (self.preloaded.get_mut(&path), result) {
                    *waiting = Preloaded::Ready(image);
                } else {
                    // Failed or outdated; if the user goes there, it is loaded again.
                    self.preloaded.remove(&path);
                }
            }
            AppEvent::Editor { session, .. } if session != self.editor_session => {}
            AppEvent::Editor { event, .. } => {
                if let Some(failure) = self
                    .editor
                    .as_mut()
                    .and_then(|editor| editor.on_worker_event(event))
                {
                    self.notify(failure);
                }
            }
            AppEvent::FolderOpened { path, folder } => {
                self.preloaded.remove(&path);
                if self.requested.as_ref() == Some(&path) {
                    self.open_folder(folder);
                }
            }
            AppEvent::Thumbnail(thumbnail) => self.thumbnails.on_loaded(thumbnail),
            AppEvent::Converted(progress) => self.on_converted(progress),
            AppEvent::FileTask(result) => self.on_file_result(result),
            AppEvent::FolderListed { path, folder } => {
                if self.requested.as_ref() == Some(&path) {
                    self.folder = folder;
                    if let Some(gallery) = &mut self.gallery {
                        *gallery = Gallery::new(self.folder.position(&path).unwrap_or(0));
                    }
                    self.preload_neighbors();
                }
            }
        }
        if self.interface.is_some() {
            self.request_redraw();
        } else if self.is_ready_to_appear() {
            // Hidden windows get no redraw events, so the first frame is drawn directly.
            self.draw(event_loop);
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone() else {
            return;
        };
        if let Some(interface) = &mut self.interface
            && !matches!(event, WindowEvent::RedrawRequested)
            && interface.on_window_event(&window, &event).repaint
        {
            window.request_redraw();
        }
        let interface_has_pointer = self
            .interface
            .as_ref()
            .is_some_and(Interface::wants_pointer);
        let interface_has_keyboard = self
            .interface
            .as_ref()
            .is_some_and(Interface::wants_keyboard);

        match event {
            WindowEvent::CloseRequested => match &mut self.editor {
                Some(editor) => {
                    if let Some(action) = editor.request_close(Close::App) {
                        self.run_editor_action(action);
                    }
                    self.request_redraw();
                }
                None => event_loop.exit(),
            },
            WindowEvent::RedrawRequested => self.draw(event_loop),
            WindowEvent::Resized(size) => {
                if let (Some(surface), Some(gpu)) = (&mut self.surface, &self.gpu) {
                    surface.resize(gpu, size);
                }
                self.request_redraw();
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::ThemeChanged(_) => self.apply_theme(),
            WindowEvent::DroppedFile(path) => self.open_or_add(path),
            WindowEvent::KeyboardInput { event, .. }
                if event.state.is_pressed()
                    && !interface_has_keyboard
                    // The viewer's dialogs wait until the editor is closed.
                    && (self.dialog.is_none() || self.editor.is_some()) =>
            {
                if let Some(editor) = &mut self.editor {
                    if let Some(action) = editor.on_key(&event, self.modifiers) {
                        self.run_editor_action(action);
                    }
                    self.request_redraw();
                } else if self.gallery.is_some() {
                    self.on_gallery_key(&event);
                } else if let Some(command) = Command::from_key(&event, self.modifiers) {
                    self.run(command);
                }
            }
            // The editor and the gallery get their pointer input through the interface.
            _ if self.editor.is_some() || self.gallery.is_some() => {}
            WindowEvent::CursorMoved { position, .. } => {
                self.on_cursor_moved([position.x as f32, position.y as f32]);
            }
            WindowEvent::MouseInput { state, button, .. }
                if !interface_has_pointer || !state.is_pressed() =>
            {
                self.on_mouse_button(state, button);
            }
            WindowEvent::MouseWheel { delta, .. } if !interface_has_pointer => {
                self.on_scroll(delta);
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let animation = self
            .shown
            .as_ref()
            .filter(|_| self.editor.is_none() && self.gallery.is_none())
            .and_then(|shown| shown.image.player.as_ref()?.next_wake());
        let notice = self.notice.as_ref().map(|(_, end)| *end);
        self.advance_slideshow();
        let wake = [animation, self.interface_wake, notice, self.slideshow]
            .into_iter()
            .flatten()
            .min();
        match wake {
            Some(time) if time <= Instant::now() => {
                self.interface_wake = None;
                self.request_redraw();
                event_loop.set_control_flow(ControlFlow::Wait);
            }
            Some(time) => event_loop.set_control_flow(ControlFlow::WaitUntil(time)),
            None => event_loop.set_control_flow(ControlFlow::Wait),
        }
    }
}

fn change_view(view: &mut View, command: Command) {
    let center = view.center();
    match command {
        Command::ZoomIn => view.zoom_by(ZOOM_STEP, center),
        Command::ZoomOut => view.zoom_by(1.0 / ZOOM_STEP, center),
        Command::Fit => view.fit(),
        Command::ActualSize => view.zoom_to(1.0, center),
        Command::RotateClockwise => view.rotate_clockwise(),
        Command::RotateCounterclockwise => view.rotate_counterclockwise(),
        Command::FlipHorizontally => view.flip_horizontally(),
        Command::FlipVertically => view.flip_vertically(),
        _ => {}
    }
}

fn image_view(
    placement: Placement,
    scale: f32,
    target_size: [f32; 2],
    scale_factor: f32,
    dark: bool,
) -> ImageView {
    let gray = |value| Rgba8([value, value, value, 255]);
    let (light_cell, dark_cell) = if dark { (52, 40) } else { (255, 229) };
    ImageView {
        axis_x: placement.axis_x,
        axis_y: placement.axis_y,
        origin: placement.origin,
        target_size,
        sampling: if scale >= SHARP_FROM_SCALE {
            Sampling::Sharp
        } else {
            Sampling::Smooth
        },
        checkerboard: Checkerboard {
            cell: 8.0 * scale_factor,
            light: gray(light_cell),
            dark: gray(dark_cell),
        },
    }
}

fn background(dark: bool) -> wgpu::Color {
    let level = if dark { 0.085 } else { 0.94 };
    wgpu::Color {
        r: level,
        g: level,
        b: level,
        a: 1.0,
    }
}
