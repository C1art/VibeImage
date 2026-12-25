use std::sync::Arc;

use document::{
    Alignment, BlendMode, Document, DocumentError, EditKey, FlipAxis, History, LayerContent, Mask,
    MaskEdges, Obscure, Outline, Point, Region, RegionShape, Retouch, Shadow, ShapeContent,
    ShapeKind, Stroke, StrokeMode, TextContent, read_project, write_project,
};
use pixels::{Coverage, PixelBuffer, QuarterTurn, Rgba8, Size};

fn image(size: Size) -> Arc<PixelBuffer> {
    Arc::new(PixelBuffer::filled(size, Rgba8([10, 20, 30, 128])).unwrap())
}

fn stroke(mode: StrokeMode) -> Arc<Stroke> {
    Arc::new(Stroke {
        mode,
        points: vec![Point::new(1.0, 2.0), Point::new(3.5, 4.25)],
        diameter: 5.0,
        hardness: 0.5,
        color: Rgba8([1, 2, 3, 200]),
        clip: None,
    })
}

/// Everything that version 1 of the format had.
fn document_of_version_1() -> Document {
    let mut document = Document::from_image("Photo", image(Size::new(40, 30)));
    let photo = document.layers()[0].id();
    document.duplicate_layer(photo, "Photo copy").unwrap();
    document.add_layer("Paint", LayerContent::Paint(Size::new(40, 30)));
    document.add_layer(
        "Text",
        LayerContent::Text(TextContent {
            text: "Hello\nworld".into(),
            font: "Segoe UI".into(),
            size: 12.0,
            bold: true,
            italic: false,
            color: Rgba8([255, 0, 0, 255]),
            alignment: Alignment::Center,
        }),
    );
    document.add_layer(
        "Arrow",
        LayerContent::Shape(ShapeContent {
            kind: ShapeKind::Arrow,
            size: Size::new(20, 10),
            color: Rgba8([0, 0, 255, 255]),
            stroke_width: Some(2.0),
            corner_radius: 0.0,
        }),
    );
    let layer = document.layer_mut(photo).unwrap();
    layer.opacity = 0.5;
    layer.blend = BlendMode::Overlay;
    layer.transform.rotation = 0.3;
    layer.adjustments.contrast = 0.25;
    layer.filters.blur = 1.5;
    layer.visible = false;
    layer.mask = Some(Mask {
        enabled: true,
        starts_hidden: true,
        shape: None,
        strokes: vec![stroke(StrokeMode::Paint)],
        ..Mask::default()
    });
    layer.retouches = vec![
        Retouch::Stroke(stroke(StrokeMode::Erase)),
        Retouch::Clear(Region {
            shape: RegionShape::Ellipse,
            corners: [Point::new(0.0, 0.5); 4],
        }),
    ];
    document
}

/// Uses every kind of layer and edit.
fn full_document() -> Document {
    let mut document = document_of_version_1();
    let region = Region {
        shape: RegionShape::Rectangle,
        corners: [(1.0, 1.0), (9.0, 1.0), (9.0, 5.0), (1.0, 5.0)].map(|(x, y)| Point::new(x, y)),
    };
    let color = Rgba8([9, 8, 7, 6]);
    let id = document.layers()[1].id();
    let layer = document.layer_mut(id).unwrap();
    layer.blend = BlendMode::SoftLight;
    layer.effects.outline = Some(Outline { width: 3.0, color });
    layer.effects.shadow = Some(Shadow {
        offset: Point::new(4.0, 5.0),
        blur: 2.0,
        color,
    });
    let clipped = Stroke {
        clip: Some(region.clone()),
        ..Stroke::clone(&stroke(StrokeMode::Paint))
    };
    layer.mask = Some(Mask {
        enabled: true,
        starts_hidden: false,
        shape: Some(Arc::new(
            Coverage::new(Size::new(3, 2), vec![0, 1, 127, 128, 254, 255]).unwrap(),
        )),
        strokes: vec![stroke(StrokeMode::Erase)],
        edges: MaskEdges {
            shift: -1.5,
            softness: 2.0,
            cleans_colors: true,
        },
    });
    layer.retouches = vec![
        Retouch::Stroke(Arc::new(clipped)),
        Retouch::Fill {
            region: region.clone(),
            color,
        },
        Retouch::Obscure {
            region,
            how: Obscure::Pixelate(4.0),
        },
    ];
    document
}

#[test]
fn projects_of_version_1_still_open() {
    let bytes = include_bytes!("../../../tests/fixtures/project-v1.vibe");
    let mut expected = document_of_version_1();
    // The opacity of these strokes used to be ignored, so the picture must stay as it was.
    let id = expected.layers()[0].id();
    let layer = expected.layer_mut(id).unwrap();
    let opaque = |stroke: &Arc<Stroke>| {
        let mut stroke = Stroke::clone(stroke);
        stroke.color.0[3] = 255;
        Arc::new(stroke)
    };
    if let Some(mask) = &mut layer.mask {
        mask.strokes[0] = opaque(&mask.strokes[0]);
    }
    layer.retouches[0] = Retouch::Stroke(opaque(&stroke(StrokeMode::Erase)));
    assert_eq!(read_project(bytes).unwrap(), expected);
}

