use std::{fmt, sync::Arc};

use render::Renderer;
use winit::{dpi::PhysicalSize, window::Window};

#[derive(Debug)]
pub enum GpuError {
    NoAdapter(String),
    NoDevice(wgpu::RequestDeviceError),
    Surface(String),
}

impl fmt::Display for GpuError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoAdapter(reason) => write!(f, "no usable graphics device was found: {reason}"),
            Self::NoDevice(error) => write!(f, "the graphics device couldn't be started: {error}"),
            Self::Surface(reason) => write!(f, "the window can't be drawn to: {reason}"),
        }
    }
}

impl std::error::Error for GpuError {}

/// The format every desktop backend supports for windows; needed before the window exists.
pub const SURFACE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Bgra8Unorm;

/// The graphics device and what is needed to draw images with it.
#[derive(Clone, Debug)]
pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub renderer: Arc<Renderer>,
}

impl Gpu {
    /// Takes most of the startup time, so it runs on its own thread.
    pub fn start() -> Result<Self, GpuError> {
        // Loading only one driver stack at a time keeps the common case fast.
        let preferred = if cfg!(windows) {
            wgpu::Backends::DX12
        } else {
            wgpu::Backends::VULKAN
        };
        Self::start_with(preferred).or_else(|error| {
            if cfg!(windows) {
                Self::start_with(wgpu::Backends::VULKAN)
            } else {
                Err(error)
            }
        })
    }

    fn start_with(backends: wgpu::Backends) -> Result<Self, GpuError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            flags: wgpu::InstanceFlags::empty(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            ..Default::default()
        }))
        .map_err(|error| GpuError::NoAdapter(error.to_string()))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .map_err(GpuError::NoDevice)?;
        // The default is to panic, which would throw away unsaved edits over a passing problem.
        device.on_uncaptured_error(Arc::new(|error: wgpu::Error| {
            eprintln!("VibeImage: graphics error: {error}");
        }));
        let renderer = Arc::new(Renderer::new(&device, &queue, SURFACE_FORMAT));
        Ok(Self {
            instance,
            adapter,
            device,
            queue,
            renderer,
        })
    }
}

/// The part of the window that gets drawn to.
#[derive(Debug)]
pub struct WindowSurface {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    /// Asking for a frame before configuring has worked at least once is a panic.
    configured: bool,
    failed: bool,
}

impl WindowSurface {
    /// Must run on the thread that created the window.
    pub fn new(gpu: &Gpu, window: Arc<Window>) -> Result<Self, GpuError> {
        let size = window.inner_size();
        let surface = gpu
            .instance
            .create_surface(window)
            .map_err(|error| GpuError::Surface(error.to_string()))?;
        let mut config = surface
            .get_default_config(&gpu.adapter, size.width.max(1), size.height.max(1))
            .ok_or_else(|| GpuError::Surface("the graphics device doesn't support it".into()))?;
        config.format = SURFACE_FORMAT;
        config.present_mode = wgpu::PresentMode::AutoVsync;
        config.desired_maximum_frame_latency = 1;
        let mut surface = Self {
            surface,
            config,
            configured: false,
            failed: false,
        };
        surface.configure(gpu);
        Ok(surface)
    }

    /// Fails when the device is too busy, for example.
    fn configure(&mut self, gpu: &Gpu) {
        let errors = gpu.device.push_error_scope(wgpu::ErrorFilter::Validation);
        self.surface.configure(&gpu.device, &self.config);
        match pollster::block_on(errors.pop()) {
            None => self.configured = true,
            Some(error) => eprintln!("VibeImage: graphics error: {error}"),
        }
    }

    pub fn resize(&mut self, gpu: &Gpu, size: PhysicalSize<u32>) {
        if size.width > 0 && size.height > 0 {
            self.config.width = size.width;
            self.config.height = size.height;
            self.configure(gpu);
        }
    }

    pub fn size(&self) -> [f32; 2] {
        [self.config.width as f32, self.config.height as f32]
    }

    /// `None` when there is nothing to draw to right now, such as while minimized.
    pub fn next_frame(&mut self, gpu: &Gpu) -> Option<wgpu::SurfaceTexture> {
        use wgpu::CurrentSurfaceTexture as Current;
        self.failed = false;
        for _ in 0..2 {
            if !self.configured {
                self.configure(gpu);
                continue;
            }
            match self.surface.get_current_texture() {
                Current::Success(frame) | Current::Suboptimal(frame) => return Some(frame),
                Current::Occluded => return None,
                Current::Timeout => break,
                // Validation fails if configuring failed the last time.
                Current::Outdated | Current::Lost | Current::Validation => {
                    self.configure(gpu);
                }
            }
        }
        self.failed = true;
        None
    }

    /// Whether the last frame was missed because of a problem that may pass.
    pub fn failed(&self) -> bool {
        self.failed
    }
}
