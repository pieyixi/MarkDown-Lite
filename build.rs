use std::env;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/app.rc");
    println!("cargo:rerun-if-changed=assets/app.ico");
    println!("cargo:rerun-if-changed=assets/markdown-file.ico");

    let target = env::var("TARGET").unwrap_or_default();
    if !target.contains("windows-gnu") {
        return;
    }

    let output =
        PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR is set")).join("markdown-app-icon.o");
    let windres = env::var_os("WINDRES").unwrap_or_else(|| "windres".into());
    let status = Command::new(windres)
        .args(["--codepage=65001", "assets/app.rc", "-O", "coff", "-o"])
        .arg(&output)
        .status()
        .expect("failed to start windres; add MinGW bin to PATH");
    assert!(status.success(), "windres failed to compile the app icon");
    println!("cargo:rustc-link-arg={}", output.display());
}