#[test]
fn turning_and_mirroring_the_canvas_moves_every_pixel_along() {
    let mut document = Document::new(Size::new(40, 30));
    let id = document.add_layer("Paint", LayerContent::Paint(Size::new(10, 6)));
    let transform = &mut document.layer_mut(id).unwrap().transform;
    transform.center = Point::new(12.0, 8.0);
    transform.rotation = 0.4;
    transform.scale_x = -1.5;
    let corners = |document: &Document| {
        let transform = document.layer(id).unwrap().transform;
        transform
            .to_canvas(Size::new(10, 6))
            .corners(Size::new(10, 6))
    };
    let before = document.clone();
    let assert_moved = |document: &Document, to: fn(Point) -> Point| {
        for (old, new) in corners(&before).into_iter().zip(corners(document)) {
            assert!(to(old).distance(new) < 1e-3, "{old:?} went to {new:?}");
        }
    };
    document.rotate(QuarterTurn::Quarter);
    assert_eq!(document.canvas(), Size::new(30, 40));
    assert_moved(&document, |p| Point::new(30.0 - p.y, p.x));
    document.rotate(QuarterTurn::ThreeQuarters);
    document.flip(FlipAxis::Vertical);
    assert_eq!(document.canvas(), Size::new(40, 30));
    assert_moved(&document, |p| Point::new(p.x, 30.0 - p.y));
}

#[test]
fn projects_round_trip() {
    let document = full_document();
    let bytes = write_project(&document).unwrap();
    assert_eq!(read_project(&bytes).unwrap(), document);
}

#[test]
fn damaged_projects_are_errors() {
    let bytes = write_project(&full_document()).unwrap();
    for length in 0..bytes.len() {
        assert!(read_project(&bytes[..length]).is_err(), "cut at {length}");
    }
    let mut newer = bytes.clone();
    newer[8] = 99;
    assert!(matches!(
        read_project(&newer),
        Err(DocumentError::TooNew(99))
    ));

    let mut huge = bytes;
    let start = huge
        .windows(7)
        .position(|window| window == b"[40,30]")
        .unwrap();
    huge[start..start + 7].copy_from_slice(b"[0,300]");
    assert!(read_project(&huge).is_err());
}

#[test]
fn undo_and_redo_restore_exact_documents() {
    let mut history = History::new(full_document());
    let original = history.document().clone();
    let id = original.layers()[2].id();
    history.edit(|document| document.remove_layer(id));
    let edited = history.document().clone();

    assert!(history.undo());
    assert_eq!(history.document(), &original);
    assert!(history.redo());
    assert_eq!(history.document(), &edited);

    history.undo();
    history.edit(|document| document.crop(Point::new(1.0, 1.0), Size::new(5, 5)));
    assert!(!history.can_redo(), "a new edit replaces the undone ones");
}

#[test]
fn a_drag_is_one_step_and_no_change_is_none() {
    let mut history = History::new(full_document());
    let original = history.document().clone();
    let id = original.layers()[1].id();
    let key = EditKey {
        layer: Some(id),
        what: "opacity",
    };
    for opacity in [0.9, 0.8, 0.7] {
        history.edit_continuously(key, |document| {
            document.layer_mut(id).unwrap().opacity = opacity;
        });
    }
    history.finish_edit();
    history.edit(|_| {});
    assert!(history.undo());
    assert_eq!(history.document(), &original);
    assert!(!history.can_undo());
}

#[test]
fn cropping_and_resizing_keep_layers_in_place_on_the_picture() {
    let mut document = Document::from_image("Photo", image(Size::new(100, 80)));
    let id = document.layers()[0].id();
    document.crop(Point::new(10.0, 20.0), Size::new(50, 40));
    assert_eq!(
        document.layer(id).unwrap().transform.center,
        Point::new(40.0, 20.0)
    );
    document.resize(Size::new(100, 80));
    let transform = document.layer(id).unwrap().transform;
    assert_eq!(transform.center, Point::new(80.0, 40.0));
    assert_eq!((transform.scale_x, transform.scale_y), (2.0, 2.0));
}

#[test]
fn reopened_projects_count_as_the_same_whatever_was_deleted_before() {
    let mut document = Document::new(Size::new(8, 8));
    let first = document.add_layer("Gone", LayerContent::Paint(Size::new(8, 8)));
    document.add_layer("Kept", LayerContent::Paint(Size::new(8, 8)));
    document.remove_layer(first);
    let reopened = read_project(&write_project(&document).unwrap()).unwrap();
    assert!(reopened.has_same_content(&document));
    let kept = document.layers()[0].id();
    document.layer_mut(kept).unwrap().opacity = 0.5;
    assert!(!reopened.has_same_content(&document));
}
