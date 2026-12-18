//! Audio playback for the soundboard and the radio: pure-Rust decoding (symphonia: MP3, AAC/ADTS, MP4,
//! FLAC, Ogg Vorbis, WAV) into 48 kHz stereo f32, and a WASAPI shared-mode output on Windows (the
//! device is picked by a part of its name). Other systems decode but cannot play (`unsupported`).

use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::DecoderOptions;
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::{MediaSource, MediaSourceStream};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::providers::web_accounts::net::{check_host, Target};

/// Output rate of the device stream.
pub const OUT_RATE: u32 = 48_000;
/// The decoder waits while this many frames are already queued (about 1.5 s).
const MAX_QUEUED_FRAMES: usize = OUT_RATE as usize * 3 / 2;
/// A file clip may not decode to more than this many seconds of audio.
pub const MAX_FILE_SECS: u64 = 15 * 60;

// ------------------------------------------------------------------ decoding

/// Linear resampler from any rate to [`OUT_RATE`] (stereo frames in, stereo frames out).
pub struct Resampler {
    step: f64,
    pos: f64,
    prev: [f32; 2],
    have_prev: bool,
}

impl Resampler {
    pub fn new(rate: u32) -> Resampler {
        Resampler { step: f64::from(rate.max(1)) / f64::from(OUT_RATE), pos: 0.0, prev: [0.0; 2], have_prev: false }
    }

    /// Feed interleaved stereo `input`; interleaved stereo output is appended to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) {
        for f in input.chunks_exact(2) {
            let cur = [f[0], f[1]];
            if !self.have_prev {
                self.prev = cur;
                self.have_prev = true;
                continue;
            }
            // `pos` is the position of the next output frame between `prev` (0) and `cur` (1)
            while self.pos < 1.0 {
                let t = self.pos as f32;
                out.push(self.prev[0] + (cur[0] - self.prev[0]) * t);
                out.push(self.prev[1] + (cur[1] - self.prev[1]) * t);
                self.pos += self.step;
            }
            self.pos -= 1.0;
            self.prev = cur;
        }
    }
}

/// Reader over a non-seekable network stream.
struct StreamSource<R: Read + Send>(Mutex<R>);

impl<R: Read + Send> Read for StreamSource<R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.get_mut().unwrap_or_else(|e| e.into_inner()).read(buf)
    }
}

impl<R: Read + Send> Seek for StreamSource<R> {
    fn seek(&mut self, _: SeekFrom) -> std::io::Result<u64> {
        Err(std::io::Error::other("a stream cannot seek"))
    }
}

impl<R: Read + Send> MediaSource for StreamSource<R> {
    fn is_seekable(&self) -> bool {
        false
    }
    fn byte_len(&self) -> Option<u64> {
        None
    }
}

/// Decode `src` and hand interleaved **stereo** f32 chunks and their sample rate to `out` until the
/// source ends, `out` returns `false`, or an unrecoverable error happens.
pub fn decode_stream(
    src: Box<dyn MediaSource>,
    ext: Option<&str>,
    out: &mut dyn FnMut(&[f32], u32) -> bool,
) -> Result<()> {
    let mss = MediaSourceStream::new(src, Default::default());
    let mut hint = Hint::new();
    if let Some(e) = ext {
        hint.with_extension(e);
    }
    let probed = symphonia::default::get_probe()
        .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
        .map_err(|_| anyhow!("this audio format is not supported"))?;
    let mut format = probed.format;
    let track = format.default_track().ok_or_else(|| anyhow!("no audio track"))?;
    let id = track.id;
    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|_| anyhow!("this audio codec is not supported"))?;
    let mut stereo: Vec<f32> = Vec::new();
    let mut bad_packets = 0;
    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymError::IoError(e)) if e.kind() == std::io::ErrorKind::UnexpectedEof => return Ok(()),
            Err(SymError::ResetRequired) => return Ok(()),
            Err(e) => return Err(anyhow!("cannot read the audio: {e}")),
        };
        if packet.track_id() != id {
            continue;
        }
        let buf = match decoder.decode(&packet) {
            Ok(b) => b,
            Err(SymError::DecodeError(_)) => {
                bad_packets += 1;
                if bad_packets > 50 {
                    bail!("the audio is damaged");
                }
                continue;
            }
            Err(e) => return Err(anyhow!("cannot decode the audio: {e}")),
        };
        let spec = *buf.spec();
        let ch = spec.channels.count().max(1);
        let mut sb = SampleBuffer::<f32>::new(buf.capacity() as u64, spec);
        sb.copy_interleaved_ref(buf);
        stereo.clear();
        for f in sb.samples().chunks_exact(ch) {
            let (l, r) = if ch == 1 { (f[0], f[0]) } else { (f[0], f[1]) };
            stereo.push(l);
            stereo.push(r);
        }
        if !out(&stereo, spec.rate) {
            return Ok(());
        }
    }
}

