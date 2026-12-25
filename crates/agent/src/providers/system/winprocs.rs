//! Every process of Windows from one system call, as the task manager reads them. Opening each
//! process instead is slower and fails for services and programs of other users: a virus scan that
//! keeps the PC busy would be missing in the list.

use std::path::PathBuf;

use anyhow::{bail, Result};
use windows::core::PWSTR;
use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation, SYSTEM_INFORMATION_CLASS};
use windows::Win32::Foundation::{STATUS_INFO_LENGTH_MISMATCH, UNICODE_STRING};

use super::procs::Raw;

/// `SYSTEM_PROCESS_INFORMATION` up to the last field used here. Times are in units of 100 ns.
#[repr(C)]
struct Record {
    /// Distance to the next record, 0 in the last one.
    next: u32,
    threads: u32,
    /// Memory that belongs to this process alone: what the task manager shows.
    private_memory: i64,
    hard_faults: u32,
    threads_peak: u32,
    cycles: u64,
    /// Since the year 1601.
    created: i64,
    user: i64,
    kernel: i64,
    name: UNICODE_STRING,
    base_priority: i32,
    pid: usize,
}

/// `SYSTEM_PROCESS_ID_INFORMATION`: the program file of a process that may not be opened.
#[repr(C)]
struct IdRecord {
    pid: usize,
    image: UNICODE_STRING,
}
const SYSTEM_PROCESS_ID_INFORMATION: SYSTEM_INFORMATION_CLASS = SYSTEM_INFORMATION_CLASS(88);

/// Reads the list; keeps its buffer (about half a megabyte) for the next time.
#[derive(Default)]
pub struct Source {
    buffer: Vec<u64>,
}

impl Source {
    pub fn all(&mut self) -> Result<Vec<Raw>> {
        let mut needed = 0u32;
        for _ in 0..6 {
            // new processes may have started since the length was told
            let words = (needed as usize + (64 << 10)).max(256 << 10) / 8;
            if self.buffer.len() < words {
                self.buffer = vec![0; words];
            }
            let bytes = (self.buffer.len() * 8) as u32;
            // SAFETY: the buffer has the length that is told; both pointers live during the call.
            let status = unsafe { NtQuerySystemInformation(SystemProcessInformation, self.buffer.as_mut_ptr().cast(), bytes, &mut needed) };
            if status == STATUS_INFO_LENGTH_MISMATCH {
                continue;
            }
            if status.is_err() {
                bail!("the list of processes: {:#x}", status.0);
            }
            return Ok(self.records((needed as usize).min(self.buffer.len() * 8)));
        }
        bail!("the list of processes keeps growing")
    }

    fn records(&self, length: usize) -> Vec<Raw> {
        let start = self.buffer.as_ptr().cast::<u8>();
        let mut list = Vec::with_capacity(400);
        let mut at = 0;
        while at + std::mem::size_of::<Record>() <= length {
            // SAFETY: the record lies inside the buffer (checked above) and is plain data; Windows
            // aligns records to 8 bytes, and `read_unaligned` would not mind if it did not.
            let r = unsafe { start.add(at).cast::<Record>().read_unaligned() };
            // 0 is the idle time
            if r.pid != 0 {
                list.push(Raw {
                    pid: r.pid as u32,
                    name: self.name(&r.name, length),
                    start: (r.created / 10_000_000 - 11_644_473_600).max(0) as u64,
                    cpu_ms: ((r.user + r.kernel) / 10_000).max(0) as u64,
                    mem: r.private_memory.max(0) as u64,
                });
            }
            if r.next == 0 {
                break;
            }
            at += r.next as usize;
        }
        list
    }

    /// The text a record points to; it lies in the same buffer.
    fn name(&self, s: &UNICODE_STRING, length: usize) -> String {
        let start = self.buffer.as_ptr() as usize;
        let (at, bytes) = (s.Buffer.0 as usize, s.Length as usize);
        if at < start || at + bytes > start + length || at % 2 != 0 {
            return "System".into();
        }
        // SAFETY: just checked to lie inside the buffer, which is initialised.
        let units = unsafe { std::slice::from_raw_parts(s.Buffer.0.cast_const(), bytes / 2) };
        String::from_utf16_lossy(units)
    }
}

/// Where the program file of a process is.
pub fn image(pid: u32) -> Option<PathBuf> {
    let mut text = vec![0u16; 1024];
    let mut record = IdRecord {
        pid: pid as usize,
        image: UNICODE_STRING { Length: 0, MaximumLength: (text.len() * 2) as u16, Buffer: PWSTR(text.as_mut_ptr()) },
    };
    let mut needed = 0u32;
    // SAFETY: the record and the text it points to live during the call and have the told lengths.
    let status = unsafe {
        NtQuerySystemInformation(SYSTEM_PROCESS_ID_INFORMATION, (&raw mut record).cast(), std::mem::size_of::<IdRecord>() as u32, &mut needed)
    };
    let path = String::from_utf16_lossy(text.get(..record.image.Length as usize / 2)?);
    // the name of the device, which every file function understands behind this prefix
    (status.is_ok() && path.starts_with('\\')).then(|| PathBuf::from(format!("\\\\?\\GLOBALROOT{path}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_has_this_process_and_the_system() {
        let mut source = Source::default();
        let list = source.all().unwrap();
        let me = list.iter().find(|p| p.pid == std::process::id()).expect("this test");
        assert!(me.name.to_lowercase().ends_with(".exe") && me.mem > 100_000, "{} {}", me.name, me.mem);
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
        assert!(me.start <= now && me.start + 600 > now);
        // a process that this one may not open
        let session = list.iter().find(|p| p.name.eq_ignore_ascii_case("csrss.exe")).expect("csrss.exe always runs");
        assert!(session.start > 0 && session.cpu_ms > 0);
        let file = image(session.pid).expect("its file");
        assert!(file.to_string_lossy().to_lowercase().ends_with("csrss.exe"), "{file:?}");
        assert!(list.iter().all(|p| p.pid != 0 && !p.name.is_empty()));
        assert!(source.all().unwrap().len() > 10, "the buffer is used again");
    }
}
