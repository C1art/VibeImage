use cutout::{PlainOptions, SILUETA, find_on_plain};
use pixels::{Coverage, PixelBuffer, Rgba8, Size};

const SIDE: u32 = 80;
const OPTIONS: PlainOptions = PlainOptions {
    tolerance: 0.1,
    inside: false,
};

/// A ring with soft edges on whatever `background` says.
fn ring(background: impl Fn(u32, u32) -> [f32; 3]) -> PixelBuffer {
    let data = (0..SIDE * SIDE)
        .flat_map(|index| {
            let (x, y) = (index % SIDE, index / SIDE);
            let middle = SIDE as f32 / 2.0 - 0.5;
            let distance = (x as f32 - middle).hypot(y as f32 - middle);
            let share = (30.0 - distance).min(distance - 12.0).clamp(0.0, 1.0);
            let [r, g, b] = background(x, y);
            let mix = |back: f32, front: f32| (back + (front - back) * share) as u8;
            [mix(r, 200.0), mix(g, 20.0), mix(b, 40.0), 255]
        })
        .collect();
    PixelBuffer::from_rgba(Size::new(SIDE, SIDE), data).unwrap()
}

fn at(found: &Coverage, x: u32, y: u32) -> u8 {
    found.values()[(y * SIDE + x) as usize]
}

#[test]
fn plain_backgrounds_are_found_up_to_the_subject() {
    let gradient = |_, y| [250.0 - y as f32, 250.0 - y as f32, 255.0];
    let checkers = |x, y| {
        [if (x / 8 + y / 8) % 2 == 0 {
            255.0
        } else {
            204.0
        }; 3]
    };
    for image in [ring(|_, _| [255.0; 3]), ring(gradient), ring(checkers)] {
        let found = find_on_plain(&image, OPTIONS).unwrap();
        // Outside, in the ring, and in its hole.
        assert_eq!(
            [at(&found, 2, 40), at(&found, 20, 40), at(&found, 40, 40)],
            [0, 255, 255]
        );
        let inside = PlainOptions {
            inside: true,
            ..OPTIONS
        };
        let found = find_on_plain(&image, inside).unwrap();
        assert_eq!([at(&found, 20, 40), at(&found, 40, 40)], [255, 0]);
        // The edge is neither jagged nor blurry.
        let soft = found.values().iter().filter(|v| (1..255).contains(*v));
        assert!((50..800).contains(&soft.count()));
    }
}

#[test]
fn images_without_subject_or_plain_background_are_left_alone() {
    let size = Size::new(SIDE, SIDE);
    let plain = PixelBuffer::filled(size, Rgba8([90, 90, 90, 255])).unwrap();
    assert_eq!(find_on_plain(&plain, OPTIONS), None);
    let noise = ring(|x, y| {
        [
            (x * 97 % 256) as f32,
            (y * 57 % 256) as f32,
            (x * y % 256) as f32,
        ]
    });
    assert_eq!(find_on_plain(&noise, OPTIONS), None);
    let tiny = PixelBuffer::filled(Size::new(1, 1), Rgba8([0; 4])).unwrap();
    assert_eq!(find_on_plain(&tiny, OPTIONS), None);
}

#[test]
fn damaged_models_are_errors() {
    let image = ring(|_, _| [255.0; 3]);
    for file in [Vec::new(), b"not a model".to_vec()] {
        assert!(SILUETA.find_subject(file, &image).is_err());
    }
}

#[test]
#[ignore = "needs the model, whose path is taken from VIBEIMAGE_MODEL"]
fn silueta_finds_the_subject() {
    let file = std::fs::read(std::env::var_os("VIBEIMAGE_MODEL").unwrap()).unwrap();
    let found = SILUETA
        .find_subject(file, &ring(|_, _| [230.0, 240.0, 250.0]))
        .unwrap()
        .unwrap();
    assert!(at(&found, 2, 2) < 20 && at(&found, 20, 40) > 200);
}
