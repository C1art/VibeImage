use std::sync::Arc;

use document::{
    Alignment, BlendMode, Document, DocumentError, EditKey, History, LayerContent, Mask, Point,
    Region, RegionShape, Retouch, ShapeContent, ShapeKind, Stroke, StrokeMode, TextContent,
    read_project, write_project,
};
use pixels::{PixelBuffer, Rgba8, Size};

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
    })
}

/// Uses every kind of layer and edit.
fn full_document() -> Document {
    let mut document = Document::from_image("Photo", image(Size::new(40, 30)));
    let photo = document.layers()[0].id();
    document.duplicate_layer(photo).unwrap();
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
        strokes: vec![stroke(StrokeMode::Paint)],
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
