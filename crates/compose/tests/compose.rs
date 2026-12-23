use std::{path::PathBuf, sync::Arc};

use compose::Composer;
use document::{
    Alignment, BlendMode, CopySource, CopyStroke, Document, LayerContent, Mask, Point, Region,
    RegionShape, Retouch, ShapeContent, ShapeKind, Stroke, StrokeMode, TextContent,
};
use pixels::{PixelBuffer, Rgba8, Size};

const RED: Rgba8 = Rgba8([255, 0, 0, 255]);
const BLUE: Rgba8 = Rgba8([0, 0, 255, 255]);

fn render(document: &Document) -> PixelBuffer {
    Composer::new().render(document, 1.0).unwrap()
}

fn gradient(size: Size) -> Arc<PixelBuffer> {
    let data = (0..size.width * size.height)
        .flat_map(|i| {
            let (x, y) = (i % size.width, i / size.width);
            [
                (x * 255 / size.width) as u8,
                (y * 255 / size.height) as u8,
                ((x * 7 + y * 13) % 256) as u8,
                (55 + x * 200 / size.width) as u8,
            ]
        })
        .collect();
    Arc::new(PixelBuffer::from_rgba(size, data).unwrap())
}

fn filled(size: Size, color: Rgba8) -> LayerContent {
    LayerContent::Image(Arc::new(PixelBuffer::filled(size, color).unwrap()))
}

fn stroke(mode: StrokeMode, points: &[(f32, f32)], diameter: f32, hardness: f32) -> Arc<Stroke> {
    Arc::new(Stroke {
        mode,
        points: points.iter().map(|&(x, y)| Point::new(x, y)).collect(),
        diameter,
        hardness,
        color: BLUE,
    })
}

#[test]
fn an_unedited_image_comes_out_unchanged() {
    // Odd sizes put the layer center between pixels.
    for size in [Size::new(33, 21), Size::new(64, 48)] {
        let image = gradient(size);
        let document = Document::from_image("Photo", Arc::clone(&image));
        assert_eq!(render(&document), *image);
    }
}

#[test]
fn quarter_turns_and_mirrors_stay_exact() {
    let image = gradient(Size::new(30, 20));
    let mut document = Document::from_image("Photo", Arc::clone(&image));
    let id = document.layers()[0].id();
    document.crop(Point::new(5.0, -5.0), Size::new(20, 30));
    document.layer_mut(id).unwrap().transform.rotation = std::f32::consts::FRAC_PI_2;
    let expected = image.rotated(pixels::QuarterTurn::Quarter);
    for (actual, expected) in render(&document).pixels().iter().zip(expected.pixels()) {
        for (a, b) in actual.iter().zip(expected) {
            assert!(a.abs_diff(*b) <= 1);
        }
    }
}

#[test]
fn erasing_and_clearing_leave_the_original_pixels_alone() {
    let size = Size::new(40, 40);
    let original = Arc::new(PixelBuffer::filled(size, RED).unwrap());
    let mut document = Document::from_image("Photo", Arc::clone(&original));
    let id = document.layers()[0].id();
    let region = Region {
        shape: RegionShape::Rectangle,
        corners: [(0.0, 0.0), (10.0, 0.0), (10.0, 5.0), (0.0, 5.0)].map(|(x, y)| Point::new(x, y)),
    };
    document.layer_mut(id).unwrap().retouches = vec![
        Retouch::Stroke(stroke(StrokeMode::Erase, &[(20.0, 20.0)], 10.0, 1.0)),
        Retouch::Stroke(stroke(
            StrokeMode::Paint,
            &[(35.0, 0.0), (35.0, 40.0)],
            4.0,
            1.0,
        )),
        Retouch::Clear(region),
    ];
    let result = render(&document);
    let alpha = |x, y| result.get(x, y).unwrap().0[3];
    assert_eq!(alpha(20, 20), 0);
    assert_eq!((alpha(9, 4), alpha(10, 4), alpha(9, 5)), (0, 255, 255));
    assert_eq!(result.get(35, 30), Some(BLUE));
    assert_eq!(result.get(20, 30), Some(RED));
    assert!(original.pixels().iter().all(|pixel| *pixel == RED.0));
}

