//! Concatenate shared tokens/base CSS and every component's `styles.css`
//! into one stylesheet embedded in the binary. Order: shared first, then
//! component folders alphabetically.

use std::fs;
use std::path::{Path, PathBuf};

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("manifest dir"));
    let src = manifest.join("src");
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("out dir"));

    println!("cargo:rerun-if-changed=src/shared/styles");
    println!("cargo:rerun-if-changed=src/components");

    let mut css_files: Vec<PathBuf> = Vec::new();
    let shared_dir = src.join("shared").join("styles");
    if let Ok(entries) = fs::read_dir(&shared_dir) {
        let mut paths: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
        paths.sort();
        for path in paths {
            if path.extension().is_some_and(|ext| ext == "css") {
                css_files.push(path);
            }
        }
    }
    let components_dir = src.join("components");
    if let Ok(entries) = fs::read_dir(&components_dir) {
        let mut dirs: Vec<PathBuf> = entries
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.is_dir())
            .collect();
        dirs.sort();
        for dir in dirs {
            let css = dir.join("styles.css");
            if css.is_file() {
                css_files.push(css);
            }
        }
    }
    let mut bundle = String::new();
    for path in &css_files {
        let display = path.display();
        println!("cargo:rerun-if-changed={display}");
        let content = fs::read_to_string(path).unwrap_or_else(|e| panic!("read {display}: {e}"));
        bundle.push_str(&format!("\n/* ===== {} ===== */\n", relative(&src, path)));
        bundle.push_str(&content);
        bundle.push('\n');
    }
    fs::write(out.join("app.css"), bundle).expect("write app.css");
}

fn relative(base: &Path, path: &Path) -> String {
    path.strip_prefix(base)
        .unwrap_or(path)
        .display()
        .to_string()
}
