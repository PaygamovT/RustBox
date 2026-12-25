//! Voice link of the panel: what the user switched on, the two sound queues and the network side.
//! The Android audio threads (`android/java/Voice.java`) call [`Voice::mic_block`] and
//! [`Voice::speaker_block`]; the connection manager runs `call::run_call`.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};

use rustbox_protocol::voice::{encode_audio, flag, peak, JitterBuf};
use tokio::sync::{mpsc, Notify};

use crate::core::chime::{Player, Tune};

/// What the agent reports about its side.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Remote {
    /// VB-CABLE is installed: other programs can use the phone as a microphone.
    pub cable: bool,
    /// File being recorded.
    pub recording: Option<String>,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct Voice {
    flags: AtomicU8,
    changed: Notify,
    connected: AtomicBool,
    speaker: Mutex<JitterBuf>,
    mic: Mutex<Option<mpsc::Sender<Vec<u8>>>>,
    /// Peaks as `f32` bits.
    mic_level: AtomicU32,
    speaker_level: AtomicU32,
    rtt_us: AtomicU32,
    output_ms: AtomicU32,
    remote: Mutex<Remote>,
    error: Mutex<String>,
    /// Sounds of the panel itself.
    chime: Mutex<Player>,
}

/// The one voice link of this process (JNI callbacks have no other way to reach it).
pub fn voice() -> &'static Voice {
    static V: OnceLock<Voice> = OnceLock::new();
    V.get_or_init(Voice::default)
}

impl Voice {
    pub fn flags(&self) -> u8 {
        self.flags.load(Ordering::Relaxed)
    }

    pub fn has(&self, bit: u8) -> bool {
        self.flags() & bit != 0
    }

    pub fn set_flags(&self, f: u8) {
        if self.flags.swap(f, Ordering::Relaxed) != f {
            self.set_error(String::new());
            if f & flag::MIC == 0 {
                self.mic_level.store(0, Ordering::Relaxed);
            }
            if f & flag::SPEAKER == 0 {
                lock(&self.speaker).clear();
                self.speaker_level.store(0, Ordering::Relaxed);
            }
            self.changed.notify_waiters();
        }
    }

    /// Flip one switch; switches that only make sense with the microphone or the speaker go off
    /// together with it.
    pub fn toggle(&self, bit: u8) {
        let mut f = self.flags() ^ bit;
        if f & flag::MIC == 0 {
            f &= !(flag::MONITOR | flag::RECORD);
        }
        if f & flag::SPEAKER == 0 {
            f &= !flag::QUIET_PC;
        }
        self.set_flags(f);
    }

    /// A call is needed at all.
    pub fn wanted(&self) -> bool {
        self.flags() & (flag::MIC | flag::SPEAKER) != 0
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub async fn changed(&self) {
        // the timeout covers a change between the caller's check and this wait
        let _ = tokio::time::timeout(
            std::time::Duration::from_millis(500),
            self.changed.notified(),
        )
        .await;
    }

    pub fn is_connected(&self) -> bool {
        self.connected.load(Ordering::Relaxed)
    }

    pub fn disconnected(&self) {
        self.connected.store(false, Ordering::Relaxed);
        *lock(&self.mic) = None;
        lock(&self.speaker).clear();
        self.speaker_level.store(0, Ordering::Relaxed);
        *lock(&self.remote) = Remote::default();
    }

    pub fn set_error(&self, e: String) {
        *lock(&self.error) = e;
    }

    pub fn error(&self) -> String {
        lock(&self.error).clone()
    }

    pub fn remote(&self) -> Remote {
        lock(&self.remote).clone()
    }

    pub fn mic_level(&self) -> f32 {
        f32::from_bits(self.mic_level.load(Ordering::Relaxed))
    }

    pub fn speaker_level(&self) -> f32 {
        f32::from_bits(self.speaker_level.load(Ordering::Relaxed))
    }

    pub fn set_output_ms(&self, ms: u32) {
        self.output_ms.store(ms, Ordering::Relaxed);
    }

    /// Estimated delay from the PC to the phone's speaker: half a round trip, the reserve and
    /// Android's output buffer. Device latency beyond that is not visible to us.
    pub fn delay_ms(&self) -> u32 {
        self.rtt_us.load(Ordering::Relaxed) / 2000
            + lock(&self.speaker).buffered_ms() as u32
            + self.output_ms.load(Ordering::Relaxed)
    }

    /// Microphone thread: one recorded block.
    pub fn mic_block(&self, samples: &[i16]) {
        if !self.has(flag::MIC) {
            return;
        }
        self.mic_level
            .store(peak(samples).to_bits(), Ordering::Relaxed);
        if let Some(tx) = &*lock(&self.mic) {
            let _ = tx.try_send(encode_audio(samples));
        }
    }

    /// Play a sound of the panel. It is heard while the speaker thread runs (`App::ring`).
    pub fn chime(&self, tune: Tune, volume: f32) {
        lock(&self.chime).start(tune, volume);
    }

    /// Speaker thread: the next block to play.
    pub fn speaker_block(&self, out: &mut [i16]) {
        lock(&self.speaker).pull(out);
        lock(&self.chime).mix(out);
        self.speaker_level
            .store(peak(out).to_bits(), Ordering::Relaxed);
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

#[cfg(not(target_arch = "wasm32"))]
#[path = "voice_call.rs"]
mod call;
#[cfg(not(target_arch = "wasm32"))]
pub use call::run_call;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dependent_switches_go_off() {
        let v = Voice::default();
        v.toggle(flag::MIC);
        v.toggle(flag::RECORD);
        v.toggle(flag::SPEAKER);
        v.toggle(flag::QUIET_PC);
        assert!(v.wanted() && v.has(flag::RECORD) && v.has(flag::QUIET_PC));
        v.toggle(flag::MIC);
        assert_eq!(v.flags(), flag::SPEAKER | flag::QUIET_PC);
        v.toggle(flag::SPEAKER);
        assert_eq!(v.flags(), 0);
    }

    #[test]
    fn muted_microphone_sends_nothing() {
        let v = Voice::default();
        let (tx, mut rx) = mpsc::channel(4);
        *lock(&v.mic) = Some(tx);
        v.mic_block(&[500; 480]);
        assert!(rx.try_recv().is_err());
        assert_eq!(v.mic_level(), 0.0);
        v.toggle(flag::MIC);
        v.mic_block(&[500; 480]);
        assert!(rx.try_recv().is_ok());
    }
}
