#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]
#![cfg_attr(all(test, not(windows)), allow(dead_code))]

#[cfg(not(any(windows, test)))]
compile_error!("MarkDown requires Windows. Use cargo test for portable core tests.");

#[cfg(windows)]
mod app;
mod cache;
#[cfg(windows)]
mod clipboard;
#[cfg(windows)]
mod editor;
mod edits;
mod file_text;
mod json;
mod links;
mod markdown;
mod math;
#[cfg(windows)]
mod math_vector;
mod progressive;
mod search;
mod settings;
mod storage;

#[cfg(windows)]
use std::path::PathBuf;

#[cfg(windows)]
fn main() {
    let paths: Vec<PathBuf> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    if let Err(error) = app::run(paths) {
        // A release build has no console. During development this remains visible
        // under a debugger and keeps startup free from log-file I/O.
        eprintln!("MarkDown failed to start: {error}");
    }
}
