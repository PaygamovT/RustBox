//! WASAPI: capture of everything the PC plays except this process, and playback.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc as std_mpsc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use rustbox_protocol::voice::{encode_audio, JitterBuf, VOICE_BLOCK, VOICE_RATE};
use tokio::sync::mpsc;
use windows::core::{implement, IUnknown, Interface, HRESULT, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::{PropVariantToStringAlloc, PROPVARIANT};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};
use windows::Win32::System::Threading::{CreateEventW, GetCurrentProcessId, WaitForSingleObject};
use windows::Win32::System::Variant::VT_BLOB;

use super::Target;
use crate::providers::media_input::com;

fn pcm(channels: u16) -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: WAVE_FORMAT_PCM as u16,
        nChannels: channels,
        nSamplesPerSec: VOICE_RATE,
        nAvgBytesPerSec: VOICE_RATE * 2 * u32::from(channels),
        nBlockAlign: 2 * channels,
        wBitsPerSample: 16,
        cbSize: 0,
    }
}

/// Auto-reset event closed on drop.
struct Event(HANDLE);

impl Event {
    fn new() -> Result<Event> {
        // SAFETY: anonymous auto-reset event.
        Ok(Event(unsafe { CreateEventW(None, false, false, None)? }))
    }
    fn wait(&self, ms: u32) -> bool {
        // SAFETY: the handle lives as long as `self`.
        unsafe { WaitForSingleObject(self.0, ms) == WAIT_OBJECT_0 }
    }
}

impl Drop for Event {
    fn drop(&mut self) {
        // SAFETY: the handle is ours.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    com::init();
    // SAFETY: standard Core Audio enumerator creation.
    Ok(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? })
}

fn default_output() -> Result<IMMDevice> {
    // SAFETY: plain lookup.
    unsafe {
        enumerator()?
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .context("the PC has no audio output")
    }
}

fn cable() -> Option<IMMDevice> {
    // SAFETY: enumeration of active endpoints; the name string is freed after the copy.
    unsafe {
        let list = enumerator()
            .ok()?
            .EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)
            .ok()?;
        (0..list.GetCount().ok()?).find_map(|i| {
            let d = list.Item(i).ok()?;
            let value = d
                .OpenPropertyStore(STGM_READ)
                .ok()?
                .GetValue(&PKEY_Device_FriendlyName)
                .ok()?;
            let p: PWSTR = PropVariantToStringAlloc(&value).ok()?;
            let name = p.to_string().unwrap_or_default();
            CoTaskMemFree(Some(p.0 as *const _));
            is_cable(&name).then_some(d)
        })
    }
}

pub fn has_cable() -> bool {
    cable().is_some()
}

// ------------------------------------------------------------------ capture

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Done(std_mpsc::Sender<()>);

impl IActivateAudioInterfaceCompletionHandler_Impl for Done_Impl {
    fn ActivateCompleted(
        &self,
        _: windows::core::Ref<IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let _ = self.0.send(());
        Ok(())
    }
}

/// `PROPVARIANT` holding a blob, laid out by hand: the generated type wants to own (and free) it.
#[repr(C)]
struct BlobVariant {
    vt: u16,
    reserved: [u16; 3],
    size: u32,
    data: *const u8,
}

/// Loopback of all processes but this one: the phone's voice we play never returns to the phone.
/// Needs Windows 10 2004 or newer.
fn exclude_self_client() -> Result<IAudioClient> {
    // SAFETY: `params` and `variant` outlive the call, which copies them before the completion
    // handler runs; the result is read after it has been signalled.
    unsafe {
        let mut params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            ..Default::default()
        };
        params.Anonymous.ProcessLoopbackParams = AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
            TargetProcessId: GetCurrentProcessId(),
            ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
        };
        let variant = BlobVariant {
            vt: VT_BLOB.0,
            reserved: [0; 3],
            size: std::mem::size_of_val(&params) as u32,
            data: std::ptr::addr_of!(params).cast(),
        };
        let (tx, rx) = std_mpsc::channel();
        let handler: IActivateAudioInterfaceCompletionHandler = Done(tx).into();
        let op = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(std::ptr::addr_of!(variant).cast::<PROPVARIANT>()),
            &handler,
        )?;
        rx.recv_timeout(Duration::from_secs(5))
            .map_err(|_| anyhow!("audio capture did not start"))?;
        let (mut hr, mut unknown) = (HRESULT(0), None::<IUnknown>);
        op.GetActivateResult(&mut hr, &mut unknown)?;
        hr.ok()?;
        let client: IAudioClient = unknown.ok_or_else(|| anyhow!("no audio client"))?.cast()?;
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
            200_000,
            0,
            &pcm(2),
            None,
        )?;
        Ok(client)
    }
}

