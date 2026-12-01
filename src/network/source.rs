//! A seekable byte stream over HTTP range requests, so the decoder can
//! play (and seek in) a file on a share without downloading it first.

use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result};
use symphonia::core::io::MediaSource;

use super::client::{explain, stream_agent};

/// Bytes fetched per request; a LAN delivers this in well under a second.
const CHUNK: u64 = 1024 * 1024;

pub struct HttpSource {
    url: String,
    root: String,
    agent: ureq::Agent,
    len: u64,
    pos: u64,
    buffer: Vec<u8>,
    buffer_start: u64,
}

/// Total length from a `Content-Range: bytes a-b/total` header.
fn total_from_range(header: &str) -> Option<u64> {
    header.rsplit('/').next()?.trim().parse().ok()
}

impl HttpSource {
    /// Opens `path` (a share file URL) and reads its first chunk.
    pub fn open(path: &Path) -> Result<Self> {
        let url = path
            .to_str()
            .context("network path is not UTF-8")?
            .to_string();
        let root = super::share_root(path).unwrap_or(&url).to_string();
        let mut source = Self {
            url,
            root,
            agent: stream_agent(),
            len: u64::MAX,
            pos: 0,
            buffer: Vec::new(),
            buffer_start: 0,
        };
        source.fill(0)?;
        Ok(source)
    }

    /// Replaces the buffer with the chunk starting at `at`.
    fn fill(&mut self, at: u64) -> Result<()> {
        let end = at.saturating_add(CHUNK).min(self.len) - 1;
        let range = format!("bytes={at}-{end}");
        let response = self
            .agent
            .get(&self.url)
            .header("Range", &range)
            .call()
            .map_err(|e| explain(&self.root, e))?;
        if let Some(total) = response
            .headers()
            .get("content-range")
            .and_then(|v| v.to_str().ok())
            .and_then(total_from_range)
        {
            self.len = total;
        }
        let mut buffer = Vec::with_capacity(CHUNK as usize);
        response
            .into_body()
            .into_reader()
            .take(CHUNK)
            .read_to_end(&mut buffer)
            .context("the stream broke off")?;
        self.buffer = buffer;
        self.buffer_start = at;
        Ok(())
    }

    fn buffered(&self, at: u64) -> bool {
        at >= self.buffer_start && at < self.buffer_start + self.buffer.len() as u64
    }
}

impl Read for HttpSource {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.len || out.is_empty() {
            return Ok(0);
        }
        if !self.buffered(self.pos) {
            self.fill(self.pos).map_err(io::Error::other)?;
            if self.buffer.is_empty() {
                return Ok(0);
            }
        }
        let offset = (self.pos - self.buffer_start) as usize;
        let count = out.len().min(self.buffer.len() - offset);
        out[..count].copy_from_slice(&self.buffer[offset..offset + count]);
        self.pos += count as u64;
        Ok(count)
    }
}

impl Seek for HttpSource {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(delta) => self.len.checked_add_signed(delta),
            SeekFrom::Current(delta) => self.pos.checked_add_signed(delta),
        };
        let target = target
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "seek out of range"))?;
        self.pos = target;
        Ok(target)
    }
}

impl MediaSource for HttpSource {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn content_range_gives_the_total() {
        assert_eq!(total_from_range("bytes 0-1023/52000"), Some(52_000));
        assert_eq!(total_from_range("bytes */52000"), Some(52_000));
        assert_eq!(total_from_range("bytes 0-1/*"), None);
    }
}
