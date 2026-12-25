mod browsing;
mod editing;
mod file_actions;
mod input;
mod updating;
mod window;

use std::{
    collections::HashMap,
    env, io,
    path::{Path, PathBuf},
    sync::Arc,
    thread,
    time::{Duration, Instant},
};

use codec::{CodecError, MetadataEntry};
use library::Library;
use pixels::Rgba8;
use render::{Checkerboard, ImageView, Sampling};
use style::{ColorTheme, Message};
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::WindowEvent,
    event_loop::{ActiveEventLoop, ControlFlow, EventLoopProxy},
    keyboard::ModifiersState,
    window::{Fullscreen, Theme, Window, WindowId},
};

use crate::tf;
use crate::{
    command::Command,
    editor::{Close, Editor, EditorSource},
    files,
    folder::Folder,
    gpu::{Gpu, GpuError, WindowSurface},
    loader::{AppEvent, LoadedImage, Loader},
    platform,
    player::Player,
    single_instance::Listener,
    thumbnails::Thumbnails,
    ui::{self, Controls, Dialog, Gallery, ImageStatus, Interface, Status, Windows},
    view::{Placement, View},
};

use browsing::Conversion;
use input::Pointer;
use updating::UpdateState;
use window::WindowState;

const ZOOM_STEP: f32 = 1.25;
const FRAME_RETRY: Duration = Duration::from_millis(250);
/// From here on, squares are drawn where single pixels should be visible.
const SHARP_FROM_SCALE: f32 = 2.0;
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
    Waiting(Arc<()>),
    Ready(Box<LoadedImage>),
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
    /// Why the requested image can't be shown.
    error: Option<String>,
    /// Short-lived feedback.
    message: Option<Message>,
    settings_open: bool,
    shortcuts_open: bool,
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
    is_library_loaded: bool,
    /// Library changes that haven't been written yet. What is read before that is outdated.
    pending_changes: usize,
    window_state: WindowState,
    /// The color that the icon of the window has.
    icon: ColorTheme,
    /// Only while files should open in this window.
    listener: Option<Listener>,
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
            error: None,
            message: None,
            settings_open: false,
            shortcuts_open: false,
            requested: path,
            shown: None,
            preloaded: HashMap::new(),
            folder: Folder::default(),
            thumbnails: Thumbnails::new(proxy.clone()),
            gallery: None,
            slideshow: None,
            conversion: None,
            dialog: None,
            editor: None,
            editor_session: 0,
            quitting: false,
            waiting_project: None,
            update: UpdateState::default(),
            proxy,
            library: Library::default(),
            is_library_loaded: false,
            pending_changes: 0,
            window_state: WindowState::default(),
            icon: ColorTheme::Purple,
            listener: None,
            show_info: false,
            pointer: Pointer::default(),
            modifiers: ModifiersState::empty(),
            interface_wake: None,
            failure: None,
        })
    }

    /// Hides the window and completes whatever is still being written.
    pub fn finish(mut self) -> Result<(), GpuError> {
        self.save_window();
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
        let previous = self.requested.replace(path.clone());
        if previous.as_ref() != Some(&path) && self.is_shown(&path) {
            // Back to it before the one that was asked for next has arrived.
            self.preload_neighbors();
            return;
        }
        match self.preloaded.remove(&path) {
            Some(Preloaded::Ready(image)) => self.show(path, *image, true),
            Some(Preloaded::Waiting(token)) if Arc::strong_count(&token) > 1 => {
                self.preloaded.insert(path, Preloaded::Waiting(token));
            }
            // There is no reason to wait until other neighbors are done.
            _ => self.loader.load(&path),
        }
    }

    fn show(&mut self, path: PathBuf, image: LoadedImage, is_file: bool) {
        if is_file && self.folder.position(&path).is_none() {
            self.loader.list_folder(&path);
        }
        let replaced = self.shown.replace(Shown {
            view: View::new(image.gpu.size(), self.image_area().1),
            details: image.metadata.entries(),
            image,
            is_file,
            path,
        });
        self.update_title();
        if is_file
            && !self.benchmark
            && let Some(path) = self.shown.as_ref().map(|shown| shown.path.clone())
        {
            self.remember(&path);
        }
        if let Some(replaced) = replaced.filter(|replaced| replaced.is_file)
            && !self.is_shown(&replaced.path)
        {
            self.preloaded
                .insert(replaced.path, Preloaded::Ready(Box::new(replaced.image)));
        }
        self.error = None;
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
        let shown = self.shown.as_ref().map(|shown| shown.path.as_path());
        // Also for files that can't be shown.
        match shown
            .or(self.requested.as_deref())
            .and_then(Path::file_name)
        {
            Some(name) => window.set_title(&format!("{} - VibeImage", name.to_string_lossy())),
            None => window.set_title("VibeImage"),
        }
    }

    fn notify(&mut self, text: String) {
        self.message = Some(Message::new(text));
    }

    /// Without its place in the bar, a changed zoom has to be shown in another way.
    fn tell_zoom(&mut self) {
        if let (Controls::Floating { .. }, Some(shown)) = (self.controls(), &self.shown) {
            self.notify(format!("{:.0}%", shown.view.scale() * 100.0));
        }
    }

    /// Goes back to the welcome screen.
    fn close_file(&mut self) {
        self.requested = None;
        self.shown = None;
        self.error = None;
        self.gallery = None;
        self.slideshow = None;
        self.folder = Folder::default();
        self.preloaded.clear();
        self.pointer.dragging = false;
        self.set_fullscreen(false);
        self.update_title();
    }

    fn shows_welcome(&self) -> bool {
        let has_nothing = match &self.error {
            // The other images are still there to look at.
            Some(_) => self.folder.len() <= 1,
            None => self.requested.is_none(),
        };
        self.shown.is_none() && self.gallery.is_none() && has_nothing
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
                self.preloaded.insert(path, Preloaded::Waiting(token));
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
            Command::CloseFile => self.close_file(),
            Command::ToggleSettings => self.settings_open = !self.settings_open,
            Command::ToggleShortcuts => self.shortcuts_open = !self.shortcuts_open,
            _ if self.run_file_command(command)
                || self.run_browsing_command(command)
                || self.run_update_command(command) => {}
            _ => {
                if let Some(Shown { view, .. }) = &mut self.shown {
                    let before = view.scale();
                    change_view(view, command);
                    if view.scale() != before {
                        self.tell_zoom();
                    }
                }
            }
        }
        self.request_redraw();
    }

    fn is_minimized(&self) -> bool {
        self.window
            .as_ref()
            .is_some_and(|window| window.is_minimized() == Some(true))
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

    fn update_viewport(&mut self) {
        let (_, viewport) = self.image_area();
        if let Some(shown) = &mut self.shown {
            shown.view.set_viewport(viewport);
        }
    }

    fn draw(&mut self, event_loop: &ActiveEventLoop) {
        // Events that were already waiting still arrive after the app was asked to quit.
        if event_loop.exiting() {
            return;
        }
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
        let (corner, _) = self.image_area();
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
                .map(|shown| {
                    let mut placement = shown.view.placement();
                    placement.origin[0] += corner[0];
                    placement.origin[1] += corner[1];
                    (&shown.image.gpu, placement, shown.view.scale())
                })
                .into_iter()
                .collect(),
        };
        // Editing needs to be exact to the pixel.
        let is_smooth = self.editor.is_none() && self.library.settings.smooth_zoom;
        let scale_factor = window.scale_factor() as f32;
        let images = images.into_iter().map(|(image, placement, scale)| {
            let sampling = if is_smooth || scale < SHARP_FROM_SCALE {
                Sampling::Smooth
            } else {
                Sampling::Sharp
            };
            let view = image_view(placement, sampling, size, scale_factor);
            gpu.renderer.set_view(image, &view);
            (image, view)
        });
        let images: Vec<_> = images.collect();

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
                            load: wgpu::LoadOp::Clear(background()),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            for (image, view) in &images {
                gpu.renderer.draw(&mut pass, image, view);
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
        self.show_window();
        if self.benchmark {
            println!("{}", self.started.elapsed().as_micros());
            event_loop.exit();
            return;
        }
        let renderer = gpu.renderer.clone();
        // Without it, enlarged images are only less smooth.
        let _ = thread::Builder::new()
            .name("enlarging".into())
            .spawn(move || renderer.prepare_enlarging());
        self.interface = Some(Interface::new(gpu, window));
        self.on_window_moved();
        self.apply_settings();
        window.request_redraw();
    }

    fn update_interface(&mut self, gpu: &Gpu, window: &Arc<Window>) -> Vec<Command> {
        self.message.take_if(|message| message.is_over());
        let status = Status {
            image: self.shown.as_ref().map(|shown| ImageStatus {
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
            }),
            name: self
                .shown
                .as_ref()
                .map(|shown| shown.path.as_path())
                .or(self.requested.as_deref())
                .and_then(Path::file_name)
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned()),
            is_welcome: self.shows_welcome(),
            error: self.error.as_deref(),
            recent: &self.library.recent,
            accent: self.library.settings.accent,
            show_info: self.show_info,
            controls: self.controls(),
            is_fullscreen: self.is_fullscreen(),
            folder: &self.folder,
            has_strip: self.has_strip(),
            conversion: self.conversion.as_ref().map(Conversion::state),
        };
        let Some(interface) = &mut self.interface else {
            return Vec::new();
        };
        let mut settings = self.library.settings.clone();
        let mut windows = Windows {
            settings: self.settings_open.then_some(&mut settings),
            check: self.update.check(),
            shows_shortcuts: self.shortcuts_open,
            in_editor: self.editor.is_some(),
            update: self.update.card(),
            message: self.message.as_ref(),
        };
        let (mut commands, mut actions) = (Vec::new(), Vec::new());
        let repaint_after = interface.update(gpu, window, |ui| {
            let picture = match &mut self.editor {
                Some(editor) => {
                    actions.extend(editor.show(ui));
                    editor.canvas_rect()
                }
                None => ui::show(
                    ui,
                    &status,
                    self.dialog.as_mut(),
                    self.gallery.as_mut(),
                    &mut self.thumbnails,
                    &mut commands,
                ),
            };
            windows.show(ui, picture, &mut commands);
        });
        self.thumbnails.finish_frame();
        self.interface_wake = Instant::now().checked_add(repaint_after);
        self.change_settings(|current| *current = settings);
        for action in actions {
            self.run_editor_action(action);
        }
        commands
    }

    /// There is something to show, or nothing that is worth waiting for.
    fn is_ready_to_appear(&self) -> bool {
        self.surface.is_some()
            && (self.shown.is_some()
                || self.error.is_some()
                || self.gallery.is_some()
                || self.requested.is_none())
    }

    fn fail(&mut self, event_loop: &ActiveEventLoop, error: GpuError) {
        self.failure = Some(error);
        event_loop.exit();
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
            .with_theme(Some(Theme::Dark))
            .with_visible(false);
        match event_loop.create_window(platform::with_icon(attributes, self.icon)) {
            Ok(window) => {
                platform::set_dialog_owner(&window);
                self.window = Some(Arc::new(window));
                self.restore_window();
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
                            self.error = Some(tf!(
                                "Can't open {name}: {error}",
                                name = name,
                                error = error
                            ));
                            self.shown = None;
                            self.update_title();
                            if self.folder.position(&path).is_none() {
                                self.loader.list_folder(&path);
                            }
                        }
                    }
                } else if let (Some(waiting), Ok(image)) = (self.preloaded.get_mut(&path), result) {
                    *waiting = Preloaded::Ready(Box::new(image));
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
            AppEvent::HandedOver(path) => self.on_handed_over(path),
            AppEvent::FolderListed {
                path,
                folder,
                modified,
            } => {
                if self.requested.as_ref() == Some(&path) {
                    self.folder = folder;
                    if let Some(gallery) = &mut self.gallery {
                        *gallery = Gallery::new(self.folder.position(&path).unwrap_or(0));
                    }
                    self.preload_neighbors();
                    let known = self.shown.as_ref().filter(|shown| shown.path == path);
                    let known = known.and_then(|shown| shown.image.modified);
                    if known.is_some() && modified.is_some() && known != modified {
                        self.on_file_changed(&path);
                    }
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
        let keeps_key = matches!(&event, WindowEvent::KeyboardInput { event, .. }
            if self.keeps_key(event));
        if let Some(interface) = &mut self.interface
            && !matches!(event, WindowEvent::RedrawRequested)
            && !keeps_key
            && interface.on_window_event(&window, &event).repaint
        {
            window.request_redraw();
        }
        let interface_has_pointer = self
            .interface
            .as_ref()
            .is_some_and(Interface::wants_pointer);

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
            WindowEvent::Moved(_) => self.on_window_moved(),
            WindowEvent::Resized(size) => {
                self.on_window_moved();
                if let (Some(surface), Some(gpu)) = (&mut self.surface, &self.gpu) {
                    surface.resize(gpu, size);
                }
                self.request_redraw();
            }
            // Other programs may have changed something in the meantime.
            WindowEvent::Focused(true) if self.editor.is_none() && self.gallery.is_none() => {
                if let Some(path) = self.requested.as_ref().filter(|_| self.folder.len() > 0) {
                    self.loader.list_folder(path);
                    if self.error.is_some() {
                        // It may not have been completely written yet.
                        self.loader.load(path);
                    }
                }
            }
            WindowEvent::ModifiersChanged(modifiers) => self.modifiers = modifiers.state(),
            WindowEvent::DroppedFile(path) => self.open_or_add(path),
            WindowEvent::KeyboardInput { event, .. } if event.state.is_pressed() => {
                self.on_key(&event);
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
            .filter(|_| self.editor.is_none() && self.gallery.is_none() && !self.is_minimized())
            .and_then(|shown| shown.image.player.as_ref()?.next_wake());
        self.track_window();
        self.advance_slideshow();
        let wake = [animation, self.interface_wake, self.slideshow]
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
    sampling: Sampling,
    target_size: [f32; 2],
    scale_factor: f32,
) -> ImageView {
    let gray = |value| Rgba8([value, value, value, 255]);
    ImageView {
        axis_x: placement.axis_x,
        axis_y: placement.axis_y,
        origin: placement.origin,
        target_size,
        sampling,
        checkerboard: Checkerboard {
            cell: 8.0 * scale_factor,
            light: gray(42),
            dark: gray(30),
        },
    }
}

fn background() -> wgpu::Color {
    let [r, g, b, a] = style::BACKGROUND
        .to_array()
        .map(|value| f64::from(value) / 255.0);
    wgpu::Color { r, g, b, a }
}