/// Loopback of the default output (older Windows; includes our own playback).
fn endpoint_client() -> Result<IAudioClient> {
    // SAFETY: standard shared-mode initialisation with a format that outlives the call.
    unsafe {
        let client: IAudioClient = default_output()?.Activate(CLSCTX_ALL, None)?;
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_LOOPBACK
                | AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            200_000,
            0,
            &pcm(2),
            None,
        )?;
        Ok(client)
    }
}

/// Send what the PC plays as 10 ms audio frames until `stop`. Nothing is sent while it is silent.
pub fn capture(tx: &mpsc::Sender<Vec<u8>>, stop: &AtomicBool) -> Result<()> {
    com::init();
    let client = exclude_self_client().or_else(|_| endpoint_client())?;
    let ready = Event::new()?;
    // SAFETY: the usual event-driven capture sequence; each buffer is read only between GetBuffer
    // and ReleaseBuffer and within the reported frame count.
    unsafe {
        client.SetEventHandle(ready.0)?;
        let cap: IAudioCaptureClient = client.GetService()?;
        client.Start()?;
        let mut block: Vec<i16> = Vec::with_capacity(VOICE_BLOCK * 4);
        while !stop.load(Ordering::Relaxed) && !tx.is_closed() {
            ready.wait(50);
            while cap.GetNextPacketSize()? > 0 {
                let (mut data, mut frames, mut flags) = (std::ptr::null_mut(), 0u32, 0u32);
                cap.GetBuffer(&mut data, &mut frames, &mut flags, None, None)?;
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    block.extend(std::iter::repeat_n(0i16, frames as usize));
                } else {
                    let pcm = std::slice::from_raw_parts(data.cast::<[i16; 2]>(), frames as usize);
                    block.extend(
                        pcm.iter()
                            .map(|[l, r]| ((i32::from(*l) + i32::from(*r)) / 2) as i16),
                    );
                }
                cap.ReleaseBuffer(frames)?;
                while block.len() >= VOICE_BLOCK {
                    // a full queue means a slow network: drop sound instead of building up delay
                    let _ = tx.try_send(encode_audio(&block[..VOICE_BLOCK]));
                    block.drain(..VOICE_BLOCK);
                }
            }
        }
        let _ = client.Stop();
    }
    Ok(())
}

// ------------------------------------------------------------------ playback

/// Play `buf` on the target device until `stop`.
pub fn play(target: Target, buf: &Mutex<JitterBuf>, stop: &AtomicBool) -> Result<()> {
    com::init();
    let dev = match target {
        Target::Speakers => default_output()?,
        Target::Cable => cable().ok_or_else(|| anyhow!("VB-CABLE is not present"))?,
    };
    let ready = Event::new()?;
    // SAFETY: the usual event-driven render sequence; writes stay within the requested frames.
    unsafe {
        let client: IAudioClient = dev.Activate(CLSCTX_ALL, None)?;
        client.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            200_000,
            0,
            &pcm(1),
            None,
        )?;
        client.SetEventHandle(ready.0)?;
        let size = client.GetBufferSize()?;
        let render: IAudioRenderClient = client.GetService()?;
        client.Start()?;
        while !stop.load(Ordering::Relaxed) {
            if !ready.wait(100) {
                continue;
            }
            let free = size.saturating_sub(client.GetCurrentPadding()?);
            if free == 0 {
                continue;
            }
            let data = render.GetBuffer(free)?;
            let out = std::slice::from_raw_parts_mut(data.cast::<i16>(), free as usize);
            buf.lock().unwrap_or_else(|p| p.into_inner()).pull(out);
            render.ReleaseBuffer(free, 0)?;
        }
        let _ = client.Stop();
    }
    Ok(())
}

/// The playback side of VB-CABLE. New versions leave the name to Windows ("Speakers (VB-Audio
/// Virtual Cable)", translated); the 16 channel twin is another way into the same cable.
fn is_cable(name: &str) -> bool {
    name.starts_with("CABLE Input")
        || name.contains("(VB-Audio Virtual Cable)") && !name.starts_with("CABLE In 16")
}

#[cfg(test)]
mod tests {
    use super::is_cable;

    #[test]
    fn finds_the_cable_under_its_old_and_new_name() {
        assert!(is_cable("CABLE Input (VB-Audio Virtual Cable)"));
        assert!(is_cable("Speakers (VB-Audio Virtual Cable)"));
        assert!(!is_cable("CABLE In 16 Ch (VB-Audio Virtual Cable)"));
        assert!(!is_cable("CABLE In 16ch (VB-Audio Virtual Cable)"));
        assert!(!is_cable("Speakers (Realtek(R) Audio)"));
    }
}
