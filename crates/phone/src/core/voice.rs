//! Voice link of the panel: what the user switched on, the two sound queues and the network side.
//! The Android audio threads (`android/java/Voice.java`) call [`Voice::mic_block`] and
//! [`Voice::speaker_block`]; the connection manager runs [`run_call`].

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU8, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use rustbox_protocol::voice::{
    decode_audio, encode_audio, encode_frame, flag, kind, peak, FrameDecoder, JitterBuf,
    VOICE_PATH, VOICE_UPGRADE,
};
use rustbox_protocol::KEY_HEADER;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::{mpsc, Notify};
use tokio::time::Instant;

use crate::core::http::{parse_head, HttpError};

/// Microphone blocks waiting for a slow network before new sound is dropped (10 ms each).
const QUEUE: usize = 16;
const DEAD_AFTER: Duration = Duration::from_secs(6);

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

    pub async fn changed(&self) {
        // the timeout covers a change between the caller's check and this wait
        let _ = tokio::time::timeout(Duration::from_millis(500), self.changed.notified()).await;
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

    /// Speaker thread: the next block to play.
    pub fn speaker_block(&self, out: &mut [i16]) {
        lock(&self.speaker).pull(out);
        self.speaker_level
            .store(peak(out).to_bits(), Ordering::Relaxed);
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

/// Upgrade `io` to a voice call and carry it until the user switches everything off (`Ok`) or
/// the connection breaks.
pub async fn run_call<S>(v: &Voice, mut io: S, host: &str, key: &str) -> Result<(), HttpError>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let head = format!(
        "GET {VOICE_PATH} HTTP/1.1\r\nHost: {host}\r\nConnection: Upgrade\r\nUpgrade: {VOICE_UPGRADE}\r\n{KEY_HEADER}: {key}\r\n\r\n"
    );
    io.write_all(head.as_bytes()).await?;
    io.flush().await?;
    let status = tokio::time::timeout(DEAD_AFTER, read_status(&mut io))
        .await
        .map_err(|_| HttpError::Timeout)??;
    match status {
        101 => {}
        404 => return Err(HttpError::Protocol("update the RustBox agent on the PC")),
        code => return Err(HttpError::Status(code, String::new())),
    }
    let (tx, mut mic) = mpsc::channel(QUEUE);
    *lock(&v.mic) = Some(tx);
    lock(&v.speaker).clear();
    v.set_error(String::new());
    v.connected.store(true, Ordering::Relaxed);

    let (mut rd, mut wr) = tokio::io::split(io);
    let started = Instant::now();
    let reader = async {
        let mut dec = FrameDecoder::default();
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            let n = tokio::time::timeout(DEAD_AFTER, rd.read(&mut buf))
                .await
                .map_err(|_| HttpError::Timeout)??;
            if n == 0 {
                return Err(HttpError::Protocol("the PC closed the call"));
            }
            for (k, p) in dec.push(&buf[..n]) {
                match k {
                    kind::AUDIO if v.has(flag::SPEAKER) => lock(&v.speaker).push(&decode_audio(&p)),
                    kind::PONG => {
                        if let Ok(b) = <[u8; 8]>::try_from(p.as_slice()) {
                            let sent = u64::from_le_bytes(b);
                            let rtt = (started.elapsed().as_micros() as u64).saturating_sub(sent);
                            v.rtt_us
                                .store(rtt.min(10_000_000) as u32, Ordering::Relaxed);
                        }
                    }
                    kind::STATUS => {
                        let s: serde_json::Value = serde_json::from_slice(&p).unwrap_or_default();
                        *lock(&v.remote) = Remote {
                            cable: s["cable"] == true,
                            recording: s["recording"].as_str().map(str::to_string),
                            error: s["error"].as_str().map(str::to_string),
                        };
                    }
                    _ => {}
                }
            }
        }
    };
    let writer = async {
        let mut sent_flags = None;
        let mut ping = tokio::time::interval(Duration::from_secs(1));
        loop {
            let flags = v.flags();
            if sent_flags != Some(flags) {
                sent_flags = Some(flags);
                wr.write_all(&encode_frame(kind::FLAGS, &[flags])).await?;
                wr.flush().await?;
                if !v.wanted() {
                    return Ok(());
                }
            }
            let frame = tokio::select! {
                Some(f) = mic.recv() => f,
                _ = ping.tick() => {
                    encode_frame(kind::PING, &(started.elapsed().as_micros() as u64).to_le_bytes())
                }
                _ = v.changed() => continue,
            };
            wr.write_all(&frame).await?;
            wr.flush().await?;
        }
    };
    tokio::select! {
        r = reader => r,
        r = writer => r,
    }
}

/// Status code of the response head, reading nothing beyond it.
async fn read_status<S: AsyncRead + Unpin>(io: &mut S) -> Result<u16, HttpError> {
    let mut head = Vec::new();
    while !head.ends_with(b"\r\n\r\n") {
        if head.len() > 8 * 1024 {
            return Err(HttpError::Protocol("head too long"));
        }
        head.push(io.read_u8().await?);
    }
    head.truncate(head.len() - 4);
    Ok(parse_head(&String::from_utf8_lossy(&head))?.status)
}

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

    #[tokio::test]
    async fn call_carries_both_directions() {
        let v = Voice::default();
        v.set_flags(flag::MIC | flag::SPEAKER);
        let (a, mut b) = tokio::io::duplex(64 * 1024);
        let server = async {
            let mut head = Vec::new();
            while !head.ends_with(b"\r\n\r\n") {
                head.push(b.read_u8().await.unwrap());
            }
            assert!(String::from_utf8(head)
                .unwrap()
                .contains("Upgrade: rustbox-voice"));
            b.write_all(b"HTTP/1.1 101 Switching Protocols\r\n\r\n")
                .await
                .unwrap();
            for _ in 0..8 {
                b.write_all(&encode_audio(&[1000; 480])).await.unwrap();
            }
            let mut d = FrameDecoder::default();
            let mut seen = Vec::new();
            let mut buf = [0u8; 4096];
            while !seen.contains(&kind::AUDIO) {
                let n = b.read(&mut buf).await.unwrap();
                seen.extend(d.push(&buf[..n]).into_iter().map(|f| f.0));
                v.mic_block(&[5; 480]);
            }
            assert!(seen.contains(&kind::FLAGS));
            let mut out = [0i16; 480];
            v.speaker_block(&mut out);
            assert_eq!(out[0], 1000);
            v.set_flags(0);
        };
        let (r, ()) = tokio::join!(run_call(&v, a, "h", "k"), server);
        r.unwrap();
    }

    #[tokio::test]
    async fn old_agent_is_explained() {
        let v = Voice::default();
        v.set_flags(flag::SPEAKER);
        let (a, mut b) = tokio::io::duplex(4096);
        b.write_all(b"HTTP/1.1 404 Not Found\r\n\r\n")
            .await
            .unwrap();
        let e = run_call(&v, a, "h", "k").await.unwrap_err();
        assert!(e.to_string().contains("update the RustBox agent"));
    }
}