#[test]
fn painting_step_by_step_equals_painting_at_once() {
    let mut document = Document::new(Size::new(50, 50));
    let id = document.add_layer("Paint", LayerContent::Paint(Size::new(50, 50)));
    let mut composer = Composer::new();
    for step in 0..5 {
        let y = 5.0 + step as f32 * 9.0;
        let mode = if step == 3 {
            StrokeMode::Erase
        } else {
            StrokeMode::Paint
        };
        let next = stroke(mode, &[(5.0, y), (45.0, 25.0)], 8.0, 0.4);
        let layer = document.layer_mut(id).unwrap();
        layer.retouches.push(Retouch::Stroke(next));
        composer.render(&document, 1.0).unwrap();
    }
    // A stroke that is still being painted replaces its shorter self.
    for length in [10.0, 30.0] {
        let layer = document.layer_mut(id).unwrap();
        layer.retouches.pop();
        let growing = stroke(
            StrokeMode::Paint,
            &[(25.0, 5.0), (25.0, 5.0 + length)],
            6.0,
            1.0,
        );
        layer.retouches.push(Retouch::Stroke(growing));
        assert_eq!(composer.render(&document, 1.0).unwrap(), render(&document));
    }
    // Undoing must not leave traces of the undone strokes in the cache.
    for _ in 0..2 {
        assert_eq!(composer.render(&document, 1.0).unwrap(), render(&document));
        document.layer_mut(id).unwrap().retouches.pop();
    }
}

#[test]
fn masks_hide_and_reveal() {
    let mut document = Document::from_image(
        "Photo",
        Arc::new(PixelBuffer::filled(Size::new(20, 20), RED).unwrap()),
    );
    let id = document.layers()[0].id();
    document.layer_mut(id).unwrap().mask = Some(Mask {
        enabled: true,
        starts_hidden: true,
        strokes: vec![
            stroke(StrokeMode::Paint, &[(5.0, 10.0), (15.0, 10.0)], 8.0, 1.0),
            stroke(StrokeMode::Erase, &[(15.0, 10.0)], 4.0, 1.0),
        ],
    });
    let result = render(&document);
    let alpha = |x, y| result.get(x, y).unwrap().0[3];
    assert_eq!((alpha(5, 10), alpha(15, 10), alpha(5, 1)), (255, 0, 0));
}

#[test]
fn shrinking_averages_instead_of_skipping_pixels() {
    // One pixel wide stripes must turn into an even gray at any small scale.
    let size = Size::new(256, 256);
    let data = (0..256 * 256)
        .flat_map(|i| if i % 2 == 0 { [255; 4] } else { [0, 0, 0, 255] })
        .collect();
    let image = Arc::new(PixelBuffer::from_rgba(size, data).unwrap());
    let document = Document::from_image("Stripes", image);
    let small = Composer::new().render(&document, 0.25).unwrap();
    assert_eq!(small.size(), Size::new(64, 64));
    for pixel in small.pixels() {
        assert!(pixel[0].abs_diff(128) <= 2 && pixel[3] == 255, "{pixel:?}");
    }
}

#[test]
fn text_is_drawn_in_its_color_and_grows_with_its_content() {
    // Uses whatever font is installed, so it can't compare exact pixels.
    let mut composer = Composer::new();
    let mut document = Document::new(Size::new(300, 100));
    let content = |text: &str| {
        LayerContent::Text(TextContent {
            text: text.into(),
            font: "Segoe UI".into(),
            size: 32.0,
            bold: false,
            italic: false,
            color: RED,
            alignment: Alignment::Left,
        })
    };
    let id = document.add_layer("Text", content("Hi"));
    let result = composer.render(&document, 1.0).unwrap();
    let inked = result.pixels().iter().filter(|pixel| pixel[3] > 128);
    assert!(inked.clone().count() > 50);
    assert!(inked.clone().all(|pixel| pixel[..3] == [255, 0, 0]));

    let short = composer.content_size(document.layer(id).unwrap()).unwrap();
    document.layer_mut(id).unwrap().content = content("Hi there\nyou");
    let long = composer.content_size(document.layer(id).unwrap()).unwrap();
    assert!(long.width > short.width && long.height > short.height);
}

