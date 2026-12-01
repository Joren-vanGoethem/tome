//! ID3v2.3/2.4 `CHAP` frames with an embedded `TIT2` title.
//!
//! Lofty's generic tag drops chapter frames, so the leading ID3v2 tag is
//! parsed here; everything except `CHAP`/`TIT2` is skipped.

use std::borrow::Cow;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use super::bytes::be_u32;
use super::chapters::ChapterMark;

const HEADER_LEN: usize = 10;
const FRAME_HEADER_LEN: usize = 10;
const TAG_FLAG_UNSYNC: u8 = 0x80;
const TAG_FLAG_EXTENDED: u8 = 0x40;
const V4_FRAME_FLAG_UNSYNC: u16 = 0x0002;
const V4_FRAME_FLAG_LENGTH: u16 = 0x0001;
/// Four time/offset u32 values after the CHAP element id.
const CHAP_FIXED_LEN: usize = 16;

/// Chapter marks of the file, `None` without an ID3v2 tag or `CHAP` frames.
pub fn read_chapters(path: &Path) -> Option<Vec<ChapterMark>> {
    let mut file = File::open(path).ok()?;
    let mut header = [0u8; HEADER_LEN];
    file.read_exact(&mut header).ok()?;
    let size = tag_size(&header)?;
    let mut tag = header.to_vec();
    file.take(u64::from(size)).read_to_end(&mut tag).ok()?;
    parse_tag(&tag)
}

fn tag_size(header: &[u8]) -> Option<u32> {
    if header.get(..3)? != b"ID3" {
        return None;
    }
    Some(syncsafe(header.get(6..10)?))
}

fn syncsafe(bytes: &[u8]) -> u32 {
    bytes
        .iter()
        .fold(0, |acc, b| (acc << 7) | u32::from(b & 0x7f))
}

/// Parses a whole tag (header included).
fn parse_tag(tag: &[u8]) -> Option<Vec<ChapterMark>> {
    let size = usize::try_from(tag_size(tag)?).ok()?;
    let (version, flags) = (*tag.get(3)?, *tag.get(5)?);
    if !(3..=4).contains(&version) {
        return None;
    }
    let body = tag.get(HEADER_LEN..)?;
    let body = &body[..size.min(body.len())];
    let body = if flags & TAG_FLAG_UNSYNC != 0 && version == 3 {
        Cow::Owned(remove_unsync(body))
    } else {
        Cow::Borrowed(body)
    };
    let frames_data = skip_extended_header(&body, flags, version)?;
    let marks: Vec<ChapterMark> = frames(frames_data, version)
        .iter()
        .filter(|frame| &frame.id == b"CHAP")
        .filter_map(|frame| chap_mark(&frame.content, version))
        .collect();
    (!marks.is_empty()).then_some(marks)
}

fn skip_extended_header(body: &[u8], flags: u8, version: u8) -> Option<&[u8]> {
    if flags & TAG_FLAG_EXTENDED == 0 {
        return Some(body);
    }
    let len = match version {
        3 => be_u32(body, 0)? as usize + 4,
        _ => syncsafe(body.get(..4)?) as usize,
    };
    body.get(len..)
}

struct Frame<'a> {
    id: [u8; 4],
    content: Cow<'a, [u8]>,
}

fn frames(data: &[u8], version: u8) -> Vec<Frame<'_>> {
    let mut result = Vec::new();
    let mut at = 0;
    while let Some((frame, next)) = frame_at(data, at, version) {
        result.push(frame);
        at = next;
    }
    result
}

/// The frame starting at `at` and the offset after it; `None` at padding
/// or truncated data.
fn frame_at(data: &[u8], at: usize, version: u8) -> Option<(Frame<'_>, usize)> {
    let header = data.get(at..at + FRAME_HEADER_LEN)?;
    if header[0] == 0 {
        return None;
    }
    let size = match version {
        4 => syncsafe(&header[4..8]),
        _ => be_u32(header, 4)?,
    } as usize;
    let flags = u16::from_be_bytes([header[8], header[9]]);
    let start = at + FRAME_HEADER_LEN;
    let raw = data.get(start..start.checked_add(size)?)?;
    let id = header[..4].try_into().ok()?;
    let content = frame_content(raw, version, flags)?;
    Some((Frame { id, content }, start + size))
}

fn frame_content(raw: &[u8], version: u8, flags: u16) -> Option<Cow<'_, [u8]>> {
    if version != 4 {
        return Some(Cow::Borrowed(raw));
    }
    let raw = if flags & V4_FRAME_FLAG_LENGTH != 0 {
        raw.get(4..)?
    } else {
        raw
    };
    if flags & V4_FRAME_FLAG_UNSYNC != 0 {
        return Some(Cow::Owned(remove_unsync(raw)));
    }
    Some(Cow::Borrowed(raw))
}

/// Undoes unsynchronisation: `FF 00` ⇒ `FF`.
fn remove_unsync(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut previous_ff = false;
    for &byte in data {
        if !(previous_ff && byte == 0) {
            out.push(byte);
        }
        previous_ff = byte == 0xff;
    }
    out
}

