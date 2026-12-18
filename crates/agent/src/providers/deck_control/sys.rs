//! The operating-system side of the deck: a trait (so tests use fakes and never touch the PC)
//! and the real implementation. Windows only for input, MIDI, lock and displays; everything
//! here takes already validated values, never text from the phone.

use std::io::Read;
use std::net::{ToSocketAddrs, UdpSocket};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};

use crate::providers::media_input::exec::run_capture;
use crate::providers::media_input::keys::{Combo, KEY_LIMIT};

/// A long-running child process the agent started (development server).
pub trait Server: Send {
    fn running(&mut self) -> bool;
    fn stop(&mut self);
    /// The last bytes of its output (capped).
    fn tail(&self) -> String;
}

pub trait Sys: Send + Sync {
    /// False off Windows: the whole group then answers `{"supported": false}`.
    fn supported(&self) -> bool;
    /// Run to completion with a timeout; returns the capped output and the exit code.
    fn run(&self, program: &str, args: &[String], cwd: Option<&str>, timeout: Duration, max: usize) -> Result<(String, Option<i32>)>;
    /// Start and forget.
    fn spawn(&self, program: &str, args: &[String]) -> Result<()>;
    fn start_server(&self, program: &str, args: &[String], cwd: Option<&str>) -> Result<Box<dyn Server>>;
    fn keys(&self, combo: &str) -> Result<()>;
    fn type_text(&self, text: &str) -> Result<()>;
    fn udp(&self, host: &str, port: u16, data: &[u8]) -> Result<()>;
    fn midi(&self, device: &str, bytes: &[u8]) -> Result<()>;
    fn lock(&self) -> Result<()>;
    fn display_off(&self) -> Result<()>;
}

pub const TAIL_BYTES: usize = 2048;

pub struct RealSys;

#[cfg(windows)]
fn quiet(cmd: &mut Command) {
    use std::os::windows::process::CommandExt;
    cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
}
#[cfg(not(windows))]
fn quiet(_: &mut Command) {}

fn command(program: &str, args: &[String], cwd: Option<&str>) -> Result<Command> {
    let mut c = Command::new(program);
    c.args(args);
    if let Some(d) = cwd.filter(|d| !d.is_empty()) {
        if !std::path::Path::new(d).is_dir() {
            bail!("the folder '{d}' does not exist");
        }
        c.current_dir(d);
    }
    Ok(c)
}

struct Child {
    child: std::process::Child,
    tail: Arc<Mutex<Vec<u8>>>,
    done: bool,
}

fn pump<R: Read + Send + 'static>(r: Option<R>, tail: Arc<Mutex<Vec<u8>>>) {
    let Some(mut r) = r else { return };
    std::thread::spawn(move || {
        let mut buf = [0u8; 1024];
        while let Ok(n) = r.read(&mut buf) {
            if n == 0 {
                break;
            }
            let mut t = tail.lock().unwrap_or_else(|e| e.into_inner());
            t.extend_from_slice(&buf[..n]);
            let over = t.len().saturating_sub(TAIL_BYTES);
            if over > 0 {
                t.drain(..over);
            }
        }
    });
}

impl Server for Child {
    fn running(&mut self) -> bool {
        if self.done {
            return false;
        }
        match self.child.try_wait() {
            Ok(None) => true,
            _ => {
                self.done = true;
                false
            }
        }
    }
    fn stop(&mut self) {
        if self.done {
            return;
        }
        // only the process this agent started (and its children), identified by its own PID
        if cfg!(windows) {
            let mut k = Command::new("taskkill.exe");
            k.args(["/PID", &self.child.id().to_string(), "/T", "/F"]);
            quiet(&mut k);
            let _ = k.stdout(Stdio::null()).stderr(Stdio::null()).status();
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
        self.done = true;
    }
    fn tail(&self) -> String {
        String::from_utf8_lossy(&self.tail.lock().unwrap_or_else(|e| e.into_inner())).into_owned()
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        self.stop();
    }
}

impl Sys for RealSys {
    fn supported(&self) -> bool {
        cfg!(windows)
    }

    fn run(&self, program: &str, args: &[String], cwd: Option<&str>, timeout: Duration, max: usize) -> Result<(String, Option<i32>)> {
        run_capture(command(program, args, cwd)?, timeout, max)
    }

    fn spawn(&self, program: &str, args: &[String]) -> Result<()> {
        let mut c = command(program, args, None)?;
        quiet(&mut c);
        c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let mut child = c.spawn().with_context(|| format!("cannot start '{program}'"))?;
        std::thread::spawn(move || {
            let _ = child.wait();
        });
        Ok(())
    }

    fn start_server(&self, program: &str, args: &[String], cwd: Option<&str>) -> Result<Box<dyn Server>> {
        let mut c = command(program, args, cwd)?;
        quiet(&mut c);
        c.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = c.spawn().with_context(|| format!("cannot start '{program}'"))?;
        let tail = Arc::new(Mutex::new(Vec::new()));
        pump(child.stdout.take(), tail.clone());
        pump(child.stderr.take(), tail.clone());
        Ok(Box::new(Child { child, tail, done: false }))
    }

    fn keys(&self, combo: &str) -> Result<()> {
        if !KEY_LIMIT.allow() {
            bail!("too many key presses, slow down");
        }
        crate::providers::media_input::keys::press(&Combo::parse(combo)?)
    }

    fn type_text(&self, text: &str) -> Result<()> {
        imp::type_text(text)
    }

