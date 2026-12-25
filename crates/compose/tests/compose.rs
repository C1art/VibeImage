use std::{path::PathBuf, sync::Arc};

use compose::{Composer, PixelArea, scaled_canvas};
use document::{
    Alignment, BlendMode, CopySource, CopyStroke, Document, Layer, LayerContent, Mask, MaskEdges,
    Obscure, Outline, Point, Region, RegionShape, Retouch, Shadow, ShapeContent, ShapeKind, Stroke,
    StrokeMode, TextContent,
};
use pixels::{Coverage, PixelBuffer, Rgba8, Size};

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
        clip: None,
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
        shape: None,
        strokes: vec![
            stroke(StrokeMode::Paint, &[(5.0, 10.0), (15.0, 10.0)], 8.0, 1.0),
            stroke(StrokeMode::Erase, &[(15.0, 10.0)], 4.0, 1.0),
        ],
        ..Mask::default()
    });
    let result = render(&document);
    let alpha = |x, y| result.get(x, y).unwrap().0[3];
    assert_eq!((alpha(5, 10), alpha(15, 10), alpha(5, 1)), (255, 0, 0));
}

#[test]
fn shapes_of_masks_line_up_at_every_size() {
    let size = Size::new(3000, 2000);
    let mut document =
        Document::from_image("Photo", Arc::new(PixelBuffer::filled(size, RED).unwrap()));
    let id = document.layers()[0].id();
    let values = (0..3000 * 2000)
        .map(|index| if index % 3000 < 1200 { 0 } else { 200 })
        .collect();
    document.layer_mut(id).unwrap().mask = Some(Mask {
        enabled: true,
        starts_hidden: false,
        shape: Some(Arc::new(Coverage::new(size, values).unwrap())),
        strokes: vec![stroke(StrokeMode::Paint, &[(400.0, 400.0)], 80.0, 1.0)],
        ..Mask::default()
    });
    for scale in [1.0, 0.25] {
        // Asking for a part of the image exercises a mask that doesn't start at its corner.
        let whole = PixelArea::whole(scaled_canvas(&document, scale));
        let area = PixelArea {
            left: whole.right / 5,
            ..whole
        };
        let result = Composer::new().preview(&document, scale, area).unwrap();
        let alpha = |x: f32, y: f32| {
            let (x, y) = ((x * scale) as u32 - area.left as u32, (y * scale) as u32);
            result.get(x, y).unwrap().0[3]
        };
        assert_eq!((alpha(1190.0, 900.0), alpha(1210.0, 900.0)), (0, 200));
        assert_eq!(alpha(2996.0, 1996.0), 200);
    }
    assert_eq!(render(&document).get(400, 400), Some(RED));
}

/// In the middle, with a soft edge that is ten pixels wide.
fn disk(size: Size, radius: f32) -> Arc<Coverage> {
    let values = (0..size.width * size.height)
        .map(|index| {
            let (x, y) = (index % size.width, index / size.width);
            let x = x as f32 + 0.5 - size.width as f32 / 2.0;
            let y = y as f32 + 0.5 - size.height as f32 / 2.0;
            let share = (radius - x.hypot(y)) / 10.0 + 0.5;
            (share.clamp(0.0, 1.0) * 255.0) as u8
        })
        .collect();
    Arc::new(Coverage::new(size, values).unwrap())
}

#[test]
fn clean_edges_lose_the_color_of_the_background() {
    // Green in front of blue, mixed at the edge.
    let size = Size::new(300, 300);
    let shape = disk(size, 90.0);
    let data = shape
        .values()
        .iter()
        .flat_map(|&share| [0, share, 255 - share, 255])
        .collect();
    let image = PixelBuffer::from_rgba(size, data).unwrap();
    let mut document = Document::from_image("Photo", Arc::new(image));
    let id = document.layers()[0].id();
    let mask = Mask {
        enabled: true,
        shape: Some(shape),
        ..Mask::default()
    };
    let bluest = |document: &Document| {
        let result = render(document);
        let visible = result.pixels().iter().filter(|pixel| pixel[3] > 12);
        visible.map(|pixel| pixel[2]).max().unwrap()
    };
    document.layer_mut(id).unwrap().mask = Some(mask);
    assert!(bluest(&document) > 200);
    let mask = document.layer_mut(id).unwrap().mask.as_mut().unwrap();
    mask.edges.cleans_colors = true;
    assert!(bluest(&document) < 40, "{}", bluest(&document));

    // The brush brings back what was really there.
    let mask = document.layer_mut(id).unwrap().mask.as_mut().unwrap();
    let points = [(150.0, 60.0)];
    mask.strokes = vec![stroke(StrokeMode::Paint, &points, 30.0, 1.0)];
    let result = render(&document);
    assert_eq!(result.get(150, 52), Some(BLUE));
    let Some(Rgba8([_, green, blue, 255])) = result.get(150, 60) else {
        panic!("still hidden");
    };
    assert!((90..165).contains(&green) && (90..165).contains(&blue));
}

