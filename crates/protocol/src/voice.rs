//! Voice link (`docs/PROTOCOL.md`, "Phone audio"): framing of the upgraded `GET /api/voice` connection
//! and the jitter buffer both ends play from. Audio is 48 kHz mono signed 16-bit little endian.

use std::collections::VecDeque;

pub const VOICE_PATH: &str = "/api/voice";
/// Value of the `Upgrade` header.
pub const VOICE_UPGRADE: &str = "rustbox-voice";
pub const VOICE_RATE: u32 = 48_000;
/// Samples in one 10 ms block.
pub const VOICE_BLOCK: usize = 480;

/// Frame kinds: `kind: u8, len: u16 LE, payload`.
pub mod kind {
    /// PCM samples.
    pub const AUDIO: u8 = 1;
    /// Any payload; the other end sends it back as `PONG`.
    pub const PING: u8 = 2;
    pub const PONG: u8 = 3;
    /// Phone to agent, one byte: what the call does now (see [`super::flag`]).
    pub const FLAGS: u8 = 4;
    /// Agent to phone: JSON `{cable, recording, error}`.
    pub const STATUS: u8 = 5;
}

/// Bits of the `FLAGS` frame.
pub mod flag {
    /// The phone plays the PC's sound.
    pub const SPEAKER: u8 = 1;
    /// The phone sends its microphone.
    pub const MIC: u8 = 2;
    /// Play the phone's microphone on the PC's default output.
    pub const MONITOR: u8 = 4;
    /// Save the phone's microphone to a WAV file on the PC.
    pub const RECORD: u8 = 8;
    /// Mute the PC's own output while the phone plays it.
    pub const QUIET_PC: u8 = 16;
}

/// One frame ready to be written.
pub fn encode_frame(kind: u8, payload: &[u8]) -> Vec<u8> {
    let len = payload.len().min(u16::MAX as usize);
    let mut v = Vec::with_capacity(3 + len);
    v.push(kind);
    v.extend_from_slice(&(len as u16).to_le_bytes());
    v.extend_from_slice(&payload[..len]);
    v
}

/// PCM samples as an `AUDIO` frame.
pub fn encode_audio(samples: &[i16]) -> Vec<u8> {
    let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
    encode_frame(kind::AUDIO, &bytes)
}

pub fn decode_audio(payload: &[u8]) -> Vec<i16> {
    payload
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect()
}

/// Incremental frame decoder.
#[derive(Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
}

impl FrameDecoder {
    pub fn push(&mut self, bytes: &[u8]) -> Vec<(u8, Vec<u8>)> {
        self.buf.extend_from_slice(bytes);
        let mut out = Vec::new();
        let mut at = 0;
        while self.buf.len() - at >= 3 {
            let len = u16::from_le_bytes([self.buf[at + 1], self.buf[at + 2]]) as usize;
            if self.buf.len() - at < 3 + len {
                break;
            }
            out.push((self.buf[at], self.buf[at + 3..at + 3 + len].to_vec()));
            at += 3 + len;
        }
        self.buf.drain(..at);
        out
    }
}

/// Peak of a block, `0..=1`.
pub fn peak(samples: &[i16]) -> f32 {
    samples
        .iter()
        .map(|s| s.unsigned_abs())
        .max()
        .map_or(0.0, |p| f32::from(p) / 32768.0)
}

const MS: usize = VOICE_RATE as usize / 1000;
const TARGET_MIN: usize = 50 * MS;
const TARGET_MAX: usize = 180 * MS;
/// More than this above the target is thrown away, so delay never piles up.
const SLACK: usize = 80 * MS;
/// Clean playback for this long lowers the target by one step.
const CALM: usize = 10_000 * MS;
const STEP: usize = 20 * MS;

/// Playback queue that starts after a short prefill, grows its reserve after a dropout and drops
/// the oldest sound when the network delivers a backlog in one go.
pub struct JitterBuf {
    q: VecDeque<i16>,
    target: usize,
    playing: bool,
    calm: usize,
}

impl Default for JitterBuf {
    fn default() -> Self {
        JitterBuf {
            q: VecDeque::new(),
            target: TARGET_MIN,
            playing: false,
            calm: 0,
        }
    }
}

impl JitterBuf {
    pub fn push(&mut self, samples: &[i16]) {
        self.q.extend(samples);
        if self.q.len() > self.target + SLACK {
            let extra = self.q.len() - self.target;
            self.q.drain(..extra);
        }
    }

    /// Fill `out`; what is missing becomes silence.
    pub fn pull(&mut self, out: &mut [i16]) {
        if !self.playing && self.q.len() < self.target.max(out.len()) {
            out.fill(0);
            return;
        }
        self.playing = true;
        let n = out.len().min(self.q.len());
        for (o, s) in out.iter_mut().zip(self.q.drain(..n)) {
            *o = s;
        }
        if n < out.len() {
            out[n..].fill(0);
            self.playing = false;
            self.calm = 0;
            self.target = (self.target + STEP).min(TARGET_MAX);
            return;
        }
        self.calm += n;
        if self.calm >= CALM {
            self.calm = 0;
            self.target = self.target.saturating_sub(STEP).max(TARGET_MIN);
        }
    }

    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// Sound waiting to be played, in milliseconds.
    pub fn buffered_ms(&self) -> usize {
        self.q.len() / MS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frames_survive_any_split() {
        let mut wire = encode_audio(&[1, -2, 300]);
        wire.extend(encode_frame(kind::PING, b"12345678"));
        wire.extend(encode_frame(kind::FLAGS, &[]));
        for cut in 1..wire.len() {
            let mut d = FrameDecoder::default();
            let mut got = d.push(&wire[..cut]);
            got.extend(d.push(&wire[cut..]));
            assert_eq!(got.len(), 3, "cut {cut}");
            assert_eq!(decode_audio(&got[0].1), [1, -2, 300]);
            assert_eq!(got[1], (kind::PING, b"12345678".to_vec()));
            assert_eq!(got[2], (kind::FLAGS, vec![]));
        }
    }

    #[test]
    fn prefill_then_play() {
        let mut j = JitterBuf::default();
        let mut out = [9i16; VOICE_BLOCK];
        j.push(&[7; VOICE_BLOCK]);
        j.pull(&mut out);
        assert_eq!(out[0], 0, "waits for the reserve");
        j.push(&[7; TARGET_MIN]);
        j.pull(&mut out);
        assert_eq!(out[0], 7);
    }

    #[test]
    fn dropout_raises_the_reserve_and_backlog_is_cut() {
        let mut j = JitterBuf::default();
        let mut out = vec![0i16; TARGET_MIN - 1];
        j.push(&vec![1; TARGET_MIN]);
        j.pull(&mut out);
        j.pull(&mut out);
        assert_eq!((out[0], out[1]), (1, 0), "one sample was left");
        assert_eq!(j.target, TARGET_MIN + STEP);
        j.push(&vec![1; VOICE_RATE as usize]);
        assert_eq!(
            j.q.len(),
            j.target,
            "a one second burst does not become delay"
        );
    }

    #[test]
    fn peaks() {
        assert_eq!(peak(&[]), 0.0);
        assert_eq!(peak(&[0, i16::MIN]), 1.0);
    }
}
