//! The PC's side of a phone call: capture of what the PC plays, playback of the phone's
//! microphone (virtual cable and / or speakers) and the WAV recorder.

mod wav;
#[cfg(windows)]
mod win;

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rustbox_protocol::voice::{decode_audio, flag, JitterBuf};
use serde_json::{json, Value};
use tokio::sync::mpsc;

/// Where the phone's microphone is played.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    /// The PC's default output.
    Speakers,
    /// "CABLE Input" of VB-CABLE: other programs see its other end as a microphone.
    Cable,
}

type Errors = Arc<Mutex<Option<String>>>;

/// A running audio thread; dropping it asks the thread to stop.
struct Worker(Arc<AtomicBool>);

impl Worker {
    fn spawn(
        name: &str,
        errors: &Errors,
        body: impl FnOnce(&AtomicBool) -> anyhow::Result<()> + Send + 'static,
    ) -> Worker {
        let stop = Arc::new(AtomicBool::new(false));
        let (s, e) = (stop.clone(), errors.clone());
        let spawned = std::thread::Builder::new()
            .name(name.into())
            .spawn(move || {
                if let Err(err) = body(&s) {
                    *e.lock().unwrap_or_else(|p| p.into_inner()) = Some(err.to_string());
                }
            });
        if let Err(err) = spawned {
            *errors.lock().unwrap_or_else(|p| p.into_inner()) = Some(err.to_string());
        }
        Worker(stop)
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Plays the microphone into one device.
struct Output {
    buf: Arc<Mutex<JitterBuf>>,
    _worker: Worker,
}

/// Mutes the PC's output and restores it when dropped.
struct Quiet(bool);

impl Quiet {
    fn new() -> Quiet {
        let was_muted = crate::providers::media_input::audio::volume().map_or(true, |v| v.muted);
        Quiet(!was_muted && crate::providers::media_input::audio::set_mute(true).is_ok())
    }
}

impl Drop for Quiet {
    fn drop(&mut self) {
        if self.0 {
            let _ = crate::providers::media_input::audio::set_mute(false);
        }
    }
}

pub struct Call {
    recordings: PathBuf,
    errors: Errors,
    capture: Option<Worker>,
    speakers: Option<Output>,
    cable: Option<Output>,
    quiet: Option<Quiet>,
    wav: Option<wav::Writer>,
    has_cable: bool,
}

impl Call {
    pub fn new(recordings: PathBuf) -> Call {
        Call {
            recordings,
            errors: Errors::default(),
            capture: None,
            speakers: None,
            cable: None,
            quiet: None,
            wav: None,
            has_cable: false,
        }
    }

    fn output(&self, target: Target) -> Output {
        let buf = Arc::new(Mutex::new(JitterBuf::default()));
        let b = buf.clone();
        let worker = Worker::spawn("rustbox-voice-out", &self.errors, move |stop| {
            play(target, &b, stop)
        });
        Output {
            buf,
            _worker: worker,
        }
    }

    /// Start and stop the parts the phone asks for. `tx` receives the captured sound.
    pub fn set_flags(&mut self, f: u8, tx: &mpsc::Sender<Vec<u8>>) {
        let on = |bit: u8| f & bit != 0;
        *self.errors.lock().unwrap_or_else(|p| p.into_inner()) = None;
        match (on(flag::SPEAKER), self.capture.is_some()) {
            (true, false) => {
                let tx = tx.clone();
                self.capture = Some(Worker::spawn(
                    "rustbox-voice-in",
                    &self.errors,
                    move |stop| capture(&tx, stop),
                ));
            }
            (false, true) => self.capture = None,
            _ => {}
        }
        let quiet = on(flag::SPEAKER) && on(flag::QUIET_PC);
        if quiet != self.quiet.is_some() {
            self.quiet = quiet.then(Quiet::new);
        }
        let mic = on(flag::MIC);
        if mic {
            self.has_cable = has_cable();
        }
        let speakers = mic && on(flag::MONITOR);
        if speakers != self.speakers.is_some() {
            self.speakers = speakers.then(|| self.output(Target::Speakers));
        }
        let cable = mic && self.has_cable;
        if cable != self.cable.is_some() {
            self.cable = cable.then(|| self.output(Target::Cable));
        }
        let record = mic && on(flag::RECORD);
        if record != self.wav.is_some() {
            self.wav = None;
            if record {
                match wav::Writer::create(&self.recordings) {
                    Ok(w) => self.wav = Some(w),
                    Err(e) => {
                        *self.errors.lock().unwrap_or_else(|p| p.into_inner()) =
                            Some(format!("cannot record: {e}"))
                    }
                }
            }
        }
    }

    /// Sound from the phone's microphone.
    pub fn mic(&mut self, payload: &[u8]) {
        let samples = decode_audio(payload);
        for out in [&self.speakers, &self.cable].into_iter().flatten() {
            out.buf
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .push(&samples);
        }
        if let Some(w) = &mut self.wav {
            if let Err(e) = w.write(&samples) {
                *self.errors.lock().unwrap_or_else(|p| p.into_inner()) =
                    Some(format!("cannot record: {e}"));
                self.wav = None;
            }
        }
    }

    pub fn status(&self) -> Value {
        json!({
            "cable": self.has_cable,
            "recording": self.wav.as_ref().map(|w| w.name()),
            "error": *self.errors.lock().unwrap_or_else(|p| p.into_inner()),
        })
    }
}

#[cfg(windows)]
use win::{capture, has_cable, play};

#[cfg(not(windows))]
fn capture(_: &mpsc::Sender<Vec<u8>>, _: &AtomicBool) -> anyhow::Result<()> {
    anyhow::bail!("phone audio needs the agent on Windows")
}
#[cfg(not(windows))]
fn play(_: Target, _: &Mutex<JitterBuf>, _: &AtomicBool) -> anyhow::Result<()> {
    anyhow::bail!("phone audio needs the agent on Windows")
}
#[cfg(not(windows))]
fn has_cable() -> bool {
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustbox_protocol::voice::{encode_audio, VOICE_BLOCK};

    #[test]
    fn records_only_while_asked() {
        let dir = tempfile::tempdir().unwrap();
        let (tx, _rx) = mpsc::channel(4);
        let mut c = Call::new(dir.path().join("rec"));
        let pcm = encode_audio(&[100; VOICE_BLOCK])[3..].to_vec();
        c.mic(&pcm);
        assert!(!dir.path().join("rec").exists());
        c.set_flags(flag::RECORD, &tx);
        assert!(
            c.status()["recording"].is_null(),
            "no microphone, no recording"
        );
        c.set_flags(flag::MIC | flag::RECORD, &tx);
        c.mic(&pcm);
        let name = c.status()["recording"].as_str().unwrap().to_string();
        c.set_flags(0, &tx);
        assert_eq!(
            std::fs::metadata(dir.path().join("rec").join(name))
                .unwrap()
                .len(),
            44 + 2 * VOICE_BLOCK as u64
        );
    }
}
