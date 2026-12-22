//! `GET /api/voice`: the connection is upgraded and then carries sound both ways
//! (`docs/PROTOCOL.md`, "Phone audio").

use std::sync::Arc;
use std::time::Duration;

use axum::extract::{Request, State};
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use hyper_util::rt::TokioIo;
use rustbox_protocol::voice::{encode_frame, kind, FrameDecoder, VOICE_UPGRADE};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::sync::mpsc;

use super::hub::Hub;
use super::routes::{ApiError, Kind};
use crate::voice::Call;

/// The phone pings every second; silence for this long means it is gone.
const DEAD_AFTER: Duration = Duration::from_secs(6);
/// Frames waiting for a slow network before new sound is dropped (10 ms each).
const QUEUE: usize = 16;

pub(super) async fn open(
    State(hub): State<Arc<Hub>>,
    listener: Kind,
    mut req: Request,
) -> Response {
    let wants = req
        .headers()
        .get(header::UPGRADE)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.eq_ignore_ascii_case(VOICE_UPGRADE));
    if !wants {
        return ApiError::new(
            StatusCode::UPGRADE_REQUIRED,
            "this route needs Upgrade: rustbox-voice",
        )
        .into_response();
    }
    let upgrade = hyper::upgrade::on(&mut req);
    let recordings = hub.store.dir().join("recordings");
    tokio::spawn(async move {
        let Ok(io) = upgrade.await else { return };
        let gone = async {
            // the listener's own shutdown does not reach upgraded connections
            loop {
                tokio::time::sleep(Duration::from_secs(1)).await;
                if listener == Kind::Lan && !hub.lan_effective() {
                    return;
                }
            }
        };
        tokio::select! {
            _ = hub.cancel.cancelled() => {}
            _ = gone => {}
            _ = run(TokioIo::new(io), Call::new(recordings)) => {}
        }
    });
    let mut r = StatusCode::SWITCHING_PROTOCOLS.into_response();
    r.headers_mut()
        .insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
    r.headers_mut()
        .insert(header::UPGRADE, HeaderValue::from_static(VOICE_UPGRADE));
    r
}

/// Serve one call until the phone disconnects. Dropping `call` stops every audio thread.
pub(crate) async fn run<S: AsyncRead + AsyncWrite + Send>(io: S, mut call: Call) {
    let (mut rd, mut wr) = tokio::io::split(io);
    let (tx, mut rx) = mpsc::channel::<Vec<u8>>(QUEUE);
    let reader = async {
        let mut dec = FrameDecoder::default();
        let mut buf = vec![0u8; 16 * 1024];
        loop {
            let n = match tokio::time::timeout(DEAD_AFTER, rd.read(&mut buf)).await {
                Ok(Ok(n)) if n > 0 => n,
                _ => return,
            };
            for (k, payload) in dec.push(&buf[..n]) {
                match k {
                    kind::AUDIO => call.mic(&payload),
                    kind::PING => {
                        let _ = tx.send(encode_frame(kind::PONG, &payload)).await;
                        let _ = tx
                            .send(encode_frame(
                                kind::STATUS,
                                call.status().to_string().as_bytes(),
                            ))
                            .await;
                    }
                    kind::FLAGS => {
                        if let Some(f) = payload.first() {
                            // opening devices blocks for a moment
                            tokio::task::block_in_place(|| call.set_flags(*f, &tx));
                        }
                    }
                    _ => {}
                }
            }
        }
    };
    let writer = async {
        while let Some(frame) = rx.recv().await {
            if wr.write_all(&frame).await.is_err() || wr.flush().await.is_err() {
                return;
            }
        }
    };
    tokio::select! {
        _ = reader => {}
        _ = writer => {}
    }
}
