//! The network side of the phone's sound: one upgraded connection that carries both directions.

use std::sync::atomic::Ordering;
use std::time::Duration;

use rustbox_protocol::voice::{
    decode_audio, encode_frame, flag, kind, FrameDecoder, VOICE_PATH, VOICE_UPGRADE,
};
use rustbox_protocol::KEY_HEADER;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::{lock, Remote, Voice};
use crate::core::http::{parse_head, HttpError};

/// Microphone blocks waiting for a slow network before new sound is dropped (10 ms each).
const QUEUE: usize = 16;
const DEAD_AFTER: Duration = Duration::from_secs(6);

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
    use rustbox_protocol::voice::encode_audio;

    use super::*;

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
