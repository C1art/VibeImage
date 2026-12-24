//! Draws to a texture and reads the pixels back. Needs a GPU or a software driver.

use pixels::{PixelBuffer, Rgba8, Size};
use render::{Checkerboard, ImageView, Renderer, Sampling};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const TARGET: u32 = 64;
const LIGHT: Rgba8 = Rgba8([200, 200, 200, 255]);

fn draw(image: &PixelBuffer, scale: f32, sampling: Sampling, max_side: u32) -> PixelBuffer {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .unwrap();
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
        required_limits: wgpu::Limits {
            max_texture_dimension_2d: max_side,
            ..wgpu::Limits::downlevel_defaults()
        },
        ..Default::default()
    }))
    .unwrap();
    let renderer = Renderer::new(&device, &queue, FORMAT);
    let gpu_image = renderer.upload(image);
    renderer.prepare_enlarging();
    let view = ImageView {
        axis_x: [scale, 0.0],
        axis_y: [0.0, scale],
        origin: [0.0, 0.0],
        target_size: [TARGET as f32; 2],
        sampling,
        checkerboard: Checkerboard {
            cell: 1000.0,
            light: LIGHT,
            dark: Rgba8([0, 0, 0, 255]),
        },
    };
    renderer.set_view(&gpu_image, &view);

    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: TARGET,
            height: TARGET,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: u64::from(TARGET * TARGET * 4),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let target_view = target.create_view(&Default::default());
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &target_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations::default(),
            })],
            ..Default::default()
        });
        renderer.draw(&mut pass, &gpu_image, &view);
    }
    encoder.copy_texture_to_buffer(
        target.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &readback,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(TARGET * 4),
                rows_per_image: None,
            },
        },
        target.size(),
    );
    queue.submit([encoder.finish()]);
    readback
        .slice(..)
        .map_async(wgpu::MapMode::Read, |result| result.unwrap());
    device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
    let data = readback.slice(..).get_mapped_range().unwrap().to_vec();
    PixelBuffer::from_rgba(Size::new(TARGET, TARGET), data).unwrap()
}

#[test]
#[ignore = "needs a GPU"]
fn zoomed_in_pixels_are_sharp_and_transparency_shows_the_checkerboard() {
    let red = [255, 0, 0, 255];
    let half_blue = [0, 0, 255, 128];
    let image = PixelBuffer::from_rgba(Size::new(2, 1), [red, half_blue].concat()).unwrap();
    let drawn = draw(&image, 32.0, Sampling::Sharp, 2048);
    assert_eq!(drawn.get(31, 10), Some(Rgba8(red)));
    let Rgba8([r, g, b, a]) = drawn.get(32, 10).unwrap();
    assert!(r.abs_diff(100) < 3 && g.abs_diff(100) < 3 && b.abs_diff(228) < 3 && a == 255);
    // Nothing is drawn below the image.
    assert_eq!(drawn.get(0, 40), Some(Rgba8([0; 4])));
}

#[test]
#[ignore = "needs a GPU"]
fn smooth_enlarging_blends_pixels_without_false_colors() {
    let dark = [40, 40, 40, 255];
    let clear = [0, 0, 0, 0];
    let bright = [255, 255, 255, 255];
    let row = [dark, dark, bright, bright, clear, clear, clear, clear].concat();
    let image = PixelBuffer::from_rgba(Size::new(8, 1), row).unwrap();
    let drawn = draw(&image, 8.0, Sampling::Smooth, 2048);
    let gray: Vec<u8> = (0..TARGET)
        .map(|x| {
            let Rgba8([r, g, b, _]) = drawn.get(x, 4).unwrap();
            assert!(r == g && g == b);
            r
        })
        .collect();
    // Dark turns into bright in small steps, and bright into the checkerboard.
    assert!(gray[..12].iter().all(|&value| value <= 41));
    assert!(gray[12..20].is_sorted() && gray[15] > 100 && gray[16] < 190);
    assert!(gray[28..36].is_sorted_by(|a, b| a >= b));
    assert!(gray[44..].iter().all(|&value| value == 200));
}

#[test]
#[ignore = "needs a GPU"]
fn an_image_at_its_own_size_is_drawn_unchanged() {
    let size = Size::new(TARGET, TARGET);
    let data = (0..size.width * size.height)
        .flat_map(|i| [(i * 37) as u8, (i * 91) as u8, (i * 151) as u8, 255])
        .collect();
    let image = PixelBuffer::from_rgba(size, data).unwrap();
    // The second one is enlarged by too little to matter, so it has to look the same.
    for scale in [1.0, 1.000_001] {
        let drawn = draw(&image, scale, Sampling::Smooth, 2048);
        let largest = (drawn.as_bytes().iter().zip(image.as_bytes()))
            .map(|(drawn, original)| drawn.abs_diff(*original))
            .max();
        assert!(largest <= Some(1), "{largest:?} at {scale}");
    }
}

#[test]
#[ignore = "needs a GPU"]
fn tiled_images_are_drawn_without_seams() {
    // Wider than the texture limit, with one smooth gradient across all tiles.
    let size = Size::new(4096, 64);
    let data = (0..size.width * size.height)
        .flat_map(|i| [((i % size.width) / 16) as u8, 0, 0, 255])
        .collect();
    let drawn = draw(
        &PixelBuffer::from_rgba(size, data).unwrap(),
        TARGET as f32 / size.width as f32,
        Sampling::Smooth,
        2048,
    );
    for x in 0..TARGET {
        let Rgba8([red, _, _, alpha]) = drawn.get(x, 0).unwrap();
        assert!(red.abs_diff((x * 4 + 2) as u8) <= 2, "red {red} at {x}");
        assert_eq!(alpha, 255);
    }
}
