//! Generates `providers_gen.rs`: one `#[path] mod` per `src/providers/*.rs` file (except `mod.rs`)
//! and `register_all`, so adding a provider group never edits a shared file.
use std::{env, fs, path::PathBuf};

fn main() {
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("src/providers");
    println!("cargo:rerun-if-changed=src/providers");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "rs"))
                .filter(|p| p.file_stem().is_some_and(|s| s != "mod"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    let mut mods = String::new();
    let mut calls = String::new();
    for f in &files {
        println!("cargo:rerun-if-changed={}", f.display());
        let name = f.file_stem().unwrap().to_string_lossy().replace('-', "_");
        let path = f.to_string_lossy().replace('\\', "/");
        mods.push_str(&format!("#[path = {path:?}]\npub mod {name};\n"));
        calls.push_str(&format!("    {name}::register(reg);\n"));
    }
    let out = format!(
        "{mods}\n/// Calls `register` of every provider file, sorted by file name.\npub fn register_all(reg: &mut crate::platform::Registry) {{\n{calls}}}\n"
    );
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("providers_gen.rs"),
        out,
    )
    .unwrap();
}
