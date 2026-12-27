#![windows_subsystem = "windows"]

mod app;
mod clipboard;
mod editor;
mod markdown;
mod math;
mod math_vector;
mod settings;

use std::path::PathBuf;

fn main() {
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if let Err(error) = app::run(paths) {
        // A release build has no console. During development this remains visible
        // under a debugger and keeps startup free from log-file I/O.
        eprintln!("MarkDown failed to start: {error}");
    }
}
