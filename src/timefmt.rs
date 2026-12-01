//! Pure formatting rules; the single home for clock formatting.

use std::cmp::Ordering;
use std::time::Duration;

const SECS_PER_MINUTE: u64 = 60;
const SECS_PER_HOUR: u64 = 3600;
const SECS_PER_DAY: i64 = 86_400;
/// Separators between several names in one author/reader string.
const NAME_SEPARATORS: [char; 4] = [',', ';', '/', '&'];

/// Clock format; `max` sets the hour width reference (intended use:
/// the real duration). Values truncate.
pub fn clock(value: Duration, max: Option<Duration>, include_seconds: bool) -> String {
    let total = value.as_secs();
    let (hours, minutes, seconds) = split_hms(total);
    let reference_hours = max.map_or(hours, |m| m.as_secs() / SECS_PER_HOUR);
    let mut text = hours_minutes(hours, minutes, reference_hours);
    if include_seconds {
        text.push_str(&format!(":{seconds:02}"));
    }
    text
}

fn hours_minutes(hours: u64, minutes: u64, reference_hours: u64) -> String {
    if reference_hours >= 10 {
        return format!("{hours:02}:{minutes:02}");
    }
    if reference_hours >= 1 {
        return format!("{hours}:{minutes:02}");
    }
    format!("{minutes:02}")
}

fn split_hms(total_secs: u64) -> (u64, u64, u64) {
    let hours = total_secs / SECS_PER_HOUR;
    let minutes = (total_secs % SECS_PER_HOUR) / SECS_PER_MINUTE;
    (hours, minutes, total_secs % SECS_PER_MINUTE)
}

/// Spoken duration, e.g. "1 hour 1 minute", "finished".
pub fn human(value: Duration) -> String {
    let (hours, minutes, seconds) = split_hms(value.as_secs());
    if hours > 0 && minutes > 0 {
        return format!("{} {}", plural(hours, "hour"), plural(minutes, "minute"));
    }
    if hours > 0 {
        return plural(hours, "hour");
    }
    if minutes > 0 {
        return plural(minutes, "minute");
    }
    if seconds > 0 {
        return plural(seconds, "second");
    }
    "finished".to_string()
}

/// "1 hour", "2 hours".
fn plural(count: u64, unit: &str) -> String {
    if count == 1 {
        return format!("{count} {unit}");
    }
    format!("{count} {unit}s")
}

/// Spoken minutes, e.g. "1 hour 30 minutes".
pub fn human_minutes(minutes: u32) -> String {
    human(Duration::from_secs(u64::from(minutes) * SECS_PER_MINUTE))
}

/// "today", "3 days ago", … using calendar days between `unix_secs` and `now_unix`.
///
/// Days are counted in UTC: the crate has no time-zone database, so around
/// local midnight the result can be one day off from local calendar days.
pub fn date_delta(unix_secs: i64, now_unix: i64) -> String {
    if unix_secs < 1 {
        return "never".to_string();
    }
    let days = now_unix.div_euclid(SECS_PER_DAY) - unix_secs.div_euclid(SECS_PER_DAY);
    days_ago(days)
}

fn days_ago(days: i64) -> String {
    let weeks = days / 7;
    let months = days / 30;
    let years = months / 12;
    if days < 1 {
        return "today".to_string();
    }
    if days < 2 {
        return "yesterday".to_string();
    }
    if days < 7 {
        return format!("{days} days ago");
    }
    if weeks < 5 {
        return format!("{} ago", plural(weeks.unsigned_abs(), "week"));
    }
    if months < 12 {
        return format!("{} ago", plural(months.unsigned_abs(), "month"));
    }
    format!("{} ago", plural(years.unsigned_abs(), "year"))
}

/// Speed label, e.g. "1.0 x", widened to two decimals so 5 % steps
/// stay distinct: "0.95 x".
pub fn speed_label(speed: f32) -> String {
    let two = format!("{speed:.2}");
    let shown = two.strip_suffix('0').unwrap_or(&two);
    format!("{shown} x")
}

/// Splits "a; b/c&d,e" into trimmed, non-empty names.
pub fn split_names(value: &str) -> Vec<String> {
    value
        .split(NAME_SEPARATORS)
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_string)
        .collect()
}

/// Natural ordering: digit runs compare as integers, text lower-cased.
///
/// Both strings are split into
/// alternating text / number pieces that always start with text, so pieces
/// at the same index are always of the same kind.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (left, right) = (natural_pieces(a), natural_pieces(b));
    for (index, (x, y)) in left.iter().zip(right.iter()).enumerate() {
        let order = compare_piece(x, y, index % 2 == 1);
        if order != Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len())
}

