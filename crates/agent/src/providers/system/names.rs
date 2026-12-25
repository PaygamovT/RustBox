//! What a program is called: Windows keeps the maker's name in the file ("Google Chrome" for
//! `chrome.exe`, the name the task manager shows). Read once per file.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Longer texts are sentences, not names.
const MAX_CHARS: usize = 48;

#[derive(Default)]
pub struct Names(HashMap<PathBuf, Option<String>>);

impl Names {
    pub fn of(&mut self, exe: &Path) -> Option<String> {
        if let Some(known) = self.0.get(exe) {
            return known.clone();
        }
        let name = described(exe).and_then(|(description, product)| choose(&description, &product));
        self.0.insert(exe.to_path_buf(), name.clone());
        name
    }
}

/// The description, unless it is a slogan ("The free recycle bin for your tray"): then the product
/// it belongs to. Parts of Windows all belong to "Microsoft Windows Operating System".
fn choose(description: &str, product: &str) -> Option<String> {
    let slogan = description.split_whitespace().count() > 4;
    let product = usable(product).filter(|p| slogan && !p.contains("Windows"));
    product.or_else(|| usable(description))
}

/// The name in a description, or `None` when it says nothing about the program.
fn usable(description: &str) -> Option<String> {
    let name = description.trim().trim_end_matches(".exe").trim();
    let empty_words = ["electron", "application", "app", "todo: <file description>"];
    let fine = !name.is_empty() && name.chars().count() <= MAX_CHARS && !empty_words.contains(&name.to_lowercase().as_str());
    fine.then(|| name.to_string())
}

#[cfg(not(windows))]
fn described(_: &Path) -> Option<(String, String)> {
    None
}

/// `FileDescription` and `ProductName` of the file's version information, in its first language.
#[cfg(windows)]
fn described(exe: &Path) -> Option<(String, String)> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};

    let path = HSTRING::from(exe.as_os_str());
    // SAFETY: the block is as long as the first call asked for and outlives the pointers into it;
    // it is made of u32, so every value in it is aligned. Lengths are checked against the block.
    unsafe {
        let len = GetFileVersionInfoSizeW(&path, None);
        if len == 0 {
            return None;
        }
        let mut block = vec![0u32; len.div_ceil(4) as usize];
        GetFileVersionInfoW(&path, None, len, block.as_mut_ptr().cast()).ok()?;
        let range = block.as_ptr_range();
        // the value as 16-bit units; `units` says how the call counts its length
        let value = |name: &str, bytes_per_unit: usize| {
            let (mut at, mut n) = (std::ptr::null_mut(), 0u32);
            let found = VerQueryValueW(block.as_ptr().cast(), &HSTRING::from(name), &mut at, &mut n).as_bool();
            let (at, n) = (at.cast::<u16>().cast_const(), n as usize * bytes_per_unit / 2);
            let inside = found && at.cast() >= range.start && at.wrapping_add(n).cast() <= range.end;
            inside.then(|| std::slice::from_raw_parts(at, n))
        };
        let languages = value("\\VarFileInfo\\Translation", 1)?;
        let (lang, page) = (languages.first()?, languages.get(1)?);
        let text = |key: &str| {
            let text = value(&format!("\\StringFileInfo\\{lang:04x}{page:04x}\\{key}"), 2)?;
            Some(String::from_utf16_lossy(text).trim_end_matches('\0').to_string())
        };
        Some((text("FileDescription")?, text("ProductName").unwrap_or_default()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_that_help() {
        assert_eq!(usable(" Google Chrome ").as_deref(), Some("Google Chrome"));
        assert_eq!(usable("Setup.exe").as_deref(), Some("Setup"));
        assert_eq!(usable("Electron"), None);
        assert_eq!(usable(""), None);
        assert_eq!(usable(&"long ".repeat(20)), None);
        assert_eq!(choose("The free recycle bin for your tray", "MiniBin").as_deref(), Some("MiniBin"));
        assert_eq!(choose("Google Chrome", "Chrome").as_deref(), Some("Google Chrome"));
        let windows = "Microsoft® Windows® Operating System";
        assert_eq!(choose("Host Process for Windows Services", windows).as_deref(), Some("Host Process for Windows Services"));
        assert_eq!(choose("Does this and that and more", "").as_deref(), Some("Does this and that and more"));
    }

    #[cfg(windows)]
    #[test]
    fn names_of_real_files() {
        let mut names = Names::default();
        let system = std::env::var("SystemRoot").unwrap();
        let shell = Path::new(&system).join("explorer.exe");
        let name = names.of(&shell).expect("explorer.exe has a description");
        // the same file by the name of its device, as the list of processes knows it
        let list = super::super::winprocs::Source::default().all().unwrap();
        if let Some(p) = list.iter().find(|p| p.name.eq_ignore_ascii_case("explorer.exe")) {
            assert_eq!(names.of(&super::super::winprocs::image(p.pid).unwrap()).as_ref(), Some(&name));
            names.0.retain(|path, _| path == &shell);
        }
        assert!(!name.to_lowercase().contains("explorer.exe") && !name.contains('\0'), "{name:?}");
        assert_eq!(names.of(&shell), Some(name));
        assert_eq!(names.of(Path::new("C:/no/such/file.exe")), None);
        assert_eq!(names.0.len(), 2);
    }
}