/// `element id \0, start ms, end ms, start offset, end offset, sub-frames`.
fn chap_mark(content: &[u8], version: u8) -> Option<ChapterMark> {
    let times = content.iter().position(|b| *b == 0)? + 1;
    let start = be_u32(content, times)?;
    let end = be_u32(content, times + 4)?;
    let sub_frames = content.get(times + CHAP_FIXED_LEN..)?;
    let name = frames(sub_frames, version)
        .iter()
        .find(|frame| &frame.id == b"TIT2")
        .map(|frame| decode_text(&frame.content))
        .unwrap_or_default();
    Some(ChapterMark {
        name,
        start: Duration::from_millis(u64::from(start)),
        end: Some(Duration::from_millis(u64::from(end))),
        number: None,
    })
}

/// Text frame: encoding byte + text; the first value up to a NUL.
fn decode_text(content: &[u8]) -> String {
    let Some((&encoding, text)) = content.split_first() else {
        return String::new();
    };
    let decoded = match encoding {
        0 => text
            .iter()
            .take_while(|b| **b != 0)
            .map(|&b| char::from(b))
            .collect(),
        1 => decode_utf16_bom(text),
        2 => decode_utf16(text, true),
        _ => {
            String::from_utf8_lossy(text.split(|b| *b == 0).next().unwrap_or_default()).into_owned()
        }
    };
    decoded.trim().to_string()
}

fn decode_utf16_bom(text: &[u8]) -> String {
    match text {
        [0xff, 0xfe, rest @ ..] => decode_utf16(rest, false),
        [0xfe, 0xff, rest @ ..] => decode_utf16(rest, true),
        _ => decode_utf16(text, false),
    }
}

fn decode_utf16(text: &[u8], big_endian: bool) -> String {
    let units: Vec<u16> = text
        .as_chunks::<2>()
        .0
        .iter()
        .map(|pair| {
            if big_endian {
                u16::from_be_bytes(*pair)
            } else {
                u16::from_le_bytes(*pair)
            }
        })
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn size_bytes(size: usize, version: u8) -> [u8; 4] {
        if version == 3 {
            return (size as u32).to_be_bytes();
        }
        let s = size as u32;
        [
            (s >> 21) as u8 & 0x7f,
            (s >> 14) as u8 & 0x7f,
            (s >> 7) as u8 & 0x7f,
            s as u8 & 0x7f,
        ]
    }

    fn frame(id: &[u8; 4], content: &[u8], version: u8) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend_from_slice(&size_bytes(content.len(), version));
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(content);
        out
    }

    fn chap(id: &str, start: u32, end: u32, title: Option<&[u8]>, version: u8) -> Vec<u8> {
        let mut content = id.as_bytes().to_vec();
        content.push(0);
        for value in [start, end, u32::MAX, u32::MAX] {
            content.extend_from_slice(&value.to_be_bytes());
        }
        if let Some(title) = title {
            content.extend(frame(b"TIT2", title, version));
        }
        frame(b"CHAP", &content, version)
    }

    fn tag(frames: Vec<Vec<u8>>, version: u8) -> Vec<u8> {
        let mut body: Vec<u8> = frames.concat();
        body.extend_from_slice(&[0; 16]);
        let mut out = vec![b'I', b'D', b'3', version, 0, 0];
        out.extend_from_slice(&size_bytes(body.len(), 4));
        out.extend(body);
        out
    }

    #[test]
    fn reads_chap_frames_with_titles() {
        for version in [3, 4] {
            let utf16 = [1, 0xff, 0xfe, b'T', 0, b'w', 0, b'o', 0, 0, 0];
            let bytes = tag(
                vec![
                    frame(b"TALB", b"\x03Book", version),
                    chap("ch1", 5000, 9000, Some(&utf16), version),
                    chap("ch0", 0, 5000, Some(b"\x03One\0"), version),
                    chap("ch2", 9000, 12000, None, version),
                ],
                version,
            );
            let marks = parse_tag(&bytes).unwrap();
            let names: Vec<_> = marks.iter().map(|m| m.name.as_str()).collect();
            assert_eq!(names, ["Two", "One", ""]);
            assert_eq!(marks[0].start, Duration::from_secs(5));
            assert_eq!(marks[0].end, Some(Duration::from_secs(9)));
        }
    }

    #[test]
    fn tags_without_chapters_yield_none() {
        assert_eq!(
            parse_tag(&tag(vec![frame(b"TIT2", b"\x00Title", 3)], 3)),
            None
        );
        assert_eq!(parse_tag(b"not a tag at all"), None);
    }

    #[test]
    fn text_encodings_decode() {
        assert_eq!(decode_text(b"\x00caf\xe9"), "café");
        assert_eq!(decode_text(&[2, 0, b'A', 0, b'B']), "AB");
        assert_eq!(remove_unsync(&[0xff, 0x00, 0xe0, 0x00]), [0xff, 0xe0, 0x00]);
    }
}
