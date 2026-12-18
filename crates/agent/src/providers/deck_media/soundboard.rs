//! Soundboard: plays the audio files of one configured folder through a chosen output device.
//! Only plain file names inside that folder (no sub-folders, no `..`, no links out) with an audio
//! extension and a sane size can be played; one sound at a time (a new one replaces the old one).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use rustbox_protocol::Widget;
use serde_json::{json, Value};

use super::audio::{Playback, Source};
use super::{opt_f64, opt_str, require_kind, unsupported, Throttle, SUPPORTED};
use crate::platform::{ActionHandler, Provider, ProviderCtx, Registry};

const EXTS: [&str; 7] = ["mp3", "wav", "ogg", "flac", "m4a", "aac", "mp4"];
const MAX_FILES: usize = 60;
const MAX_BYTES: u64 = 40 * 1024 * 1024;

/// Starts a sound (replaced by a fake in tests).
pub type Starter = dyn Fn(Source, &str, f32) -> Playback + Send + Sync;

#[derive(Debug, Clone, PartialEq)]
pub struct Sound {
    pub name: String,
    pub file: String,
}

fn audio_ext(p: &Path) -> bool {
    p.extension().and_then(|e| e.to_str()).is_some_and(|e| EXTS.contains(&e.to_ascii_lowercase().as_str()))
}

/// Audio files directly inside `folder`, by name.
pub fn list_sounds(folder: &str) -> Result<Vec<Sound>> {
    if folder.trim().is_empty() {
        bail!("set the sound folder in the widget options");
    }
    let rd = std::fs::read_dir(folder.trim()).map_err(|_| anyhow!("the sound folder cannot be read"))?;
    let mut out: Vec<Sound> = rd
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()) && audio_ext(&e.path()))
        .filter_map(|e| {
            let file = e.file_name().to_string_lossy().into_owned();
            let name = Path::new(&file).file_stem()?.to_string_lossy().into_owned();
            Some(Sound { name, file })
        })
        .collect();
    out.sort_by_key(|s| s.name.to_lowercase());
    out.truncate(MAX_FILES);
    Ok(out)
}

/// The real path of `file` when it is an audio file inside `folder`.
pub fn resolve_sound(folder: &str, file: &str) -> Result<PathBuf> {
    if file.is_empty() || file.contains(['/', '\\', ':']) || file == ".." || file == "." {
        bail!("not a sound file name");
    }
    let root = std::fs::canonicalize(folder.trim()).map_err(|_| anyhow!("the sound folder cannot be read"))?;
    let path = std::fs::canonicalize(root.join(file)).map_err(|_| anyhow!("that sound does not exist"))?;
    if path.parent() != Some(root.as_path()) {
        bail!("that sound is outside the sound folder");
    }
    if !audio_ext(&path) {
        bail!("that is not an audio file");
    }
    let meta = std::fs::metadata(&path)?;
    if !meta.is_file() || meta.len() > MAX_BYTES {
        bail!("that sound is too large");
    }
    Ok(path)
}

pub struct Board {
    current: Mutex<Option<(String, Playback)>>,
    gap: Throttle,
    start: Box<Starter>,
}

impl Board {
    pub fn new(start: Box<Starter>) -> Board {
        Board { current: Mutex::new(None), gap: Throttle::default(), start }
    }

    fn playing(&self) -> (Option<String>, Option<String>) {
        let g = self.current.lock().unwrap_or_else(|e| e.into_inner());
        match g.as_ref() {
            Some((f, p)) => {
                let st = p.state();
                (p.is_active().then(|| f.clone()), st.error)
            }
            None => (None, None),
        }
    }

    pub fn feed(&self, param: Option<&str>) -> Result<Value> {
        if !SUPPORTED {
            return Ok(unsupported());
        }
        let folder = param.ok_or_else(|| anyhow!("set the sound folder in the widget options"))?;
        let sounds = list_sounds(folder)?;
        let (playing, error) = self.playing();
        Ok(json!({
            "supported": true, "folder": folder,
            "sounds": sounds.iter().map(|s| json!({ "name": s.name, "file": s.file })).collect::<Vec<_>>(),
            "playing": playing, "error": error,
        }))
    }

    pub fn play(&self, w: &Widget, file: &str) -> Result<()> {
        self.gap.check("sound", Duration::from_millis(150))?;
        let path = resolve_sound(opt_str(w, "folder"), file)?;
        let vol = (opt_f64(w, "volume", 80.0).clamp(0.0, 100.0) / 100.0) as f32;
        let p = (self.start)(Source::File(path), opt_str(w, "device"), vol);
        *self.current.lock().unwrap_or_else(|e| e.into_inner()) = Some((file.to_string(), p));
        Ok(())
    }

    pub fn stop(&self) {
        if let Some((_, p)) = self.current.lock().unwrap_or_else(|e| e.into_inner()).take() {
            p.stop();
        }
    }
}

