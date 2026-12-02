//! A seekable byte stream over HTTP range requests, so the decoder can
//! play (and seek in) a file on a share without downloading it first.
//!
//! A prefetch thread keeps the chunks ahead of the read position loaded,
//! so a slow request (Tailscale, weak Wi-Fi) never stalls playback: the
//! audio engine itself buffers only a fraction of a second. The decoder
//! waits only after a seek outside the prefetched window.

use std::collections::BTreeMap;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::Duration;

use anyhow::{Context, Result};
use symphonia::core::io::MediaSource;

use super::client::{agent, explain};

/// Bytes per range request.
const CHUNK: u64 = 512 * 1024;
/// Chunks kept loaded ahead of the read position: 16 MB, several minutes
/// of audio at audiobook bitrates.
const AHEAD: u64 = 32;
/// Attempts per chunk before the stream reports an error.
const ATTEMPTS: u32 = 4;
const RETRY_DELAY: Duration = Duration::from_millis(750);

#[derive(Default)]
struct State {
    chunks: BTreeMap<u64, Vec<u8>>,
    /// Chunk index the reader needs next.
    want: u64,
    /// A chunk that failed every attempt, with the reason.
    failed: Option<(u64, String)>,
    closed: bool,
}

struct Shared {
    url: String,
    root: String,
    len: u64,
    state: Mutex<State>,
    changed: Condvar,
}

impl Shared {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn chunk_count(&self) -> u64 {
        self.len.div_ceil(CHUNK)
    }
}

pub struct HttpSource {
    shared: Arc<Shared>,
    pos: u64,
}

/// Total length from a `Content-Range: bytes a-b/total` header.
fn total_from_range(header: &str) -> Option<u64> {
    header.rsplit('/').next()?.trim().parse().ok()
}

/// `GET` one byte range; also returns the file length the server reports.
fn fetch(url: &str, root: &str, start: u64, end: u64) -> Result<(Vec<u8>, Option<u64>)> {
    let range = format!("bytes={start}-{end}");
    let response = agent()
        .get(url)
        .header("Range", &range)
        .call()
        .map_err(|e| explain(root, e))?;
    let total = response
        .headers()
        .get("content-range")
        .and_then(|v| v.to_str().ok())
        .and_then(total_from_range);
    let mut data = Vec::with_capacity((end - start + 1) as usize);
    response
        .into_body()
        .into_reader()
        .take(end - start + 1)
        .read_to_end(&mut data)
        .context("the stream broke off")?;
    Ok((data, total))
}

impl HttpSource {
    /// Opens `path` (a share file URL), reads its first chunk and starts
    /// prefetching the rest.
    pub fn open(path: &Path) -> Result<Self> {
        let url = path
            .to_str()
            .context("network path is not UTF-8")?
            .to_string();
        let root = super::share_root(path).unwrap_or(&url).to_string();
        let (first, total) = fetch(&url, &root, 0, CHUNK - 1)?;
        let len = total.unwrap_or(first.len() as u64);
        let mut state = State::default();
        state.chunks.insert(0, first);
        let shared = Arc::new(Shared {
            url,
            root,
            len,
            state: Mutex::new(state),
            changed: Condvar::new(),
        });
        let worker = Arc::clone(&shared);
        thread::Builder::new()
            .name("tome-prefetch".into())
            .spawn(move || prefetch(&worker))
            .context("cannot start prefetching")?;
        Ok(Self { shared, pos: 0 })
    }

    /// Waits until chunk `index` is loaded and copies from it into `out`.
    fn read_chunk(&self, index: u64, out: &mut [u8]) -> io::Result<usize> {
        let mut state = self.shared.lock();
        if state.want != index {
            state.want = index;
            self.shared.changed.notify_all();
        }
        loop {
            if let Some(data) = state.chunks.get(&index) {
                let offset = (self.pos - index * CHUNK) as usize;
                let count = out.len().min(data.len().saturating_sub(offset));
                out[..count].copy_from_slice(&data[offset..offset + count]);
                return Ok(count);
            }
            if let Some((failed, reason)) = &state.failed
                && *failed == index
            {
                return Err(io::Error::other(reason.clone()));
            }
            state = self
                .shared
                .changed
                .wait(state)
                .unwrap_or_else(|e| e.into_inner());
        }
    }
}