// ------------------------------------------------------------------ queue between decoder and device

/// Frames waiting for the device, with back pressure for the decoder.
#[derive(Default)]
pub struct Ring {
    q: Mutex<VecDeque<f32>>,
    cv: Condvar,
    /// The decoder is done (the device drains what is left, then stops).
    pub finished: AtomicBool,
    pub stop: AtomicBool,
}

impl Ring {
    /// Queue stereo samples; blocks while the device is far behind. `false` = stopped.
    pub fn push(&self, samples: &[f32]) -> bool {
        let mut q = self.q.lock().unwrap_or_else(|e| e.into_inner());
        while q.len() / 2 > MAX_QUEUED_FRAMES {
            if self.stop.load(Ordering::SeqCst) {
                return false;
            }
            q = self.cv.wait_timeout(q, Duration::from_millis(50)).unwrap_or_else(|e| e.into_inner()).0;
        }
        if self.stop.load(Ordering::SeqCst) {
            return false;
        }
        q.extend(samples.iter().copied());
        true
    }

    /// Take up to `n` samples (the device callback).
    pub fn pop_into(&self, out: &mut [f32]) -> usize {
        let mut q = self.q.lock().unwrap_or_else(|e| e.into_inner());
        let n = out.len().min(q.len());
        for (o, s) in out.iter_mut().zip(q.drain(..n)) {
            *o = s;
        }
        self.cv.notify_all();
        n
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.q.lock().unwrap_or_else(|e| e.into_inner()).len()
    }

    pub fn request_stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
        self.q.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.cv.notify_all();
    }
}

// ------------------------------------------------------------------ sources

/// Where the sound comes from.
pub enum Source {
    File(PathBuf),
    Url(String),
}

/// Open a stream URL: http(s) only, every hop passes the address guard, at most 4 redirects.
fn open_url(url: &str) -> Result<Box<dyn MediaSource>> {
    #[allow(deprecated)]
    let tls = ureq::tls::TlsConfig::builder()
        .provider(ureq::tls::TlsProvider::Rustls)
        .unversioned_rustls_crypto_provider(Arc::new(rustls::crypto::ring::default_provider()))
        .build();
    let agent = ureq::Agent::config_builder()
        .timeout_global(None)
        .timeout_connect(Some(Duration::from_secs(6)))
        .timeout_recv_response(Some(Duration::from_secs(10)))
        .tls_config(tls)
        .max_redirects(0)
        .http_status_as_error(false)
        .user_agent("rustbox-agent")
        .build()
        .new_agent();
    let mut cur = url.trim().to_string();
    for _ in 0..5 {
        let t = Target::parse(&cur)?;
        check_host(&t.host, t.port)?;
        let resp = agent
            .get(&t.clean_url())
            .header("Accept", "*/*")
            .call()
            .map_err(|_| anyhow!("cannot connect to the stream"))?;
        let st = resp.status().as_u16();
        if (301..=308).contains(&st) {
            let loc = resp.headers().get("location").and_then(|v| v.to_str().ok()).ok_or_else(|| anyhow!("bad redirect"))?;
            cur = if loc.starts_with("http") { loc.to_string() } else { format!("{}{}", t.display(), loc) };
            continue;
        }
        if st != 200 {
            bail!("the stream answered HTTP {st}");
        }
        let reader = resp.into_body().into_reader();
        return Ok(Box::new(StreamSource(Mutex::new(reader))));
    }
    bail!("too many redirects")
}

