use std::{borrow::Cow, sync::OnceLock};

use bytemuck::{Pod, Zeroable};
use pixels::{PixelBuffer, Size};
use rayon::prelude::*;
use wgpu::util::DeviceExt;

use crate::{
    tiles::{self, Tile},
    view::{ImageView, ViewUniform},
};

const PIXELS_PER_JOB: usize = 64 * 1024;
const TEXTURE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;

/// Pipelines shared by all images.
///
/// Colors stay sRGB-encoded throughout, so the target must not be an `Srgb` format.
#[derive(Debug)]
pub struct Renderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    target: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    /// See [`prepare_enlarging`](Renderer::prepare_enlarging).
    enlarging: OnceLock<wgpu::RenderPipeline>,
    downsample: wgpu::RenderPipeline,
    view_layout: wgpu::BindGroupLayout,
    tile_layout: wgpu::BindGroupLayout,
    smooth_sampler: wgpu::Sampler,
    sharp_sampler: wgpu::Sampler,
}

/// An image in GPU memory.
#[derive(Debug)]
pub struct GpuImage {
    size: Size,
    tiles: Vec<wgpu::BindGroup>,
    instances: wgpu::Buffer,
    view: wgpu::Buffer,
    view_group: wgpu::BindGroup,
}

impl GpuImage {
    pub const fn size(&self) -> Size {
        self.size
    }
}

/// Matches the vertex inputs in `image.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct TileInstance {
    image_rect: [f32; 4],
    uv_rect: [f32; 4],
}

impl From<&Tile> for TileInstance {
    fn from(tile: &Tile) -> Self {
        let [x, y] = tile.origin.map(|v| v as f32);
        let (width, height) = (tile.size.width as f32, tile.size.height as f32);
        let [texture_x, texture_y] = tile.texture_origin.map(|v| v as f32);
        let texture_width = tile.texture_size.width as f32;
        let texture_height = tile.texture_size.height as f32;
        Self {
            image_rect: [x, y, x + width, y + height],
            uv_rect: [
                (x - texture_x) / texture_width,
                (y - texture_y) / texture_height,
                (x + width - texture_x) / texture_width,
                (y + height - texture_y) / texture_height,
            ],
        }
    }
}