#[test]
fn edges_of_masks_can_be_moved_and_softened() {
    let size = Size::new(200, 200);
    let mut document =
        Document::from_image("Photo", Arc::new(PixelBuffer::filled(size, RED).unwrap()));
    let id = document.layers()[0].id();
    let mut alpha = |shift: f32, softness: f32, x: u32| {
        document.layer_mut(id).unwrap().mask = Some(Mask {
            enabled: true,
            shape: Some(disk(size, 60.0)),
            edges: MaskEdges {
                shift,
                softness,
                cleans_colors: false,
            },
            ..Mask::default()
        });
        render(&document).get(x, 100).unwrap().0[3]
    };
    // The disk ends at 160, give or take 5.
    assert!((100..156).contains(&alpha(0.0, 0.0, 160)));
    assert_eq!((alpha(-12.0, 0.0, 154), alpha(-12.0, 0.0, 140)), (0, 255));
    assert_eq!((alpha(10.0, 0.0, 168), alpha(10.0, 0.0, 180)), (255, 0));
    assert!(alpha(0.0, 8.0, 168) > 20 && alpha(0.0, 8.0, 152) < 235);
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
    for (index, blend) in [
        BlendMode::Normal,
        BlendMode::Multiply,
        BlendMode::Screen,
        BlendMode::Overlay,
        BlendMode::Darken,
        BlendMode::Lighten,
    ]
    .into_iter()
    .enumerate()
    {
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
            corner_radius: 0.0,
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
        corner_radius: 0.0,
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

fn square(left: f32, top: f32, side: f32) -> Region {
    let (right, bottom) = (left + side, top + side);
    Region {
        shape: RegionShape::Rectangle,
        corners: [(left, top), (right, top), (right, bottom), (left, bottom)]
            .map(|(x, y)| Point::new(x, y)),
    }
}

type Change = fn(&mut Layer);

/// Changes that together cover every kind of work done for a layer.
fn changes() -> Vec<(&'static str, Change)> {
    vec![
        ("turn", |l| l.transform.rotation = 0.3),
        ("shrink", |l| {
            (l.transform.scale_x, l.transform.scale_y) = (0.4, 0.3);
        }),
        ("adjust", |l| l.adjustments.brightness = 0.2),
        ("blur", |l| l.filters.blur = 3.0),
        ("sharpen", |l| l.filters.sharpen = 0.5),
        ("paint", |l| {
            let points = [(100.0, 100.0), (300.0, 220.0)];
            l.retouches.push(Retouch::Stroke(stroke(
                StrokeMode::Paint,
                &points,
                60.0,
                0.4,
            )));
        }),
        ("paint further", |l| {
            let points = [(100.0, 100.0), (300.0, 220.0), (350.0, 60.0)];
            *l.retouches.last_mut().unwrap() =
                Retouch::Stroke(stroke(StrokeMode::Paint, &points, 60.0, 0.4));
        }),
        ("erase", |l| {
            let points = [(20.0, 20.0), (380.0, 20.0)];
            l.retouches.push(Retouch::Stroke(stroke(
                StrokeMode::Erase,
                &points,
                30.0,
                1.0,
            )));
        }),
        ("pixelate", |l| {
            l.retouches.push(Retouch::Obscure {
                region: square(200.0, 100.0, 120.0),
                how: Obscure::Pixelate(20.0),
            });
        }),
        ("mask", |l| {
            l.mask = Some(Mask {
                enabled: true,
                starts_hidden: false,
                shape: None,
                strokes: vec![stroke(StrokeMode::Erase, &[(200.0, 150.0)], 90.0, 0.2)],
                ..Mask::default()
            });
        }),
        ("mask with a shape", |l| {
            let mask = l.mask.as_mut().unwrap();
            mask.shape = Some(disk(Size::new(400, 300), 120.0));
        }),
        ("clean edges", |l| {
            l.mask.as_mut().unwrap().edges.cleans_colors = true;
        }),
        ("moved edges", |l| {
            let edges = &mut l.mask.as_mut().unwrap().edges;
            (edges.shift, edges.softness) = (-3.0, 2.0);
        }),
        ("paint again", |l| {
            let points = [(120.0, 60.0), (200.0, 40.0)];
            l.retouches.push(Retouch::Stroke(stroke(
                StrokeMode::Paint,
                &points,
                40.0,
                1.0,
            )));
        }),
        ("effects", |l| {
            l.effects.outline = Some(Outline {
                width: 8.0,
                color: RED,
            });
            l.effects.shadow = Some(Shadow {
                offset: Point::new(12.0, 16.0),
                blur: 6.0,
                color: Rgba8([0, 0, 0, 180]),
            });
        }),
        ("no longer pixelate", |l| {
            l.retouches.pop();
        }),
    ]
}

fn mean_difference(a: &PixelBuffer, b: &PixelBuffer) -> f32 {
    assert_eq!(a.size(), b.size());
    let sum: u64 = a
        .as_bytes()
        .iter()
        .zip(b.as_bytes())
        .map(|(a, b)| u64::from(a.abs_diff(*b)))
        .sum();
    sum as f32 / a.as_bytes().len() as f32
}

#[test]
fn reused_work_gives_the_same_result_as_starting_over() {
    let mut document = Document::from_image("Photo", gradient(Size::new(400, 300)));
    let id = document.layers()[0].id();
    let mut composer = Composer::new();
    for (name, change) in changes() {
        change(document.layer_mut(id).unwrap());
        let reused = composer.render(&document, 1.0).unwrap();
        assert!(reused == render(&document), "differs after: {name}");
    }
}

#[test]
fn previews_show_what_will_be_saved() {
    // Smooth, because fine patterns average out differently at other sizes.
    let size = Size::new(400, 300);
    let data = (0..size.width * size.height)
        .flat_map(|i| {
            let (x, y) = (i % size.width, i / size.width);
            [(x * 255 / 400) as u8, (y * 255 / 300) as u8, 90, 255]
        })
        .collect();
    let image = Arc::new(PixelBuffer::from_rgba(size, data).unwrap());
    let mut document = Document::from_image("Photo", image);
    let id = document.layers()[0].id();
    let mut composer = Composer::new();
    for (name, change) in changes() {
        change(document.layer_mut(id).unwrap());
        for scale in [1.0, 0.5, 0.25] {
            let whole = PixelArea::whole(scaled_canvas(&document, scale));
            let preview = composer.preview(&document, scale, whole).unwrap();
            let saved = Composer::new().render(&document, scale).unwrap();
            let difference = mean_difference(&preview, &saved);
            let allowed = if scale == 1.0 && name != "shrink" {
                1.0
            } else {
                3.0
            };
            assert!(difference < allowed, "{name} at {scale}: {difference}");
        }
    }
}

#[test]
fn a_part_of_a_preview_matches_the_whole() {
    // Large enough for only the visible part to be worked on.
    let mut document = Document::from_image("Photo", gradient(Size::new(2400, 1600)));
    let id = document.layers()[0].id();
    let layer = document.layer_mut(id).unwrap();
    layer.adjustments.contrast = 0.2;
    layer.filters.blur = 4.0;
    layer.transform.rotation = 0.1;
    layer.effects.shadow = Some(Shadow {
        offset: Point::new(30.0, 30.0),
        blur: 5.0,
        color: BLUE,
    });
    let saved = render(&document);
    let mut composer = Composer::new();
    for (left, top) in [(0, 0), (700, 500), (900, 600), (2000, 1300)] {
        let area = PixelArea {
            left,
            top,
            right: left + 400,
            bottom: top + 300,
        };
        let part = composer.preview(&document, 1.0, area).unwrap();
        for y in (0..300).step_by(7) {
            for x in (0..400).step_by(7) {
                let expected = saved.get(x + left as u32, y + top as u32).unwrap().0;
                let actual = part.get(x, y).unwrap().0;
                let largest = (0..4).map(|c| actual[c].abs_diff(expected[c])).max();
                assert!(largest <= Some(1), "{x},{y}: {actual:?} not {expected:?}");
            }
        }
    }
}

#[test]
fn strokes_stay_inside_the_area_they_are_limited_to() {
    let mut document = Document::from_image("Photo", gradient(Size::new(60, 60)));
    let before = render(&document);
    let id = document.layers()[0].id();
    let limited = Stroke {
        clip: Some(square(20.0, 20.0, 20.0)),
        ..Stroke::clone(&stroke(
            StrokeMode::Paint,
            &[(0.0, 30.0), (60.0, 30.0)],
            50.0,
            1.0,
        ))
    };
    document.layer_mut(id).unwrap().retouches = vec![Retouch::Stroke(Arc::new(limited))];
    let after = render(&document);
    for y in 0..60 {
        for x in 0..60 {
            let is_inside = (20..40).contains(&x) && (20..40).contains(&y);
            let expected = if is_inside {
                Some(BLUE)
            } else {
                before.get(x, y)
            };
            assert_eq!(after.get(x, y), expected, "{x},{y}");
        }
    }
}

#[test]
fn pixelating_leaves_even_squares_and_nothing_outside() {
    let mut document = Document::from_image("Photo", gradient(Size::new(60, 60)));
    let before = render(&document);
    let id = document.layers()[0].id();
    document.layer_mut(id).unwrap().retouches = vec![Retouch::Obscure {
        region: square(10.0, 10.0, 40.0),
        how: Obscure::Pixelate(10.0),
    }];
    let after = render(&document);
    assert_eq!(after.get(12, 12), after.get(17, 17));
    assert_ne!(after.get(12, 12), after.get(32, 12));
    assert_eq!(after.get(5, 30), before.get(5, 30));
    assert_eq!(after.get(55, 30), before.get(55, 30));
}

#[test]
fn erasing_and_masking_follow_the_opacity_of_the_brush() {
    let faint = |mode| {
        Arc::new(Stroke {
            color: Rgba8([0, 0, 0, 51]),
            ..Stroke::clone(&stroke(mode, &[(10.0, 10.0)], 12.0, 1.0))
        })
    };
    let mut document = Document::new(Size::new(20, 20));
    let id = document.add_layer("Red", filled(Size::new(20, 20), RED));
    let layer = document.layer_mut(id).unwrap();
    layer.retouches = vec![Retouch::Stroke(faint(StrokeMode::Erase))];
    layer.mask = Some(Mask {
        enabled: true,
        starts_hidden: false,
        shape: None,
        strokes: vec![faint(StrokeMode::Erase)],
        ..Mask::default()
    });
    // Eighty percent, twice.
    assert_eq!(render(&document).get(10, 10).unwrap().0[3], 163);
}

#[test]
fn backdrops_have_nothing_of_the_subject() {
    let size = Size::new(200, 120);
    let mut image = PixelBuffer::filled(size, Rgba8([20, 90, 200, 255])).unwrap();
    let mut shape = vec![0; 200 * 120];
    for y in 30..90 {
        for x in 60..140 {
            image.pixels_mut()[y * 200 + x] = [250, 40, 10, 255];
            shape[y * 200 + x] = 255;
        }
    }
    let mut document = Document::from_image("Photo", Arc::new(image));
    let id = document.layers()[0].id();
    document.layer_mut(id).unwrap().mask = Some(Mask {
        enabled: true,
        shape: Some(Arc::new(Coverage::new(size, shape).unwrap())),
        ..Mask::default()
    });
    let mut composer = Composer::new();
    let backdrop = composer.backdrop(&document.layers()[0]).unwrap();
    assert_eq!(backdrop.size(), size);
    for pixel in backdrop.pixels() {
        assert!(pixel[0].abs_diff(20) < 3 && pixel[2].abs_diff(200) < 3 && pixel[3] == 255);
    }

    // The hidden parts can be hinted at, without changing anything for good.
    let corner = |composer: &mut Composer| composer.render(&document, 1.0).unwrap().pixels()[0];
    assert_eq!(corner(&mut composer)[3], 0);
    composer.revealed = Some(id);
    let [r, g, b, a] = corner(&mut composer);
    assert!([r, g, b] == [20, 90, 200] && (60..120).contains(&a));
    composer.revealed = None;
    assert_eq!(corner(&mut composer)[3], 0);
}
