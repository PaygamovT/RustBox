//! Embeds every `assets/widgets/*.js` so a new widget group only has to add a file.
use std::{env, fs, path::PathBuf};

#[path = "src/widget_assets.rs"]
mod widget_assets;

fn main() {
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("assets")
        .join("widgets");
    println!("cargo:rerun-if-changed=assets/widgets");
    for name in widget_assets::module_files(&dir) {
        println!("cargo:rerun-if-changed=assets/widgets/{name}");
    }
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("widget_files.rs"),
        widget_assets::generate(&dir),
    )
    .unwrap();
}
