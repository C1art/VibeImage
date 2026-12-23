//! Measures the time from process start until the first image is on screen.

use std::{
    fs,
    process::Command,
    time::{Duration, Instant},
};

use codec::{EncodeOptions, Format, Metadata};
use pixels::{PixelBuffer, Size};

const RUNS: usize = 10;

#[test]
#[ignore = "opens windows; run it on a real GPU"]
fn startup() {
    // 12 megapixels with some detail, like a phone photo.
    let size = Size::new(4000, 3000);
    let data = (0..size.width * size.height)
        .flat_map(|i| {
            let (x, y) = (i % size.width, i / size.width);
            let noise = (x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)) % 24;
            [(x / 16) as u8, (y / 12) as u8, (100 + noise) as u8, 255]
        })
        .collect();
    let image = PixelBuffer::from_rgba(size, data).unwrap();
    let options = EncodeOptions::new(Format::Jpeg);
    let path = std::env::temp_dir().join(format!("vibeimage-startup-{}.jpg", std::process::id()));
    fs::write(
        &path,
        codec::encode(&image, &Metadata::default(), options).unwrap(),
    )
    .unwrap();

    let mut times: Vec<(Duration, Duration)> = (0..RUNS)
        .map(|_| {
            let started = Instant::now();
            let output = Command::new(env!("CARGO_BIN_EXE_vibeimage"))
                .arg(&path)
                .env("VIBEIMAGE_STARTUP_BENCHMARK", "1")
                .output()
                .unwrap();
            let total = started.elapsed();
            assert!(output.status.success(), "{output:?}");
            let inside = String::from_utf8(output.stdout).unwrap();
            (Duration::from_micros(inside.trim().parse().unwrap()), total)
        })
        .collect();
    fs::remove_file(&path).unwrap();
    times.sort();
    println!("first image on screen, {RUNS} runs of a 12 MP JPEG:");
    println!("  fastest {:?}", times[0].0);
    println!("  median  {:?}", times[RUNS / 2].0);
    println!("  slowest {:?}", times[RUNS - 1].0);
}
