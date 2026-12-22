//! A 48 kHz mono 16-bit WAV file that stays valid while it grows.

use std::fs::File;
use std::io::{self, BufWriter, Seek, SeekFrom, Write};
use std::path::Path;

use rustbox_protocol::voice::VOICE_RATE;

pub struct Writer {
    file: BufWriter<File>,
    name: String,
    bytes: u32,
    since_header: u32,
}

fn header(data: u32) -> [u8; 44] {
    let mut h = [0u8; 44];
    h[..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36 + data).to_le_bytes());
    h[8..16].copy_from_slice(b"WAVEfmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&1u16.to_le_bytes()); // mono
    h[24..28].copy_from_slice(&VOICE_RATE.to_le_bytes());
    h[28..32].copy_from_slice(&(VOICE_RATE * 2).to_le_bytes());
    h[32..34].copy_from_slice(&2u16.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..].copy_from_slice(&data.to_le_bytes());
    h
}

impl Writer {
    pub fn create(dir: &Path) -> io::Result<Writer> {
        std::fs::create_dir_all(dir)?;
        let name = format!(
            "phone-{}.wav",
            chrono::Local::now().format("%Y%m%d-%H%M%S-%3f")
        );
        let mut file = BufWriter::new(File::create_new(dir.join(&name))?);
        file.write_all(&header(0))?;
        Ok(Writer {
            file,
            name,
            bytes: 0,
            since_header: 0,
        })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn write(&mut self, samples: &[i16]) -> io::Result<()> {
        let n = samples.len() as u32 * 2;
        self.bytes = self
            .bytes
            .checked_add(n)
            .filter(|b| *b < u32::MAX - 64)
            .ok_or_else(|| io::Error::other("the file is full"))?;
        for s in samples {
            self.file.write_all(&s.to_le_bytes())?;
        }
        self.since_header += n;
        if self.since_header >= VOICE_RATE * 2 * 5 {
            self.fix_header()?;
        }
        Ok(())
    }

    fn fix_header(&mut self) -> io::Result<()> {
        self.since_header = 0;
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&header(self.bytes))?;
        self.file.seek(SeekFrom::End(0))?;
        self.file.flush()
    }
}

impl Drop for Writer {
    fn drop(&mut self) {
        let _ = self.fix_header();
    }
}