/// The first chunk in the window ahead of `want` that is not loaded.
fn next_missing(shared: &Shared, state: &State) -> Option<u64> {
    let last = (state.want + AHEAD).min(shared.chunk_count());
    (state.want..last).find(|index| !state.chunks.contains_key(index))
}

/// Drops chunks outside the window, keeping one behind for small rewinds.
fn evict(state: &mut State) {
    let (low, high) = (state.want.saturating_sub(1), state.want + AHEAD);
    state.chunks.retain(|index, _| (low..high).contains(index));
}

fn fetch_with_retries(shared: &Shared, index: u64) -> Result<Vec<u8>> {
    let start = index * CHUNK;
    let end = (start + CHUNK).min(shared.len) - 1;
    let mut attempt = 1;
    loop {
        match fetch(&shared.url, &shared.root, start, end) {
            Ok((data, _)) => return Ok(data),
            Err(e) if attempt >= ATTEMPTS => return Err(e),
            Err(e) => log::info!("retrying chunk {index}: {e:#}"),
        }
        attempt += 1;
        thread::sleep(RETRY_DELAY);
    }
}

/// The prefetch thread: loads the next missing chunk, or sleeps until the
/// reader moves. Ends when the source is dropped.
fn prefetch(shared: &Shared) {
    loop {
        let index = {
            let mut state = shared.lock();
            loop {
                if state.closed {
                    return;
                }
                evict(&mut state);
                if let Some(index) = next_missing(shared, &state) {
                    break index;
                }
                state = shared
                    .changed
                    .wait(state)
                    .unwrap_or_else(|e| e.into_inner());
            }
        };
        let fetched = fetch_with_retries(shared, index);
        let mut state = shared.lock();
        match fetched {
            Ok(data) => {
                state.chunks.insert(index, data);
            }
            Err(e) => {
                log::warn!("streaming failed: {e:#}");
                state.failed = Some((index, format!("{e:#}")));
                state.closed = true;
            }
        }
        shared.changed.notify_all();
    }
}

#[cfg(test)]
impl HttpSource {
    /// Chunks loaded right now.
    pub(super) fn loaded_chunks(&self) -> usize {
        self.shared.lock().chunks.len()
    }
}

impl Drop for HttpSource {
    fn drop(&mut self) {
        self.shared.lock().closed = true;
        self.shared.changed.notify_all();
    }
}

impl Read for HttpSource {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        if self.pos >= self.shared.len || out.is_empty() {
            return Ok(0);
        }
        let count = self.read_chunk(self.pos / CHUNK, out)?;
        self.pos += count as u64;
        Ok(count)
    }
}

impl Seek for HttpSource {
    fn seek(&mut self, to: SeekFrom) -> io::Result<u64> {
        let target = match to {
            SeekFrom::Start(at) => Some(at),
            SeekFrom::End(delta) => self.shared.len.checked_add_signed(delta),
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
        Some(self.shared.len)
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

    #[test]
    fn the_window_runs_ahead_of_the_reader_and_forgets_behind_it() {
        let shared = Shared {
            url: String::new(),
            root: String::new(),
            len: CHUNK * 100,
            state: Mutex::new(State::default()),
            changed: Condvar::new(),
        };
        let mut state = State {
            want: 10,
            ..State::default()
        };
        for index in [0, 9, 10, 11, 10 + AHEAD] {
            state.chunks.insert(index, Vec::new());
        }
        evict(&mut state);
        assert_eq!(
            state.chunks.keys().copied().collect::<Vec<_>>(),
            [9, 10, 11]
        );
        assert_eq!(next_missing(&shared, &state), Some(12));
        state.want = 99;
        assert_eq!(next_missing(&shared, &state), Some(99));
        state.chunks.insert(99, Vec::new());
        assert_eq!(next_missing(&shared, &state), None);
    }
}