fn compare_piece(a: &str, b: &str, numeric: bool) -> Ordering {
    if !numeric {
        return a.to_lowercase().cmp(&b.to_lowercase());
    }
    let (a, b) = (a.trim_start_matches('0'), b.trim_start_matches('0'));
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// "ab12cd" → ["ab", "12", "cd"]; "12" → ["", "12", ""].
fn natural_pieces(value: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let mut start = 0;
    let mut in_digits = false;
    for (index, ch) in value.char_indices() {
        if ch.is_ascii_digit() != in_digits {
            pieces.push(&value[start..index]);
            start = index;
            in_digits = !in_digits;
        }
    }
    pieces.push(&value[start..]);
    if in_digits {
        pieces.push("");
    }
    pieces
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(value: f64) -> Duration {
        Duration::from_secs_f64(value)
    }

    #[test]
    fn clock_matches_spec_table() {
        assert_eq!(clock(secs(0.0), None, true), "00:00");
        assert_eq!(clock(secs(59.9), None, true), "00:59");
        assert_eq!(clock(secs(61.0), None, true), "01:01");
        assert_eq!(clock(secs(3599.0), None, true), "59:59");
        assert_eq!(clock(secs(3661.0), None, true), "1:01:01");
        assert_eq!(clock(secs(36000.0), None, true), "10:00:00");
        assert_eq!(clock(secs(61.0), Some(secs(3600.0)), true), "0:01:01");
        assert_eq!(clock(secs(61.0), Some(secs(36000.0)), true), "00:01:01");
        assert_eq!(clock(secs(61.0), None, false), "01");
    }

    #[test]
    fn seconds_to_time_example() {
        assert_eq!(clock(secs(1200.0), None, true), "20:00");
    }

    #[test]
    fn human_matches_spec_examples() {
        let cases = [
            (3660, "1 hour 1 minute"),
            (7200, "2 hours"),
            (7230, "2 hours"),
            (2700, "45 minutes"),
            (21, "21 seconds"),
            (1, "1 second"),
            (0, "finished"),
        ];
        for (value, expected) in cases {
            assert_eq!(human(Duration::from_secs(value)), expected, "{value}");
        }
    }

    #[test]
    fn human_minutes_matches_spec_examples() {
        assert_eq!(human_minutes(5), "5 minutes");
        assert_eq!(human_minutes(60), "1 hour");
        assert_eq!(human_minutes(90), "1 hour 30 minutes");
    }

    #[test]
    fn date_delta_matches_spec_examples() {
        let now = 1_800_000_000;
        assert_eq!(date_delta(0, now), "never");
        let cases = [
            (0, "today"),
            (1, "yesterday"),
            (6, "6 days ago"),
            (7, "1 week ago"),
            (34, "4 weeks ago"),
            (35, "1 month ago"),
            (359, "11 months ago"),
            (360, "1 year ago"),
            (730, "2 years ago"),
        ];
        for (days, expected) in cases {
            assert_eq!(
                date_delta(now - days * SECS_PER_DAY, now),
                expected,
                "{days}"
            );
        }
    }

    #[test]
    fn speed_label_keeps_five_percent_steps_apart() {
        assert_eq!(speed_label(1.0), "1.0 x");
        assert_eq!(speed_label(1.2), "1.2 x");
        assert_eq!(speed_label(0.5), "0.5 x");
        assert_eq!(speed_label(0.85), "0.85 x");
        assert_eq!(speed_label(0.9), "0.9 x");
        assert_eq!(speed_label(0.95), "0.95 x");
    }

    #[test]
    fn split_names_splits_on_all_separators() {
        assert_eq!(
            split_names("This/is&a,test;splitting"),
            ["This", "is", "a", "test", "splitting"]
        );
        assert_eq!(
            split_names("J. R. R. Tolkien;  ; x"),
            ["J. R. R. Tolkien", "x"]
        );
    }

    #[test]
    fn natural_cmp_orders_numbers_numerically() {
        let mut names = vec![
            "Chapter 10",
            "chapter 2",
            "Chapter 1",
            "Chapter 02b",
            "intro",
        ];
        names.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(
            names,
            [
                "Chapter 1",
                "chapter 2",
                "Chapter 02b",
                "Chapter 10",
                "intro"
            ]
        );
        assert_eq!(natural_cmp("1", "a"), Ordering::Less);
        assert_eq!(natural_cmp("ABC", "abc"), Ordering::Equal);
        assert_eq!(
            natural_cmp("track 99999999999999999999", "track 100000000000000000000"),
            Ordering::Less
        );
    }
}
