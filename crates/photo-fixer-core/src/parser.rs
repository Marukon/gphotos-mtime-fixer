use std::path::Path;
use std::sync::OnceLock;

use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc};
use regex::Regex;

use crate::types::{InferredTime, TimeSource};

/// Minimum valid year for photo/video timestamps.
pub const MIN_VALID_YEAR: i32 = 1990;

/// Maximum valid year (current local year + 1 to accommodate clock/timezone skew).
pub fn max_valid_year() -> i32 {
    Local::now().year() + 1
}

/// Validates calendar components and enforces the `[1990, current_year + 1]` sanity range.
pub fn build_validated_local_datetime(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Option<DateTime<Local>> {
    if year < MIN_VALID_YEAR || year > max_valid_year() {
        return None;
    }
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    let time = NaiveTime::from_hms_opt(hour, minute, second)?;
    let naive = NaiveDateTime::new(date, time);
    local_from_naive(naive)
}

/// Validates a UTC calendar datetime and converts it to the system local timezone.
pub fn build_validated_utc_to_local(
    year: i32,
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
    second: u32,
) -> Option<DateTime<Local>> {
    if year < MIN_VALID_YEAR || year > max_valid_year() {
        return None;
    }
    let date = NaiveDate::from_ymd_opt(year, month, day)?;
    let time = NaiveTime::from_hms_opt(hour, minute, second)?;
    let naive = NaiveDateTime::new(date, time);
    let utc_dt = Utc.from_utc_datetime(&naive);
    Some(utc_dt.with_timezone(&Local))
}

/// Validates a Unix timestamp in seconds and converts it to local time.
pub fn validated_local_from_unix_secs(secs: i64) -> Option<DateTime<Local>> {
    if secs <= 0 {
        return None;
    }
    let utc = DateTime::<Utc>::from_timestamp(secs, 0)?;
    let local = utc.with_timezone(&Local);
    let year = local.year();
    if year < MIN_VALID_YEAR || year > max_valid_year() {
        return None;
    }
    Some(local)
}

/// Validates a Unix timestamp in milliseconds and converts it to local time.
/// Uses the first 10 digits (seconds) and preserves millisecond precision.
pub fn validated_local_from_unix_millis(millis: i64) -> Option<DateTime<Local>> {
    if millis <= 0 {
        return None;
    }
    let utc = DateTime::<Utc>::from_timestamp_millis(millis)?;
    let local = utc.with_timezone(&Local);
    let year = local.year();
    if year < MIN_VALID_YEAR || year > max_valid_year() {
        return None;
    }
    Some(local)
}

/// Converts a `NaiveDateTime` to `DateTime<Local>`, resolving DST ambiguity safely.
pub fn local_from_naive(naive: NaiveDateTime) -> Option<DateTime<Local>> {
    match Local.from_local_datetime(&naive) {
        chrono::LocalResult::Single(dt) => Some(dt),
        chrono::LocalResult::Ambiguous(earliest, _) => Some(earliest),
        chrono::LocalResult::None => {
            // Spring-forward gap: nudge by +1 hour to land on valid local time.
            let nudged = naive + chrono::Duration::hours(1);
            Local.from_local_datetime(&nudged).earliest()
        }
    }
}

fn file_stem_str(filename: &str) -> &str {
    // Handle both `/` and `\` separators cleanly across platforms.
    let base = filename.rsplit(['/', '\\']).next().unwrap_or(filename);
    Path::new(base)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(base)
}

/// Matches the 5 high-confidence known filename formats (case-insensitive extensions & prefixes).
///
/// Supported known rules:
/// 1. `IMG20260423115523.jpg` / `IMG20261230202111.JPG` (`IMG` + 14 digits `YYYYMMDDHHMMSS`)
/// 2. `VID20261016194259.mp4` (`VID` + 14 digits `YYYYMMDDHHMMSS`)
/// 3. `IMG_20260506_185316.jpg` (`IMG_YYYYMMDD_HHMMSS` / `VID_YYYYMMDD_HHMMSS`)
/// 4. `Screenshot_2026-05-31-18-52-08-05_e39d2c7de19156b0683cd93e8735f348.jpg` (`Screenshot_YYYY-MM-DD-HH-MM-SS`)
/// 5. `Mmexport1776262106957.jpg` / `mmexport1776262106957.jpg` (`mmexport` + 13-digit Unix ms)
pub fn parse_known_filename(filename: &str) -> Option<InferredTime> {
    static RE_IMG_14: OnceLock<Regex> = OnceLock::new();
    static RE_VID_14: OnceLock<Regex> = OnceLock::new();
    static RE_IMG_UNDERSCORE: OnceLock<Regex> = OnceLock::new();
    static RE_SCREENSHOT: OnceLock<Regex> = OnceLock::new();
    static RE_MMEXPORT: OnceLock<Regex> = OnceLock::new();

    let stem = file_stem_str(filename);

    // Rule 1: IMG20260423115523.jpg / IMG20261230202111.JPG
    let re_img_14 = RE_IMG_14.get_or_init(|| {
        Regex::new(r"(?i)^IMG(\d{4})(\d{2})(\d{2})(\d{2})(\d{2})(\d{2})(?:[^0-9]|$)").unwrap()
    });
    if let Some(caps) = re_img_14.captures(stem) {
        if let Some(dt) = parse_ymdhms_caps(&caps, false) {
            return Some(InferredTime {
                datetime: dt,
                source: TimeSource::KnownFilename,
                detail: "文件名规则: IMG+14位时间".to_string(),
            });
        }
    }

    // Rule 2: VID20261016194259.mp4
    let re_vid_14 = RE_VID_14.get_or_init(|| {
        Regex::new(r"(?i)^VID(\d{4})(\d{2})(\d{2})(\d{2})(\d{2})(\d{2})(?:[^0-9]|$)").unwrap()
    });
    if let Some(caps) = re_vid_14.captures(stem) {
        if let Some(dt) = parse_ymdhms_caps(&caps, false) {
            return Some(InferredTime {
                datetime: dt,
                source: TimeSource::KnownFilename,
                detail: "文件名规则: VID+14位时间".to_string(),
            });
        }
    }

    // Rule 3: IMG_20260506_185316.jpg (also VID_YYYYMMDD_HHMMSS / MVIMG_YYYYMMDD_HHMMSS)
    let re_img_u = RE_IMG_UNDERSCORE.get_or_init(|| {
        Regex::new(r"(?i)^(?:IMG|VID|MVIMG)_(\d{4})(\d{2})(\d{2})_(\d{2})(\d{2})(\d{2})(?:[^0-9]|$)")
            .unwrap()
    });
    if let Some(caps) = re_img_u.captures(stem) {
        if let Some(dt) = parse_ymdhms_caps(&caps, false) {
            return Some(InferredTime {
                datetime: dt,
                source: TimeSource::KnownFilename,
                detail: "文件名规则: IMG_YYYYMMDD_HHMMSS".to_string(),
            });
        }
    }

    // Rule 4: Screenshot_2026-05-31-18-52-08-05_e39d2c7de19156b0683cd93e8735f348.jpg
    let re_screenshot = RE_SCREENSHOT.get_or_init(|| {
        Regex::new(r"(?i)^Screenshot[_-](\d{4})-(\d{2})-(\d{2})-(\d{2})-(\d{2})-(\d{2})(?:[^0-9]|$)")
            .unwrap()
    });
    if let Some(caps) = re_screenshot.captures(stem) {
        if let Some(dt) = parse_ymdhms_caps(&caps, false) {
            return Some(InferredTime {
                datetime: dt,
                source: TimeSource::KnownFilename,
                detail: "文件名规则: Screenshot 时间".to_string(),
            });
        }
    }

    // Rule 5: Mmexport1776262106957.jpg / mmexport1776262106957.jpg
    let re_mmexport = RE_MMEXPORT.get_or_init(|| {
        Regex::new(r"(?i)^mmexport(\d{13})(?:[^0-9]|$)").unwrap()
    });
    if let Some(caps) = re_mmexport.captures(stem) {
        if let Ok(millis) = caps[1].parse::<i64>() {
            if let Some(dt) = validated_local_from_unix_millis(millis) {
                return Some(InferredTime {
                    datetime: dt,
                    source: TimeSource::KnownFilename,
                    detail: "文件名规则: mmexport 13位毫秒时间戳".to_string(),
                });
            }
        }
    }

    None
}

/// Generic heuristic filename parser (fallback when known rules & metadata did not match).
///
/// Handles formats such as `PXL_YYYYMMDD_HHMMSS...`, `wx_camera_1776262106957`,
/// `2026-05-06_18-53-16`, `20260506_185316`, pure `YYYYMMDDHHMMSS`, or standalone
/// 13-digit ms / 10-digit s Unix timestamps with strict hash-collision protection.
pub fn parse_generic_filename(filename: &str) -> Option<InferredTime> {
    static RE_PXL: OnceLock<Regex> = OnceLock::new();
    static RE_SEP_DATETIME: OnceLock<Regex> = OnceLock::new();
    static RE_COMPACT_SPLIT: OnceLock<Regex> = OnceLock::new();
    static RE_COMPACT_14: OnceLock<Regex> = OnceLock::new();
    static RE_UNIX_13: OnceLock<Regex> = OnceLock::new();
    static RE_UNIX_10: OnceLock<Regex> = OnceLock::new();

    let stem = file_stem_str(filename);

    // 1. Google Pixel PXL_YYYYMMDD_HHMMSS (stored in UTC by Google Camera)
    let re_pxl = RE_PXL.get_or_init(|| {
        Regex::new(r"(?i)^PXL_(\d{4})(\d{2})(\d{2})_(\d{2})(\d{2})(\d{2})").unwrap()
    });
    if let Some(caps) = re_pxl.captures(stem) {
        if let Some(dt) = parse_ymdhms_caps(&caps, true) {
            return Some(InferredTime {
                datetime: dt,
                source: TimeSource::GenericFilename,
                detail: "通用推理: PXL (UTC→本地)".to_string(),
            });
        }
    }

    // 2. Separated full datetime: YYYY-MM-DD_HH-MM-SS / YYYY.MM.DD HH.MM.SS / YYYY_MM_DD_HH_MM_SS
    let re_sep = RE_SEP_DATETIME.get_or_init(|| {
        Regex::new(
            r"(?:^|[^0-9])(\d{4})[-_.年](\d{2})[-_.月](\d{2})[日]?[-_ T.](\d{2})[-_.:时](\d{2})[-_.:分](\d{2})(?:$|[^0-9])",
        )
        .unwrap()
    });
    for caps in re_sep.captures_iter(stem) {
        if let Some(dt) = parse_ymdhms_caps(&caps, false) {
            return Some(InferredTime {
                datetime: dt,
                source: TimeSource::GenericFilename,
                detail: "通用推理: 分隔日期时间".to_string(),
            });
        }
    }

    // 3. YYYYMMDD<sep>HHMMSS (e.g. 20260506_185316, photo-20260506-185316)
    let re_split = RE_COMPACT_SPLIT.get_or_init(|| {
        Regex::new(r"(?:^|[^0-9])(\d{4})(\d{2})(\d{2})[-_ T](\d{2})(\d{2})(\d{2})(?:$|[^0-9])")
            .unwrap()
    });
    for caps in re_split.captures_iter(stem) {
        if let Some(dt) = parse_ymdhms_caps(&caps, false) {
            return Some(InferredTime {
                datetime: dt,
                source: TimeSource::GenericFilename,
                detail: "通用推理: YYYYMMDD_HHMMSS".to_string(),
            });
        }
    }

    // 4. Compact 14-digit YYYYMMDDHHMMSS (guarded against hex hash substrings)
    let re_14 = RE_COMPACT_14.get_or_init(|| {
        Regex::new(r"(\d{4})(\d{2})(\d{2})(\d{2})(\d{2})(\d{2})").unwrap()
    });
    for caps in re_14.captures_iter(stem) {
        let m = caps.get(0).unwrap();
        if is_surrounded_by_digits(stem, m.start(), m.end())
            || is_inside_hex_hash(stem, m.start(), m.end())
        {
            continue;
        }
        if let Some(dt) = parse_ymdhms_caps(&caps, false) {
            return Some(InferredTime {
                datetime: dt,
                source: TimeSource::GenericFilename,
                detail: "通用推理: 14位紧凑时间".to_string(),
            });
        }
    }

    // 5. Standalone 13-digit Unix millisecond timestamp (e.g. wx_camera_1776262106957)
    let re_13 = RE_UNIX_13.get_or_init(|| Regex::new(r"\d{13}").unwrap());
    for m in re_13.find_iter(stem) {
        if is_surrounded_by_digits(stem, m.start(), m.end())
            || is_inside_hex_hash(stem, m.start(), m.end())
        {
            continue;
        }
        if let Ok(millis) = m.as_str().parse::<i64>() {
            if let Some(dt) = validated_local_from_unix_millis(millis) {
                return Some(InferredTime {
                    datetime: dt,
                    source: TimeSource::GenericFilename,
                    detail: "通用推理: 13位毫秒时间戳".to_string(),
                });
            }
        }
    }

    // 6. Standalone 10-digit Unix second timestamp
    let re_10 = RE_UNIX_10.get_or_init(|| Regex::new(r"\d{10}").unwrap());
    for m in re_10.find_iter(stem) {
        if is_surrounded_by_digits(stem, m.start(), m.end())
            || is_inside_hex_hash(stem, m.start(), m.end())
        {
            continue;
        }
        if let Ok(secs) = m.as_str().parse::<i64>() {
            if let Some(dt) = validated_local_from_unix_secs(secs) {
                return Some(InferredTime {
                    datetime: dt,
                    source: TimeSource::GenericFilename,
                    detail: "通用推理: 10位秒级时间戳".to_string(),
                });
            }
        }
    }

    None
}

fn parse_ymdhms_caps(caps: &regex::Captures<'_>, is_utc: bool) -> Option<DateTime<Local>> {
    let year: i32 = caps.get(1)?.as_str().parse().ok()?;
    let month: u32 = caps.get(2)?.as_str().parse().ok()?;
    let day: u32 = caps.get(3)?.as_str().parse().ok()?;
    let hour: u32 = caps.get(4)?.as_str().parse().ok()?;
    let minute: u32 = caps.get(5)?.as_str().parse().ok()?;
    let second: u32 = caps.get(6)?.as_str().parse().ok()?;
    if is_utc {
        build_validated_utc_to_local(year, month, day, hour, minute, second)
    } else {
        build_validated_local_datetime(year, month, day, hour, minute, second)
    }
}

fn is_surrounded_by_digits(s: &str, start: usize, end: usize) -> bool {
    let prev_digit = s[..start]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_ascii_digit());
    let next_digit = s[end..]
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_digit());
    prev_digit || next_digit
}

/// Detects whether a digit run sits inside a hex token (e.g. MD5/SHA hash like
/// `e39d2c7de19156b0683cd93e8735f348`), preventing false-positive Unix timestamp matches.
fn is_inside_hex_hash(s: &str, start: usize, end: usize) -> bool {
    let prev_hex_letter = s[..start]
        .chars()
        .next_back()
        .is_some_and(|c| matches!(c, 'a'..='f' | 'A'..='F'));
    let next_hex_letter = s[end..]
        .chars()
        .next()
        .is_some_and(|c| matches!(c, 'a'..='f' | 'A'..='F'));
    if !(prev_hex_letter || next_hex_letter) {
        return false;
    }

    // Expand to the surrounding ASCII alphanumeric token.
    let token_start = s[..start]
        .rfind(|c: char| !c.is_ascii_alphanumeric())
        .map_or(0, |idx| idx + 1);
    let token_end = s[end..]
        .find(|c: char| !c.is_ascii_alphanumeric())
        .map_or(s.len(), |off| end + off);
    let token = &s[token_start..token_end];

    // If the entire surrounding alphanumeric token is pure hex (length >= 16), treat as hash.
    token.len() >= 16 && token.bytes().all(|b| b.is_ascii_hexdigit())
}