fn open_source(s: &Source) -> Result<(Box<dyn MediaSource>, Option<String>)> {
    match s {
        Source::File(p) => {
            let ext = p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase);
            let f = std::fs::File::open(p).with_context(|| "cannot open the sound file".to_string())?;
            Ok((Box::new(f), ext))
        }
        Source::Url(u) => Ok((open_url(u)?, None)),
    }
}

// ------------------------------------------------------------------ playback

/// A running sound (decoder thread + device thread). Dropping it stops the sound.
pub struct Playback {
    ring: Arc<Ring>,
    state: Arc<Mutex<State>>,
}

#[derive(Default, Clone)]
pub struct State {
    /// `connecting`, `playing`, `done` or `error`
    pub status: &'static str,
    pub error: Option<String>,
}

impl Playback {
    /// Start playing `source` on the device whose name contains `device` (empty = default), at `volume` 0..1.
    pub fn start(source: Source, device: &str, volume: f32) -> Playback {
        let ring = Arc::new(Ring::default());
        let state = Arc::new(Mutex::new(State { status: "connecting", error: None }));
        let (r2, s2, dev) = (ring.clone(), state.clone(), device.to_string());
        let set_err = move |s: &Arc<Mutex<State>>, e: String| {
            *s.lock().unwrap_or_else(|x| x.into_inner()) = State { status: "error", error: Some(e) };
        };
        let (r3, s3) = (ring.clone(), state.clone());
        let _ = std::thread::Builder::new().name("rustbox-decode".into()).spawn(move || {
            let res = (|| -> Result<()> {
                let (src, ext) = open_source(&source)?;
                let mut rs: Option<Resampler> = None;
                let mut rate = 0;
                let mut buf = Vec::new();
                let mut frames_total: u64 = 0;
                let mut first = true;
                decode_stream(src, ext.as_deref(), &mut |chunk, r| {
                    if first {
                        first = false;
                        let mut g = s3.lock().unwrap_or_else(|x| x.into_inner());
                        if g.status == "connecting" {
                            g.status = "playing";
                        }
                    }
                    if rs.is_none() || rate != r {
                        rs = Some(Resampler::new(r));
                        rate = r;
                    }
                    buf.clear();
                    rs.as_mut().unwrap().process(chunk, &mut buf);
                    frames_total += (buf.len() / 2) as u64;
                    if matches!(source, Source::File(_)) && frames_total > MAX_FILE_SECS * u64::from(OUT_RATE) {
                        return false;
                    }
                    for s in buf.iter_mut() {
                        *s *= volume;
                    }
                    r3.push(&buf)
                })
            })();
            match res {
                Ok(()) => r3.finished.store(true, Ordering::SeqCst),
                Err(e) => {
                    r3.finished.store(true, Ordering::SeqCst);
                    if !r3.stop.load(Ordering::SeqCst) {
                        set_err(&s3, e.to_string());
                    }
                }
            }
        });
        let _ = std::thread::Builder::new().name("rustbox-audio-out".into()).spawn(move || {
            if let Err(e) = imp::run_output(&r2, &dev) {
                r2.request_stop();
                *s2.lock().unwrap_or_else(|x| x.into_inner()) = State { status: "error", error: Some(e.to_string()) };
            } else {
                let mut g = s2.lock().unwrap_or_else(|x| x.into_inner());
                if g.status != "error" {
                    g.status = "done";
                }
            }
        });
        Playback { ring, state }
    }

    /// A finished playback that touches no device (tests).
    #[cfg(test)]
    pub fn idle() -> Playback {
        Playback { ring: Arc::new(Ring::default()), state: Arc::new(Mutex::new(State { status: "done", error: None })) }
    }