    fn udp(&self, host: &str, port: u16, data: &[u8]) -> Result<()> {
        let addr = (host, port)
            .to_socket_addrs()
            .context("cannot resolve the OSC host")?
            .next()
            .ok_or_else(|| anyhow!("the OSC host has no address"))?;
        let sock = UdpSocket::bind(if addr.is_ipv4() { "0.0.0.0:0" } else { "[::]:0" })?;
        sock.send_to(data, addr).context("UDP send failed")?;
        Ok(())
    }

    fn midi(&self, device: &str, bytes: &[u8]) -> Result<()> {
        imp::midi(device, bytes)
    }

    fn lock(&self) -> Result<()> {
        imp::lock()
    }

    fn display_off(&self) -> Result<()> {
        imp::display_off()
    }
}

#[cfg(windows)]
mod imp {
    use anyhow::{bail, Result};
    use windows::Win32::UI::Input::KeyboardAndMouse::*;

    #[link(name = "user32")]
    extern "system" {
        fn LockWorkStation() -> i32;
        fn PostMessageW(hwnd: isize, msg: u32, wparam: usize, lparam: isize) -> i32;
    }

    #[link(name = "winmm")]
    extern "system" {
        fn midiOutGetNumDevs() -> u32;
        fn midiOutGetDevCapsW(id: usize, caps: *mut MidiOutCaps, size: u32) -> u32;
        fn midiOutOpen(h: *mut isize, id: u32, cb: usize, inst: usize, flags: u32) -> u32;
        fn midiOutShortMsg(h: isize, msg: u32) -> u32;
        fn midiOutClose(h: isize) -> u32;
    }

    #[repr(C)]
    struct MidiOutCaps {
        mid: u16,
        pid: u16,
        driver: u32,
        name: [u16; 32],
        tech: u16,
        voices: u16,
        notes: u16,
        channel_mask: u16,
        support: u32,
    }

    pub fn lock() -> Result<()> {
        // SAFETY: plain call without arguments.
        if unsafe { LockWorkStation() } == 0 {
            bail!("the computer refused to lock");
        }
        Ok(())
    }

    pub fn display_off() -> Result<()> {
        // WM_SYSCOMMAND, SC_MONITORPOWER, 2 = off; HWND_BROADCAST
        // SAFETY: plain call with constant arguments.
        if unsafe { PostMessageW(0xFFFF, 0x0112, 0xF170, 2) } == 0 {
            bail!("could not switch the displays off");
        }
        Ok(())
    }

    pub fn type_text(text: &str) -> Result<()> {
        let mut inputs = Vec::new();
        for unit in text.encode_utf16() {
            for up in [false, true] {
                inputs.push(INPUT {
                    r#type: INPUT_KEYBOARD,
                    Anonymous: INPUT_0 {
                        ki: KEYBDINPUT {
                            wVk: VIRTUAL_KEY(0),
                            wScan: unit,
                            dwFlags: KEYEVENTF_UNICODE | if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) },
                            time: 0,
                            dwExtraInfo: 0,
                        },
                    },
                });
            }
        }
        for chunk in inputs.chunks(64) {
            // SAFETY: `chunk` is a valid slice of fully initialised INPUT structs.
            let n = unsafe { SendInput(chunk, std::mem::size_of::<INPUT>() as i32) };
            if n as usize != chunk.len() {
                bail!("the system refused the input (is a protected window in front?)");
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        Ok(())
    }

    fn device_names() -> Vec<(u32, String)> {
        // SAFETY: plain query.
        let n = unsafe { midiOutGetNumDevs() };
        (0..n)
            .filter_map(|i| {
                let mut caps = MidiOutCaps { mid: 0, pid: 0, driver: 0, name: [0; 32], tech: 0, voices: 0, notes: 0, channel_mask: 0, support: 0 };
                // SAFETY: `caps` is a valid, correctly sized out structure.
                let r = unsafe { midiOutGetDevCapsW(i as usize, &mut caps, std::mem::size_of::<MidiOutCaps>() as u32) };
                if r != 0 {
                    return None;
                }
                let len = caps.name.iter().position(|c| *c == 0).unwrap_or(32);
                Some((i, String::from_utf16_lossy(&caps.name[..len])))
            })
            .collect()
    }

    pub fn midi(device: &str, bytes: &[u8]) -> Result<()> {
        let want = device.to_lowercase();
        let Some((id, _)) = device_names().into_iter().find(|(_, n)| n.to_lowercase().contains(&want)) else {
            bail!("no MIDI output device matches '{device}'");
        };
        let mut msg = 0u32;
        for (i, b) in bytes.iter().take(3).enumerate() {
            msg |= u32::from(*b) << (8 * i);
        }
        let mut h = 0isize;
        // SAFETY: `h` receives the handle; it is closed below.
        if unsafe { midiOutOpen(&mut h, id, 0, 0, 0) } != 0 {
            bail!("cannot open the MIDI device (is another program using it?)");
        }
        // SAFETY: `h` is an open MIDI output.
        let r = unsafe { midiOutShortMsg(h, msg) };
        std::thread::sleep(std::time::Duration::from_millis(15));
        // SAFETY: closes the handle opened above.
        unsafe { midiOutClose(h) };
        if r != 0 {
            bail!("the MIDI device refused the message");
        }
        Ok(())
    }
}

#[cfg(not(windows))]
mod imp {
    use anyhow::{bail, Result};
    const NO: &str = "only supported on Windows";
    pub fn lock() -> Result<()> {
        bail!(NO)
    }
    pub fn display_off() -> Result<()> {
        bail!(NO)
    }
    pub fn type_text(_: &str) -> Result<()> {
        bail!(NO)
    }
    pub fn midi(_: &str, _: &[u8]) -> Result<()> {
        bail!(NO)
    }
}
