//! Scanner for `assets/widgets/*.js` (one preview module per widget group).
//!
//! Shared by `build.rs` (which emits the embedded list) and the library (which tests it), so
//! adding a group is "drop a file": no Rust edit is needed.

use std::{fs, path::Path};

/// True for file names the editor will serve: `<name>.js` with a conservative character set.
pub fn is_module_name(name: &str) -> bool {
    name.strip_suffix(".js").is_some_and(|stem| {
        !stem.is_empty()
            && stem
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
    })
}

/// Sorted module file names found in `dir` (empty when the directory is missing).
pub fn module_files(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .map(|rd| {
            rd.filter_map(|e| e.ok())
                .filter(|e| e.path().is_file())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| is_module_name(n))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    names
}

/// Rust source of `pub static WIDGET_FILES: &[(&str, &str)]` embedding every module in `dir`.
pub fn generate(dir: &Path) -> String {
    let mut out = String::from("pub static WIDGET_FILES: &[(&str, &str)] = &[\n");
    for name in module_files(dir) {
        let path = dir.join(&name).to_string_lossy().replace('\\', "/");
        out.push_str(&format!("    ({name:?}, include_str!({path:?})),\n"));
    }
    out.push_str("];\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn module_names() {
        assert!(is_module_name("core.js") && is_module_name("my-group_2.js"));
        assert!(!is_module_name("README.md") && !is_module_name(".js"));
        assert!(
            !is_module_name("a b.js") && !is_module_name("../x.js") && !is_module_name("x.json")
        );
    }

    #[test]
    fn generate_lists_a_dummy_asset_in_a_temp_copy() {
        let dir = std::env::temp_dir().join(format!("rustbox-widgets-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        for (n, c) in [
            ("zeta.js", "// z"),
            ("alpha.js", "// a"),
            ("README.md", "# no"),
            ("bad name.js", "// x"),
        ] {
            fs::write(dir.join(n), c).unwrap();
        }
        fs::create_dir(dir.join("sub.js")).unwrap();
        assert_eq!(module_files(&dir), ["alpha.js", "zeta.js"]);
        let code = generate(&dir);
        let (a, z) = (
            code.find("\"alpha.js\"").unwrap(),
            code.find("\"zeta.js\"").unwrap(),
        );
        assert!(a < z && code.contains("include_str!") && !code.contains("README"));
        assert_eq!(code.matches("include_str!").count(), 2);
        fs::remove_dir_all(&dir).unwrap();
        // a missing directory yields an empty table, not a build failure
        assert_eq!(module_files(&dir), Vec::<String>::new());
        assert!(!generate(&dir).contains("include_str!"));
    }
}