impl Renderer {
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, target: wgpu::TextureFormat) -> Self {
        let sampler = |label, filter, mipmap_filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(label),
                mag_filter: filter,
                min_filter: filter,
                mipmap_filter,
                ..Default::default()
            })
        };
        let view_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("image view"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                sampler_entry(1),
                sampler_entry(2),
            ],
        });
        let tile_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("image tile"),
            entries: &[texture_entry(0)],
        });
        let downsample_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("downsample"),
            entries: &[texture_entry(0), sampler_entry(1)],
        });

        let pipeline = create_image_pipeline(
            device,
            include_str!("../shaders/image.wgsl"),
            "fragment",
            &[&view_layout, &tile_layout],
            target,
        );
        let downsample = create_pipeline(
            device,
            "downsample",
            include_str!("../shaders/downsample.wgsl"),
            "fragment",
            &[&downsample_layout],
            &[],
            wgpu::PrimitiveTopology::TriangleList,
            TEXTURE_FORMAT,
        );

        Self {
            device: device.clone(),
            queue: queue.clone(),
            target,
            pipeline,
            enlarging: OnceLock::new(),
            downsample,
            view_layout,
            tile_layout,
            smooth_sampler: sampler(
                "smooth",
                wgpu::FilterMode::Linear,
                wgpu::MipmapFilterMode::Linear,
            ),
            sharp_sampler: sampler(
                "sharp",
                wgpu::FilterMode::Nearest,
                wgpu::MipmapFilterMode::Nearest,
            ),
        }
    }

    /// Makes enlarged images smooth. They are drawn more coarsely until this is done, as it takes
    /// too long to delay the first image for it.
    pub fn prepare_enlarging(&self) {
        self.enlarging.get_or_init(|| {
            create_image_pipeline(
                &self.device,
                concat!(
                    include_str!("../shaders/image.wgsl"),
                    include_str!("../shaders/enlarge.wgsl")
                ),
                "enlarge",
                &[&self.view_layout, &self.tile_layout],
                self.target,
            )
        });
    }

    /// Copies an image to the GPU. Slow for large images, so call it from a worker thread.
    pub fn upload(&self, image: &PixelBuffer) -> GpuImage {
        let premultiplied = premultiply(image);
        let tiles = tiles::split(image.size(), self.device.limits().max_texture_dimension_2d);
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let tile_groups = tiles
            .iter()
            .map(|tile| self.upload_tile(&mut encoder, &premultiplied, image.size(), tile))
            .collect();
        self.queue.submit([encoder.finish()]);

        let instances: Vec<TileInstance> = tiles.iter().map(TileInstance::from).collect();
        let view = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("image view"),
            size: size_of::<ViewUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let view_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("image view"),
            layout: &self.view_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: view.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.smooth_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&self.sharp_sampler),
                },
            ],
        });
        GpuImage {
            size: image.size(),
            tiles: tile_groups,
            instances: self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("image tiles"),
                    contents: bytemuck::cast_slice(&instances),
                    usage: wgpu::BufferUsages::VERTEX,
                }),
            view,
            view_group,
        }
    }

    /// Has to be called with the same view before [`draw`](Self::draw).
    pub fn set_view(&self, image: &GpuImage, view: &ImageView) {
        self.queue
            .write_buffer(&image.view, 0, bytemuck::bytes_of(&ViewUniform::from(view)));
    }

    pub fn draw(&self, pass: &mut wgpu::RenderPass<'_>, image: &GpuImage, view: &ImageView) {
        let enlarging = self.enlarging.get().filter(|_| view.enlarges_smoothly());
        pass.set_pipeline(enlarging.unwrap_or(&self.pipeline));
        pass.set_bind_group(0, &image.view_group, &[]);
        pass.set_vertex_buffer(0, image.instances.slice(..));
        for (index, tile) in (0..).zip(&image.tiles) {
            pass.set_bind_group(1, tile, &[]);
            pass.draw(0..4, index..index + 1);
        }
    }

    fn upload_tile(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        pixels: &[u8],
        image: Size,
        tile: &Tile,
    ) -> wgpu::BindGroup {
        let extent = wgpu::Extent3d {
            width: tile.texture_size.width,
            height: tile.texture_size.height,
            depth_or_array_layers: 1,
        };
        let texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("image tile"),
            size: extent,
            mip_level_count: tile.mip_levels,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: TEXTURE_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let [x, y] = tile.texture_origin.map(u64::from);
        self.queue.write_texture(
            texture.as_image_copy(),
            pixels,
            wgpu::TexelCopyBufferLayout {
                offset: (y * u64::from(image.width) + x) * 4,
                bytes_per_row: Some(image.width * 4),
                rows_per_image: None,
            },
            extent,
        );
        self.fill_mip_levels(encoder, &texture, tile.mip_levels);
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("image tile"),
            layout: &self.tile_layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &texture.create_view(&wgpu::TextureViewDescriptor::default()),
                ),
            }],
        })
    }

    fn fill_mip_levels(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        texture: &wgpu::Texture,
        levels: u32,
    ) {
        let views: Vec<_> = (0..levels)
            .map(|level| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    base_mip_level: level,
                    mip_level_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        for pair in views.windows(2) {
            let source = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("downsample"),
                layout: &self.downsample.get_bind_group_layout(0),
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&pair[0]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::Sampler(&self.smooth_sampler),
                    },
                ],
            });
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("downsample"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &pair[1],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                ..Default::default()
            });
            pass.set_pipeline(&self.downsample);
            pass.set_bind_group(0, &source, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

fn create_image_pipeline(
    device: &wgpu::Device,
    shader: &'static str,
    fragment: &str,
    layouts: &[&wgpu::BindGroupLayout],
    target: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    create_pipeline(
        device,
        "image",
        shader,
        fragment,
        layouts,
        &[Some(wgpu::VertexBufferLayout {
            array_stride: size_of::<TileInstance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
        })],
        wgpu::PrimitiveTopology::TriangleStrip,
        target,
    )
}

#[expect(
    clippy::too_many_arguments,
    reason = "a thin layer over the descriptor"
)]
fn create_pipeline(
    device: &wgpu::Device,
    label: &str,
    shader: &'static str,
    fragment: &str,
    layouts: &[&wgpu::BindGroupLayout],
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    topology: wgpu::PrimitiveTopology,
    target: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(Cow::Borrowed(shader)),
    });
    let layouts: Vec<_> = layouts.iter().copied().map(Some).collect();
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: &layouts,
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vertex"),
            compilation_options: Default::default(),
            buffers,
        },
        primitive: wgpu::PrimitiveState {
            topology,
            ..Default::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &[Some(target.into())],
        }),
        multiview_mask: None,
        cache: None,
    })
}

const fn sampler_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

const fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        },
        count: None,
    }
}

/// Filtering straight alpha would bleed the color of transparent pixels into edges.
fn premultiply(image: &PixelBuffer) -> Cow<'_, [u8]> {
    if image.is_opaque() {
        return Cow::Borrowed(image.as_bytes());
    }
    let mut premultiplied = image.as_bytes().to_vec();
    premultiplied
        .as_chunks_mut::<4>()
        .0
        .par_chunks_mut(PIXELS_PER_JOB)
        .flatten_iter()
        .for_each(|pixel| {
            let alpha = u32::from(pixel[3]);
            for channel in &mut pixel[..3] {
                *channel = ((u32::from(*channel) * alpha + 127) / 255) as u8;
            }
        });
    Cow::Owned(premultiplied)
}