/// Covers blending, transforms, opacity, adjustments, filters and shapes together.
#[test]
fn scene_matches_the_reference() {
    let mut document = Document::from_image("Photo", gradient(Size::new(160, 120)));
    let photo = document.layers()[0].id();
    let layer = document.layer_mut(photo).unwrap();
    layer.adjustments.contrast = 0.3;
    layer.adjustments.temperature = 0.4;
    for (index, blend) in BlendMode::ALL.into_iter().enumerate() {
        let color = Rgba8([230, 160, 40, 220]);
        let id = document.add_layer(&format!("{blend:?}"), filled(Size::new(20, 60), color));
        let layer = document.layer_mut(id).unwrap();
        layer.blend = blend;
        layer.opacity = 0.9;
        layer.transform.center = Point::new(15.0 + index as f32 * 26.0, 35.0);
        layer.transform.rotation = 0.2;
    }
    for (index, kind) in [
        ShapeKind::Rectangle,
        ShapeKind::Ellipse,
        ShapeKind::Line,
        ShapeKind::Arrow,
    ]
    .into_iter()
    .enumerate()
    {
        let shape = ShapeContent {
            kind,
            size: Size::new(32, 24),
            color: BLUE,
            stroke_width: Some(3.0),
        };
        let id = document.add_layer("Shape", LayerContent::Shape(shape));
        let layer = document.layer_mut(id).unwrap();
        layer.transform.center = Point::new(20.0 + index as f32 * 40.0, 95.0);
        layer.filters.blur = if index == 1 { 1.0 } else { 0.0 };
    }
    let result = render(&document);

    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/scene.png");
    let reference = codec::decode_file(&path).unwrap().pixels;
    assert_eq!(result.size(), reference.size());
    // Math functions differ slightly between systems.
    let largest = result
        .as_bytes()
        .iter()
        .zip(reference.as_bytes())
        .map(|(a, b)| a.abs_diff(*b))
        .max();
    assert!(largest <= Some(2), "differs by up to {largest:?}");
}

#[test]
fn blurred_shapes_fade_out_beyond_their_own_bounds() {
    let mut document = Document::new(Size::new(60, 60));
    let shape = ShapeContent {
        kind: ShapeKind::Rectangle,
        size: Size::new(20, 20),
        color: RED,
        stroke_width: None,
    };
    let id = document.add_layer("Shape", LayerContent::Shape(shape));
    document.layer_mut(id).unwrap().filters.blur = 3.0;
    let result = render(&document);
    let alpha = |x| result.get(x, 30).unwrap().0[3];
    // Half as strong right at the edge, and gone after three deviations.
    assert!(alpha(20).abs_diff(143) < 12, "{}", alpha(20));
    assert!(alpha(16) > 5 && alpha(9) == 0);
}

#[test]
fn absurd_numbers_from_damaged_projects_do_no_harm() {
    let mut document = Document::from_image("photo", gradient(Size::new(40, 30)));
    let shape = document.add_layer("paint", LayerContent::Paint(Size::new(20, 20)));
    let photo = document.layers()[0].id();
    for id in [photo, shape] {
        let layer = document.layer_mut(id).unwrap();
        layer.filters.blur = 1e38;
        let stroke = Stroke::clone(&stroke(StrokeMode::Paint, &[(5.0, 5.0)], 1e38, 0.5));
        let source = CopySource::Offset(Point::new(1e38, -1e38));
        layer.retouches = vec![Retouch::Copy(Arc::new(CopyStroke { stroke, source }))];
    }
    assert_eq!(render(&document).size(), document.canvas());
}
