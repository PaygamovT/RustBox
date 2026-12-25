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
    // the panel itself for the preview, made by tools/build-panel; optional
    println!("cargo:rerun-if-changed=assets/panel");
    let wasm = dir.with_file_name("panel").join("panel.wasm.gz");
    let value = if wasm.is_file() {
        format!("Some(include_bytes!({:?}))", wasm)
    } else {
        "None".into()
    };
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("panel_file.rs"),
        format!("pub static PANEL_WASM_GZ: Option<&[u8]> = {value};\n"),
    )
    .unwrap();
}
