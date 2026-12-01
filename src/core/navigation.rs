//! Pure chapter-navigation decisions (chapter boundary
//! advance). Positions are absolute inside the chapter's file; chapters of
//! multi-chapter files are spans `[start, end)`.

use std::time::Duration;

use crate::model::Chapter;

/// Where a skip lands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Jump {
    /// Stay in the current chapter and seek to this absolute position.
    Seek(Duration),
    /// Switch to the chapter at `index` and start at `position` (absolute).
    Chapter { index: usize, position: Duration },
    /// Past the end of the last chapter: finish the book.
    Finish,
}

/// With the carry-over into the previous chapter.
pub(crate) fn rewind(
    chapters: &[Chapter],
    index: usize,
    position: Duration,
    amount: Duration,
) -> Jump {
    let Some(chapter) = chapters.get(index) else {
        return Jump::Finish;
    };
    let relative = position.saturating_sub(chapter.start);
    if relative >= amount {
        return Jump::Seek(position - amount);
    }
    let Some(previous) = index.checked_sub(1).and_then(|i| chapters.get(i)) else {
        return Jump::Seek(chapter.start);
    };
    let carry = amount - relative;
    let target = previous.end().saturating_sub(carry).max(previous.start);
    Jump::Chapter {
        index: index - 1,
        position: target,
    }
}

/// With the intended carry-over `next.start + (rel + amount − length)`.
pub(crate) fn forward(
    chapters: &[Chapter],
    index: usize,
    position: Duration,
    amount: Duration,
) -> Jump {
    let Some(chapter) = chapters.get(index) else {
        return Jump::Finish;
    };
    let relative = position.saturating_sub(chapter.start);
    if relative + amount < chapter.length {
        return Jump::Seek(position + amount);
    }
    let Some(next) = chapters.get(index + 1) else {
        return Jump::Finish;
    };
    let carry = (relative + amount - chapter.length).min(next.length);
    Jump::Chapter {
        index: index + 1,
        position: next.start + carry,
    }
}

/// MPRIS `Seek`: a signed offset in microseconds, relative within the book.
pub(crate) fn seek_by(chapters: &[Chapter], index: usize, position: Duration, micros: i64) -> Jump {
    let amount = Duration::from_micros(micros.unsigned_abs());
    if micros < 0 {
        return rewind(chapters, index, position, amount);
    }
    forward(chapters, index, position, amount)
}

/// The chapter the engine position belongs to once it passed the
/// current chapter's end, if that chapter lives in the same file. `None`
/// means keep the current chapter (still inside, or wait for end of stream).
pub(crate) fn advance_in_file(
    chapters: &[Chapter],
    index: usize,
    position: Duration,
) -> Option<usize> {
    let current = chapters.get(index)?;
    let mut target = None;
    let mut last = current;
    for (i, next) in chapters.iter().enumerate().skip(index + 1) {
        if next.file_id != current.file_id || position < last.end() || last.length.is_zero() {
            break;
        }
        target = Some(i);
        last = next;
    }
    target
}

/// The position a chapter resumes from: its saved position when that lies
/// inside the chapter, otherwise its start.
pub(crate) fn resume_position(chapter: &Chapter) -> Duration {
    if chapter.position < chapter.start {
        return chapter.start;
    }
    if !chapter.length.is_zero() && chapter.position >= chapter.end() {
        return chapter.start;
    }
    chapter.position
}

/// Media time left in the chapter, converted to wall time at `speed`.
pub(crate) fn wall_time_left(chapter: &Chapter, position: Duration, speed: f32) -> Duration {
    let left = chapter.end().saturating_sub(position.max(chapter.start));
    left.div_f64(f64::from(speed.max(0.01)))
}

#[cfg(test)]
pub(crate) mod tests {
    use std::path::PathBuf;

    use super::*;
    use crate::model::{ChapterId, FileId};

    pub(crate) fn chapter(id: ChapterId, file_id: FileId, start: u64, length: u64) -> Chapter {
        Chapter {
            id,
            book_id: 1,
            name: String::new(),
            number: id as u32,
            disc: 1,
            file_id,
            path: PathBuf::from(format!("/nonexistent/{file_id}.mp3")),
            start: secs(start),
            length: secs(length),
            position: secs(start),
        }
    }

