//! Widget group scanner, shared by `build.rs` and a unit test (`#[path]` include).
//!
//! Every `src/widgets/<group>.rs` except `mod.rs` is a widget group exposing
//! `pub fn register(reg: &mut WidgetRegistry)`. [`generate`] returns the Rust
//! source that declares the modules and a `register_all` calling each of them.

use std::path::Path;

/// Sorted group names (file stems) found in `dir`.
pub fn scan_groups(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok().map(|e| e.path()))
                .filter(|p| p.extension().is_some_and(|x| x == "rs"))
                .filter_map(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
                .filter(|n| n != "mod" && is_ident(n))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

fn is_ident(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with(|c: char| c.is_ascii_digit())
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Source text of the generated registration module for the groups in `dir`.
pub fn generate(dir: &Path) -> String {
    let mut out = String::new();
    let names = scan_groups(dir);
    for n in &names {
        let path = dir
            .join(format!("{n}.rs"))
            .to_string_lossy()
            .replace('\\', "/");
        out.push_str(&format!("#[path = {path:?}]\npub mod {n};\n"));
    }
    out.push_str(
        "\n/// Registers every widget group found in `src/widgets/*.rs` (generated).\n\
         pub fn register_all(reg: &mut crate::widgets::WidgetRegistry) {\n",
    );
    for n in &names {
        out.push_str(&format!("    {n}::register(reg);\n"));
    }
    out.push_str("}\n");
    out
}