    pub fn state(&self) -> State {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    pub fn is_active(&self) -> bool {
        matches!(self.state().status, "connecting" | "playing")
    }

    pub fn stop(&self) {
        self.ring.request_stop();
    }
}

impl Drop for Playback {
    fn drop(&mut self) {
        self.ring.request_stop();
    }
}

#[cfg(windows)]
mod imp {
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    use anyhow::{anyhow, Result};
    use windows::core::PWSTR;
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::*;
    use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;

    use super::{Ring, OUT_RATE};
    use crate::providers::media_input::com;

    fn friendly_name(dev: &IMMDevice) -> Option<String> {
        // SAFETY: property store read of a string value; the allocated string is freed.
        unsafe {
            let store = dev.OpenPropertyStore(STGM_READ).ok()?;
            let pv = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
            let s: PWSTR = PropVariantToStringAlloc(&pv).ok()?;
            let out = s.to_string().ok();
            CoTaskMemFree(Some(s.0 as *const _));
            out
        }
    }

    fn pick(en: &IMMDeviceEnumerator, want: &str) -> Result<IMMDevice> {
        // SAFETY: standard endpoint enumeration.
        unsafe {
            let want = want.trim().to_lowercase();
            if want.is_empty() {
                return Ok(en.GetDefaultAudioEndpoint(eRender, eMultimedia)?);
            }
            let list = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
            for i in 0..list.GetCount()? {
                let d = list.Item(i)?;
                if friendly_name(&d).is_some_and(|n| n.to_lowercase().contains(&want)) {
                    return Ok(d);
                }
            }
        }
        Err(anyhow!("no audio output device matches '{want}'"))
    }

