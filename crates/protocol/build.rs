//! Collects `catalogue/*.json` (one JSON array of widget definitions per group) and
//! `templates/*.json` (one JSON array of page templates per group) so that adding a widget group
//! or a template never needs an edit to shared Rust code.
use std::{env, fs, path::PathBuf};

/// Generates `<out_name>` containing `pub static <static_name>: &[(&str, &str)]` of
/// `(file stem, file text)` for every `*.json` in `dir_name`.
fn collect(dir_name: &str, static_name: &str, out_name: &str) {
    let dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join(dir_name);
    println!("cargo:rerun-if-changed={dir_name}");
    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "json"))
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    let mut out = format!("pub static {static_name}: &[(&str, &str)] = &[\n");
    for f in &files {
        println!("cargo:rerun-if-changed={}", f.display());
        let name = f.file_stem().unwrap().to_string_lossy();
        let path = f.to_string_lossy().replace('\\', "/");
        out.push_str(&format!("    ({name:?}, include_str!({path:?})),\n"));
    }
    out.push_str("];\n");
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join(out_name),
        out,
    )
    .unwrap();
}

fn main() {
    collect("catalogue", "CATALOGUE_FILES", "catalogue_files.rs");
    collect("templates", "TEMPLATE_FILES", "template_files.rs");
    collect("locales", "LOCALE_FILES", "locale_files.rs");
}
