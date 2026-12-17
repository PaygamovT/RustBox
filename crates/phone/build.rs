//! Build script.
//!
//! Only job: on `windows-gnu`, Rust's bundled mini-MinGW has no `libimm32.a`,
//! which miniquad (the macroquad windowing layer) links for IME support. When it
//! is missing we generate an import library with the bundled `dlltool`.
//! Failure is not fatal (a full MinGW or the MSVC toolchain does not need this).

use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

const IMM32_DEF: &str = "LIBRARY imm32.dll\nEXPORTS\n\
ImmGetCompositionStringW\nImmAssociateContextEx\nImmAssociateContext\nImmCreateContext\n\
ImmSetCompositionWindow\nImmSetCandidateWindow\nImmGetOpenStatus\nImmSetOpenStatus\n\
ImmGetContext\nImmReleaseContext\nImmDestroyContext\n";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let target = env::var("TARGET").unwrap_or_default();
    if target != "x86_64-pc-windows-gnu" {
        return;
    }
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let def = out.join("imm32.def");
    let lib = out.join("libimm32.a");
    if std::fs::write(&def, IMM32_DEF).is_err() {
        return;
    }
    let ok = dlltool_candidates()
        .into_iter()
        .any(|tool| run_dlltool(&tool, &def, &lib));
    if ok {
        println!("cargo:rustc-link-search=native={}", out.display());
    } else {
        println!("cargo:warning=could not generate libimm32.a; linking may fail on windows-gnu");
    }
}

fn run_dlltool(tool: &Path, def: &Path, lib: &Path) -> bool {
    Command::new(tool)
        .args(["-m", "i386:x86-64", "-D", "imm32.dll", "-d"])
        .arg(def)
        .arg("-l")
        .arg(lib)
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn dlltool_candidates() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Ok(rustc) = env::var("RUSTC") {
        if let Ok(o) = Command::new(rustc).args(["--print", "sysroot"]).output() {
            let root = PathBuf::from(String::from_utf8_lossy(&o.stdout).trim());
            v.push(root.join("lib/rustlib/x86_64-pc-windows-gnu/bin/self-contained/dlltool.exe"));
        }
    }
    v.push(PathBuf::from("dlltool"));
    v.push(PathBuf::from("x86_64-w64-mingw32-dlltool"));
    v
}
