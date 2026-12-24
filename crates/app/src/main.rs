#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod command;
mod convert;
mod editor;
mod files;
mod folder;
mod gpu;
mod language;
mod loader;
mod platform;
mod player;
mod single_instance;
mod thumbnails;
mod ui;
mod view;

use std::{env, path::PathBuf, process::ExitCode, time::Instant};

use winit::event_loop::EventLoop;

use app::App;

fn main() -> ExitCode {
    let started = Instant::now();
    let path = env::args_os()
        .nth(1)
        .filter(|path| !path.is_empty())
        // Neighbors, recent files and Explorer all need the full path.
        .map(|path| std::path::absolute(&path).unwrap_or_else(|_| path.into()));
    let is_benchmark = env::var_os(app::BENCHMARK_VARIABLE).is_some();
    if !is_benchmark && single_instance::hand_over(path.as_deref()) {
        return ExitCode::SUCCESS;
    }
    match run(started, path) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("VibeImage: {error}");
            platform::show_error(&error.to_string());
            ExitCode::FAILURE
        }
    }
}

fn run(started: Instant, path: Option<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    let event_loop = EventLoop::with_user_event().build()?;
    let mut app = App::new(started, path, event_loop.create_proxy())?;
    event_loop.run_app(&mut app)?;
    app.finish().map_err(Into::into)
}