    pub fn run_output(ring: &Ring, device: &str) -> Result<()> {
        com::init();
        // SAFETY: the usual WASAPI shared-mode render sequence; the buffer returned by GetBuffer is
        // written only for `frames` frames and released right after.
        unsafe {
            let en: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
            let dev = pick(&en, device)?;
            let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
            let fmt = WAVEFORMATEX {
                wFormatTag: 3, // IEEE float
                nChannels: 2,
                nSamplesPerSec: OUT_RATE,
                nAvgBytesPerSec: OUT_RATE * 8,
                nBlockAlign: 8,
                wBitsPerSample: 32,
                cbSize: 0,
            };
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                2_000_000,
                0,
                &fmt,
                None,
            )?;
            let total = client.GetBufferSize()?;
            let render: IAudioRenderClient = client.GetService()?;
            client.Start()?;
            let mut idle_after_end = 0;
            let res: Result<()> = (|| {
                loop {
                    if ring.stop.load(Ordering::SeqCst) {
                        return Ok(());
                    }
                    let padding = client.GetCurrentPadding()?;
                    let avail = total - padding;
                    if avail > 0 {
                        let data = render.GetBuffer(avail)? as *mut f32;
                        let out = std::slice::from_raw_parts_mut(data, avail as usize * 2);
                        let got = ring.pop_into(out);
                        out[got..].fill(0.0);
                        render.ReleaseBuffer(avail, 0)?;
                        if got == 0 && ring.finished.load(Ordering::SeqCst) {
                            idle_after_end += 1;
                            // the device still holds up to 200 ms of audio
                            if idle_after_end > 30 {
                                return Ok(());
                            }
                        } else {
                            idle_after_end = 0;
                        }
                    }
                    std::thread::sleep(Duration::from_millis(10));
                }
            })();
            let _ = client.Stop();
            res
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use anyhow::{bail, Result};

    use super::Ring;

    pub fn run_output(_: &Ring, _: &str) -> Result<()> {
        bail!("audio playback is only supported on Windows")
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::io::Cursor;

    /// A mono 16-bit PCM WAV with a sine tone.
    pub fn wav(rate: u32, secs: f32, channels: u16) -> Vec<u8> {
        let n = (rate as f32 * secs) as u32;
        let mut data = Vec::new();
        for i in 0..n {
            let s = ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 12_000.0) as i16;
            for _ in 0..channels {
                data.extend_from_slice(&s.to_le_bytes());
            }
        }
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(36 + data.len() as u32).to_le_bytes());
        out.extend_from_slice(b"WAVEfmt ");
        out.extend_from_slice(&16u32.to_le_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&channels.to_le_bytes());
        out.extend_from_slice(&rate.to_le_bytes());
        out.extend_from_slice(&(rate * u32::from(channels) * 2).to_le_bytes());
        out.extend_from_slice(&(channels * 2).to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(b"data");
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    fn decode_all(bytes: Vec<u8>, ext: Option<&str>) -> Result<(Vec<f32>, u32)> {
        let mut all = Vec::new();
        let mut rate = 0;
        decode_stream(Box::new(Cursor::new(bytes)), ext, &mut |c, r| {
            all.extend_from_slice(c);
            rate = r;
            true
        })?;
        Ok((all, rate))
    }

    #[test]
    fn decodes_mono_and_stereo_wav_to_stereo() {
        let (s, rate) = decode_all(wav(8000, 0.5, 1), Some("wav")).unwrap();
        assert_eq!(rate, 8000);
        assert_eq!(s.len(), 8000 / 2 * 2, "0.5 s of mono became stereo frames");
        assert!(s.iter().any(|v| v.abs() > 0.3));
        assert_eq!(s[0], s[1], "mono is duplicated to both channels");
        let (s, _) = decode_all(wav(22_050, 0.2, 2), None).unwrap();
        assert_eq!(s.len(), (22_050.0 * 0.2) as usize * 2);
    }

    #[test]
    fn garbage_is_an_error_not_a_panic() {
        assert!(decode_all(b"definitely not audio, just text".to_vec(), Some("mp3")).is_err());
        assert!(decode_all(Vec::new(), None).is_err());
    }

    #[test]
    fn decoder_stops_when_asked() {
        let mut calls = 0;
        decode_stream(Box::new(Cursor::new(wav(8000, 2.0, 1))), Some("wav"), &mut |_, _| {
            calls += 1;
            false
        })
        .unwrap();
        assert_eq!(calls, 1);
    }

    #[test]
    fn resampler_scales_the_length() {
        let input: Vec<f32> = (0..2000).flat_map(|i| [i as f32 / 2000.0, -(i as f32) / 2000.0]).collect();
        let mut out = Vec::new();
        Resampler::new(24_000).process(&input, &mut out);
        let frames = out.len() / 2;
        assert!((frames as i64 - 2000 * 2).abs() <= 3, "{frames}");
        let mut out = Vec::new();
        Resampler::new(OUT_RATE).process(&input, &mut out);
        assert!((out.len() / 2) as i64 >= 1998);
        assert!((out[0] - 0.0).abs() < 1e-6 && out[2] > out[0], "monotone ramp is kept");
    }

    #[test]
    fn ring_applies_back_pressure_and_stops() {
        let ring = Arc::new(Ring::default());
        assert!(ring.push(&vec![0.5; 1000]));
        let mut out = [0.0f32; 600];
        assert_eq!(ring.pop_into(&mut out), 600);
        assert_eq!(ring.len(), 400);
        // fill past the limit in another thread: it blocks until stop
        let r2 = ring.clone();
        let t = std::thread::spawn(move || {
            let mut ok = true;
            for _ in 0..100 {
                ok = r2.push(&vec![0.1; 48_000]);
                if !ok {
                    break;
                }
            }
            ok
        });
        std::thread::sleep(Duration::from_millis(150));
        ring.request_stop();
        assert!(!t.join().unwrap(), "push returns false after stop");
        assert_eq!(ring.len(), 0);
    }

    #[test]
    fn urls_that_point_at_metadata_services_are_refused() {
        assert!(open_url("http://169.254.169.254/latest").is_err());
        assert!(open_url("file:///etc/passwd").is_err());
        assert!(open_url("ftp://example.com/x").is_err());
    }
}