struct Feed(Arc<Board>);
impl Provider for Feed {
    fn name(&self) -> &'static str {
        "soundboard"
    }
    fn interval(&self, _: Option<&str>) -> Duration {
        Duration::from_secs(3)
    }
    fn sample(&self, _: &ProviderCtx, p: Option<&str>) -> Result<Value> {
        self.0.feed(p)
    }
}

struct Actions(Arc<Board>);
impl ActionHandler for Actions {
    fn actions(&self) -> &'static [&'static str] {
        &["sound.play", "sound.stop"]
    }
    fn handle(&self, _: &ProviderCtx, w: &Widget, action: &str, args: &Value) -> Result<Value> {
        require_kind(w, &["soundboard"])?;
        if !SUPPORTED {
            bail!("sound playback is only supported on Windows");
        }
        match action {
            "sound.play" => self.0.play(w, args["file"].as_str().unwrap_or(""))?,
            _ => self.0.stop(),
        }
        Ok(Value::Null)
    }
}

pub fn register(reg: &mut Registry) {
    let b = Arc::new(Board::new(Box::new(|s, dev, vol| Playback::start(s, dev, vol))));
    reg.register_provider(Box::new(Feed(b.clone())));
    reg.register_action_handler(Box::new(Actions(b)));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::providers::deck_media::audio::tests::wav;
    use crate::providers::web_accounts::testutil::widget;

    fn folder() -> tempfile::TempDir {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("Airhorn.wav"), wav(8000, 0.1, 1)).unwrap();
        std::fs::write(d.path().join("boo.MP3"), b"x").unwrap();
        std::fs::write(d.path().join("notes.txt"), b"x").unwrap();
        std::fs::create_dir(d.path().join("sub")).unwrap();
        std::fs::write(d.path().join("sub").join("deep.wav"), wav(8000, 0.1, 1)).unwrap();
        d
    }

    #[test]
    fn lists_only_audio_files_of_the_folder() {
        let d = folder();
        let l = list_sounds(d.path().to_str().unwrap()).unwrap();
        assert_eq!(
            l,
            vec![
                Sound { name: "Airhorn".into(), file: "Airhorn.wav".into() },
                Sound { name: "boo".into(), file: "boo.MP3".into() }
            ]
        );
        assert!(list_sounds("").is_err());
        assert!(list_sounds("Z:/definitely/not/here").is_err());
    }

    #[test]
    fn only_plain_names_inside_the_folder_resolve() {
        let d = folder();
        let f = d.path().to_str().unwrap();
        assert!(resolve_sound(f, "Airhorn.wav").is_ok());
        for bad in [
            "../x.wav",
            "sub/deep.wav",
            "sub\\deep.wav",
            "..",
            "",
            "C:\\Windows\\win.ini",
            "notes.txt",
            "missing.wav",
            "/etc/passwd",
            "Airhorn.wav:stream",
        ] {
            assert!(resolve_sound(f, bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn oversized_files_are_refused() {
        let d = tempfile::tempdir().unwrap();
        let f = std::fs::File::create(d.path().join("big.wav")).unwrap();
        f.set_len(MAX_BYTES + 1).unwrap();
        assert!(resolve_sound(d.path().to_str().unwrap(), "big.wav").unwrap_err().to_string().contains("too large"));
    }

    #[test]
    fn play_uses_volume_device_and_replaces_the_sound() {
        let d = folder();
        let calls = Arc::new(Mutex::new(Vec::<(String, String, f32)>::new()));
        let c2 = calls.clone();
        let b = Board::new(Box::new(move |s, dev, vol| {
            let Source::File(p) = s else { panic!("file expected") };
            c2.lock().unwrap().push((p.file_name().unwrap().to_string_lossy().into(), dev.into(), vol));
            Playback::idle()
        }));
        let w = widget("soundboard", json!({ "folder": d.path().to_str().unwrap(), "device": "Headset", "volume": 50 }));
        b.play(&w, "Airhorn.wav").unwrap();
        assert!(b.play(&w, "boo.MP3").unwrap_err().to_string().contains("too fast"));
        std::thread::sleep(Duration::from_millis(200));
        b.play(&w, "boo.MP3").unwrap();
        std::thread::sleep(Duration::from_millis(200));
        assert!(b.play(&w, "../escape.wav").is_err());
        assert_eq!(
            calls.lock().unwrap().as_slice(),
            [("Airhorn.wav".into(), "Headset".into(), 0.5), ("boo.MP3".into(), "Headset".into(), 0.5)]
        );
        b.stop();
        assert_eq!(b.playing(), (None, None));
    }

    #[test]
    fn actions_check_the_widget_type() {
        let d = folder();
        let b = Arc::new(Board::new(Box::new(|_, _, _| Playback::idle())));
        let a = Actions(b);
        let w = widget("radio", json!({ "folder": d.path().to_str().unwrap() }));
        let ctx = crate::providers::web_accounts::testutil::ctx(d.path(), Arc::new(crate::platform::MemSecretStore::new()));
        assert!(a.handle(&ctx, &w, "sound.play", &json!({ "file": "Airhorn.wav" })).is_err());
    }
}