    fn secs(s: u64) -> Duration {
        Duration::from_secs(s)
    }

    /// Two chapters in file 1 ([0,100), [100,200)), then file 2 ([0,50)).
    fn book() -> Vec<Chapter> {
        vec![
            chapter(1, 1, 0, 100),
            chapter(2, 1, 100, 100),
            chapter(3, 2, 0, 50),
        ]
    }

    #[test]
    fn rewind_inside_chapter_seeks_back() {
        assert_eq!(
            rewind(&book(), 1, secs(150), secs(30)),
            Jump::Seek(secs(120))
        );
        assert_eq!(
            rewind(&book(), 1, secs(130), secs(30)),
            Jump::Seek(secs(100))
        );
    }

    #[test]
    fn rewind_carries_into_previous_chapter() {
        let jump = rewind(&book(), 2, secs(10), secs(30));
        assert_eq!(
            jump,
            Jump::Chapter {
                index: 1,
                position: secs(180)
            }
        );
        let jump = rewind(&book(), 1, secs(110), secs(30));
        assert_eq!(
            jump,
            Jump::Chapter {
                index: 0,
                position: secs(80)
            }
        );
    }

    #[test]
    fn rewind_carry_never_leaves_the_previous_chapter() {
        let jump = rewind(&book(), 2, secs(10), secs(500));
        assert_eq!(
            jump,
            Jump::Chapter {
                index: 1,
                position: secs(100)
            }
        );
    }

    #[test]
    fn rewind_in_first_chapter_stops_at_its_start() {
        assert_eq!(rewind(&book(), 0, secs(10), secs(30)), Jump::Seek(secs(0)));
    }

    #[test]
    fn forward_inside_chapter_seeks_ahead() {
        assert_eq!(
            forward(&book(), 1, secs(120), secs(30)),
            Jump::Seek(secs(150))
        );
    }

    #[test]
    fn forward_carries_into_next_chapter() {
        let jump = forward(&book(), 0, secs(90), secs(30));
        assert_eq!(
            jump,
            Jump::Chapter {
                index: 1,
                position: secs(120)
            }
        );
        let jump = forward(&book(), 1, secs(190), secs(30));
        assert_eq!(
            jump,
            Jump::Chapter {
                index: 2,
                position: secs(20)
            }
        );
    }

    #[test]
    fn forward_past_last_chapter_finishes() {
        assert_eq!(forward(&book(), 2, secs(40), secs(30)), Jump::Finish);
    }

    #[test]
    fn seek_by_uses_the_sign() {
        assert_eq!(
            seek_by(&book(), 1, secs(150), -30_000_000),
            Jump::Seek(secs(120))
        );
        assert_eq!(
            seek_by(&book(), 1, secs(150), 30_000_000),
            Jump::Seek(secs(180))
        );
    }

    #[test]
    fn advances_only_inside_the_same_file() {
        let chapters = book();
        assert_eq!(advance_in_file(&chapters, 0, secs(99)), None);
        assert_eq!(advance_in_file(&chapters, 0, secs(100)), Some(1));
        assert_eq!(advance_in_file(&chapters, 1, secs(201)), None);
    }

    #[test]
    fn advance_skips_several_chapters_at_once() {
        let chapters = vec![
            chapter(1, 1, 0, 10),
            chapter(2, 1, 10, 10),
            chapter(3, 1, 20, 10),
        ];
        assert_eq!(advance_in_file(&chapters, 0, secs(25)), Some(2));
    }

    #[test]
    fn resume_position_falls_back_to_start() {
        let mut c = chapter(2, 1, 100, 100);
        c.position = secs(150);
        assert_eq!(resume_position(&c), secs(150));
        c.position = secs(20);
        assert_eq!(resume_position(&c), secs(100));
        c.position = secs(200);
        assert_eq!(resume_position(&c), secs(100));
    }

    #[test]
    fn wall_time_left_divides_by_speed() {
        let c = chapter(2, 1, 100, 100);
        assert_eq!(wall_time_left(&c, secs(160), 2.0), secs(20));
        assert_eq!(wall_time_left(&c, secs(0), 1.0), secs(100));
    }
}
