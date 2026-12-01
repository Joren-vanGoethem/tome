//! Nero chapters (`moov/udta/chpl`) of MP4/M4A/M4B files.
//!
//! QuickTime chapter text tracks are not read (yet).

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::time::Duration;

use super::bytes::{be_u32, be_u64};
use super::chapters::ChapterMark;

const BOX_HEADER: usize = 8;
const LARGE_BOX_HEADER: usize = 16;
/// Refuse absurd `moov` sizes instead of allocating them.
const MAX_MOOV_BYTES: u64 = 256 * 1024 * 1024;
/// `chpl` start times count 100 ns units.
const CHPL_TICK_NS: u64 = 100;

/// Chapter marks of the file, `None` when it has no (readable) `chpl`.
pub fn read_chapters(path: &Path) -> Option<Vec<ChapterMark>> {
    let moov = File::open(path).and_then(read_moov);
    match moov {
        Ok(Some(moov)) => chpl_marks(&moov),
        Ok(None) => None,
        Err(e) => {
            log::warn!("cannot read MP4 boxes of {}: {e}", path.display());
            None
        }
    }
}

/// Payload of the top-level `moov` box, skipping over `mdat` and friends.
fn read_moov(mut reader: impl Read + Seek) -> io::Result<Option<Vec<u8>>> {
    let mut header = [0u8; LARGE_BOX_HEADER];
    loop {
        if read_full(&mut reader, &mut header[..BOX_HEADER])? < BOX_HEADER {
            return Ok(None);
        }
        let (size, header_len) = match be_u32(&header, 0).unwrap_or(0) {
            0 => return Ok(None),
            1 => {
                reader.read_exact(&mut header[BOX_HEADER..])?;
                (
                    be_u64(&header, BOX_HEADER).unwrap_or(0),
                    LARGE_BOX_HEADER as u64,
                )
            }
            small => (u64::from(small), BOX_HEADER as u64),
        };
        let payload = size
            .checked_sub(header_len)
            .ok_or_else(|| invalid("box size"))?;
        if &header[4..8] != b"moov" {
            let skip = i64::try_from(payload).map_err(|_| invalid("box size"))?;
            reader.seek(SeekFrom::Current(skip))?;
            continue;
        }
        if payload > MAX_MOOV_BYTES {
            return Err(invalid("moov box too large"));
        }
        let mut moov = Vec::new();
        reader.take(payload).read_to_end(&mut moov)?;
        return Ok(Some(moov));
    }
}

/// Like `read_exact`, but reports how much was read before EOF.
fn read_full(reader: &mut impl Read, buf: &mut [u8]) -> io::Result<usize> {
    let mut filled = 0;
    while filled < buf.len() {
        let n = reader.read(&mut buf[filled..])?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    Ok(filled)
}

fn invalid(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("invalid MP4: {what}"))
}

fn chpl_marks(moov: &[u8]) -> Option<Vec<ChapterMark>> {
    let udta = child_box(moov, b"udta")?;
    parse_chpl(child_box(udta, b"chpl")?)
}

/// Payload of the first direct child box of type `kind`.
fn child_box<'a>(data: &'a [u8], kind: &[u8; 4]) -> Option<&'a [u8]> {
    let mut at = 0;
    while at + BOX_HEADER <= data.len() {
        let (header_len, size) = match be_u32(data, at)? {
            0 => (BOX_HEADER, data.len() - at),
            1 => (
                LARGE_BOX_HEADER,
                usize::try_from(be_u64(data, at + BOX_HEADER)?).ok()?,
            ),
            small => (BOX_HEADER, small as usize),
        };
        let end = at
            .checked_add(size)
            .filter(|end| *end <= data.len() && size >= header_len)?;
        if &data[at + 4..at + 8] == kind {
            return Some(&data[at + header_len..end]);
        }
        at = end;
    }
    None
}

/// `version, flags[3], (v1: reserved[4]), count, { u64 start, u8 len, title }*`
fn parse_chpl(payload: &[u8]) -> Option<Vec<ChapterMark>> {
    let version = *payload.first()?;
    let mut at = if version >= 1 { 8 } else { 4 };
    let count = *payload.get(at)?;
    at += 1;
    let mut marks = Vec::with_capacity(usize::from(count));
    for _ in 0..count {
        let start = be_u64(payload, at)?;
        let len = usize::from(*payload.get(at + 8)?);
        let title = payload.get(at + 9..at + 9 + len)?;
        marks.push(ChapterMark {
            name: String::from_utf8_lossy(title).trim().to_string(),
            start: Duration::from_nanos(start.saturating_mul(CHPL_TICK_NS)),
            end: None,
            number: None,
        });
        at += 9 + len;
    }
    (!marks.is_empty()).then_some(marks)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn mp4_box(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
        let mut out = ((payload.len() + BOX_HEADER) as u32).to_be_bytes().to_vec();
        out.extend_from_slice(kind);
        out.extend_from_slice(payload);
        out
    }

    fn chpl(version: u8, chapters: &[(u64, &str)]) -> Vec<u8> {
        let mut payload = vec![version, 0, 0, 0];
        if version >= 1 {
            payload.extend_from_slice(&[0; 4]);
        }
        payload.push(chapters.len() as u8);
        for (start, title) in chapters {
            payload.extend_from_slice(&start.to_be_bytes());
            payload.push(title.len() as u8);
            payload.extend_from_slice(title.as_bytes());
        }
        mp4_box(b"chpl", &payload)
    }

    fn file_with(chpl_box: Vec<u8>) -> Vec<u8> {
        let mut file = mp4_box(b"ftyp", b"M4B \0\0\0\0");
        file.extend(mp4_box(b"mdat", &[0xAA; 64]));
        let udta = mp4_box(b"udta", &chpl_box);
        let mut moov_payload = mp4_box(b"mvhd", &[0; 20]);
        moov_payload.extend(udta);
        file.extend(mp4_box(b"moov", &moov_payload));
        file
    }

    #[test]
    fn finds_chpl_after_mdat() {
        for version in [0, 1] {
            let bytes = file_with(chpl(version, &[(0, "Intro"), (15_000_000, "Part 1")]));
            let moov = read_moov(Cursor::new(bytes)).unwrap().unwrap();
            let marks = chpl_marks(&moov).unwrap();
            assert_eq!(marks.len(), 2);
            assert_eq!(marks[1].name, "Part 1");
            assert_eq!(marks[1].start, Duration::from_millis(1500));
        }
    }

    #[test]
    fn missing_or_truncated_chpl_yields_none() {
        let moov = read_moov(Cursor::new(file_with(Vec::new())))
            .unwrap()
            .unwrap();
        assert_eq!(chpl_marks(&moov), None);
        let mut truncated = chpl(0, &[(0, "Intro")]);
        truncated.truncate(truncated.len() - 2);
        assert_eq!(parse_chpl(&truncated[BOX_HEADER..]), None);
        assert_eq!(
            read_moov(Cursor::new(mp4_box(b"ftyp", b"x"))).unwrap(),
            None
        );
    }
}
