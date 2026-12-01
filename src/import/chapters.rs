//! Turning embedded chapter marks into chapters, plus the
//! Vorbis-comment chapter convention.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::model::ImportedChapter;

/// One embedded chapter as a container describes it.
#[derive(Debug, Clone, PartialEq)]
pub struct ChapterMark {
    pub name: String,
    pub start: Duration,
    /// Explicit end (ID3 `CHAP`); otherwise the next mark's start.
    pub end: Option<Duration>,
    /// Explicit number (Vorbis `CHAPTERxxx` ⇒ xxx + 1); otherwise index + 1.
    pub number: Option<u32>,
}

/// Sorted by start; each chapter lasts until its end or the next start, the
/// last one until the end of the file.
pub fn chapters_from_marks(
    mut marks: Vec<ChapterMark>,
    duration: Duration,
) -> Vec<ImportedChapter> {
    marks.sort_by_key(|mark| mark.start);
    let next_starts: Vec<Duration> = marks.iter().skip(1).map(|mark| mark.start).collect();
    marks
        .into_iter()
        .enumerate()
        .map(|(index, mark)| {
            let end = next_starts
                .get(index)
                .map_or(duration, |next| mark.end.unwrap_or(*next));
            ImportedChapter {
                name: mark.name,
                number: mark.number.unwrap_or(index as u32 + 1),
                start: mark.start,
                length: end.saturating_sub(mark.start),
            }
        })
        .collect()
}

/// The whole file is one chapter.
pub fn single_chapter(name: String, number: u32, duration: Duration) -> Vec<ImportedChapter> {
    vec![ImportedChapter {
        name,
        number,
        start: Duration::ZERO,
        length: duration,
    }]
}

/// `CHAPTERxxx=HH:MM:SS.sss` + `CHAPTERxxxNAME=…`. `None` when there
/// are no chapter comments or any chapter lacks its name or a valid time.
pub fn vorbis_marks<'a>(
    comments: impl Iterator<Item = (&'a str, &'a str)>,
) -> Option<Vec<ChapterMark>> {
    let mut starts = BTreeMap::new();
    let mut names = BTreeMap::new();
    for (key, value) in comments {
        match chapter_key(key) {
            Some((index, true)) => {
                names.insert(index, value.trim().to_string());
            }
            Some((index, false)) => {
                starts.insert(index, parse_timestamp(value));
            }
            None => {}
        }
    }
    if starts.is_empty() || !starts.keys().eq(names.keys()) {
        return None;
    }
    starts
        .into_iter()
        .zip(names.into_values())
        .map(|((index, start), name)| {
            Some(ChapterMark {
                name,
                start: start?,
                end: None,
                number: Some(index + 1),
            })
        })
        .collect()
}

/// `CHAPTER001` ⇒ (1, false), `chapter001name` ⇒ (1, true).
fn chapter_key(key: &str) -> Option<(u32, bool)> {
    const PREFIX: &str = "CHAPTER";
    const NAME_SUFFIX: &str = "NAME";
    let upper = key.to_ascii_uppercase();
    let rest = upper.strip_prefix(PREFIX)?;
    let (digits, is_name) = match upper.len() {
        10 => (rest, false),
        14 => (rest.strip_suffix(NAME_SUFFIX)?, true),
        _ => return None,
    };
    if digits.len() != 3 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    Some((digits.parse().ok()?, is_name))
}

/// `HH:MM:SS.sss` ⇒ h·3600 + m·60 + s.
fn parse_timestamp(value: &str) -> Option<Duration> {
    let mut parts = value.trim().split(':');
    let (hours, minutes, seconds) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let whole = hours.parse::<u64>().ok()? * 3600 + minutes.parse::<u64>().ok()? * 60;
    let seconds = seconds
        .parse::<f64>()
        .ok()
        .filter(|s| s.is_finite() && *s >= 0.0)?;
    Some(Duration::from_secs(whole) + Duration::from_secs_f64(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mark(name: &str, start: u64) -> ChapterMark {
        ChapterMark {
            name: name.into(),
            start: Duration::from_secs(start),
            end: None,
            number: None,
        }
    }

    #[test]
    fn marks_become_chapters_with_lengths_from_the_next_start() {
        let chapters = chapters_from_marks(
            vec![mark("testa", 1), mark("test", 0)],
            Duration::from_secs(10),
        );
        let summary: Vec<_> = chapters
            .iter()
            .map(|c| {
                (
                    c.name.as_str(),
                    c.number,
                    c.start.as_secs(),
                    c.length.as_secs(),
                )
            })
            .collect();
        assert_eq!(summary, [("test", 1, 0, 1), ("testa", 2, 1, 9)]);
    }

    #[test]
    fn explicit_end_is_used_except_for_the_last_chapter() {
        let mut first = mark("a", 0);
        first.end = Some(Duration::from_secs(3));
        let mut last = mark("b", 5);
        last.end = Some(Duration::from_secs(6));
        let chapters = chapters_from_marks(vec![first, last], Duration::from_secs(20));
        assert_eq!(chapters[0].length, Duration::from_secs(3));
        assert_eq!(chapters[1].length, Duration::from_secs(15));
    }

    #[test]
    fn vorbis_comments_yield_numbered_chapters() {
        let comments = [
            ("CHAPTER000", "00:00:00.000"),
            ("chapter000name", " Intro "),
            ("CHAPTER001", "01:02:03.500"),
            ("CHAPTER001NAME", "Main"),
            ("ARTIST", "x"),
        ];
        let marks = vorbis_marks(comments.into_iter()).unwrap();
        assert_eq!(marks[0].name, "Intro");
        assert_eq!(marks[0].number, Some(1));
        assert_eq!(marks[1].start, Duration::from_millis(3_723_500));
        assert_eq!(marks[1].number, Some(2));
    }

    #[test]
    fn vorbis_chapters_need_both_name_and_time() {
        let missing_name = [
            ("CHAPTER000", "00:00:00.000"),
            ("CHAPTER001", "00:01:00.000"),
            ("CHAPTER000NAME", "a"),
        ];
        assert_eq!(vorbis_marks(missing_name.into_iter()), None);
        let bad_time = [("CHAPTER000", "soon"), ("CHAPTER000NAME", "a")];
        assert_eq!(vorbis_marks(bad_time.into_iter()), None);
        assert_eq!(
            vorbis_marks([("CHAPTER0001", "00:00:00")].into_iter()),
            None
        );
    }
}
