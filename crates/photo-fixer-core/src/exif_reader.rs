use std::fs::File;
use std::io::{BufReader, Read, Seek, SeekFrom};
use std::path::Path;

use chrono::{DateTime, Datelike, FixedOffset, Local, NaiveDateTime, Utc};
use exif::{In, Tag};

use crate::parser::{
    build_validated_local_datetime, local_from_naive, max_valid_year,
    validated_local_from_unix_secs, MIN_VALID_YEAR,
};
use crate::types::{is_image_extension, is_video_extension, InferredTime, TimeSource};

/// Seconds between QuickTime/MP4 epoch (1904-01-01T00:00:00Z) and Unix epoch (1970-01-01T00:00:00Z).
const MAC_TO_UNIX_EPOCH_SECS: u64 = 2_082_844_800;

/// Reads internal EXIF (images) or container metadata (MP4/MOV videos) from an on-disk file.
/// Never modifies the file; opens strictly read-only.
pub fn read_metadata_from_path(path: &Path) -> Option<InferredTime> {
    let ext = path.extension()?.to_str()?;
    let file = File::open(path).ok()?;
    read_metadata_from_reader(ext, file)
}

/// Reads internal EXIF or video metadata from any seekable reader (e.g., disk file or in-memory buffer).
pub fn read_metadata_from_reader<R: Read + Seek>(ext: &str, mut reader: R) -> Option<InferredTime> {
    if is_image_extension(ext) {
        read_image_exif(&mut reader)
    } else if is_video_extension(ext) {
        read_video_creation_time(&mut reader)
    } else {
        None
    }
}

/// Extracts `DateTimeOriginal` (first priority) or `DateTimeDigitized` / `CreateDate` (second)
/// from image EXIF containers (JPEG, HEIC/HEIF, WebP, PNG, TIFF, DNG).
pub fn read_image_exif<R: Read + Seek>(reader: &mut R) -> Option<InferredTime> {
    let _ = reader.seek(SeekFrom::Start(0));
    let mut buf_reader = BufReader::new(reader);
    let exif_data = exif::Reader::new().read_from_container(&mut buf_reader).ok()?;

    // Priority 1a: DateTimeOriginal (+ optional OffsetTimeOriginal)
    if let Some(dt) = extract_exif_tag(&exif_data, Tag::DateTimeOriginal, Tag::OffsetTimeOriginal) {
        return Some(InferredTime {
            datetime: dt,
            source: TimeSource::ExifDateTimeOriginal,
            detail: "EXIF DateTimeOriginal".to_string(),
        });
    }

    // Priority 1b: DateTimeDigitized / CreateDate (+ optional OffsetTimeDigitized)
    if let Some(dt) = extract_exif_tag(
        &exif_data,
        Tag::DateTimeDigitized,
        Tag::OffsetTimeDigitized,
    ) {
        return Some(InferredTime {
            datetime: dt,
            source: TimeSource::ExifCreateDate,
            detail: "EXIF CreateDate / DateTimeDigitized".to_string(),
        });
    }

    None
}

fn extract_exif_tag(
    exif_data: &exif::Exif,
    dt_tag: Tag,
    offset_tag: Tag,
) -> Option<DateTime<Local>> {
    let field = exif_data.get_field(dt_tag, In::PRIMARY)?;
    let raw = field.display_value().to_string();
    let cleaned = raw.trim().trim_matches('"').trim();
    if cleaned.is_empty() || cleaned.starts_with("0000") {
        return None;
    }

    // EXIF format can be "YYYY-MM-DD HH:MM:SS" (kamadak-exif display_value) or "YYYY:MM:DD HH:MM:SS".
    let naive = NaiveDateTime::parse_from_str(cleaned, "%Y-%m-%d %H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(cleaned, "%Y:%m:%d %H:%M:%S"))
        .ok()?;

    if naive.year() < MIN_VALID_YEAR || naive.year() > max_valid_year() {
        return None;
    }

    // If EXIF carries an explicit timezone offset (e.g. "+08:00"), honor it accurately.
    if let Some(offset_field) = exif_data.get_field(offset_tag, In::PRIMARY) {
        let off_raw = offset_field.display_value().to_string();
        if let Some(fixed) = parse_timezone_offset(off_raw.trim().trim_matches('"')) {
            if let Some(fixed_dt) = naive.and_local_timezone(fixed).earliest() {
                return Some(fixed_dt.with_timezone(&Local));
            }
        }
    }

    local_from_naive(naive)
}

fn parse_timezone_offset(s: &str) -> Option<FixedOffset> {
    let trimmed = s.trim();
    if trimmed == "Z" || trimmed == "z" {
        return FixedOffset::east_opt(0);
    }
    let sign = match trimmed.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let rest = &trimmed[1..];
    let (h, m) = if let Some((hs, ms)) = rest.split_once(':') {
        (hs.parse::<i32>().ok()?, ms.parse::<i32>().ok()?)
    } else if rest.len() == 4 {
        (
            rest[..2].parse::<i32>().ok()?,
            rest[2..].parse::<i32>().ok()?,
        )
    } else {
        return None;
    };
    if h > 14 || m > 59 {
        return None;
    }
    FixedOffset::east_opt(sign * (h * 3600 + m * 60))
}

/// Pure-Rust ISO BMFF (MP4 / MOV / M4V / 3GP) container parser that reads `creation_time`
/// without invoking external tools or modifying files.
///
/// Checks:
/// 1. QuickTime `moov/meta/keys+ilst` `com.apple.quicktime.creationdate` (includes timezone!)
/// 2. ISO BMFF `moov/mvhd` `creation_time` (seconds since 1904-01-01 UTC -> converted to Local,
///    filtering invalid default timestamps like `1904-01-01` and `1970-01-01`).
pub fn read_video_creation_time<R: Read + Seek>(reader: &mut R) -> Option<InferredTime> {
    let file_len = reader.seek(SeekFrom::End(0)).ok()?;
    reader.seek(SeekFrom::Start(0)).ok()?;

    let mut pos: u64 = 0;
    while pos + 8 <= file_len {
        let (box_type, header_size, box_size) = read_box_header(reader, pos, file_len)?;
        if box_size < header_size {
            break;
        }
        let box_end = pos.saturating_add(box_size).min(file_len);

        if &box_type == b"moov" {
            return parse_moov_box(reader, pos + header_size, box_end);
        }

        pos = box_end;
    }

    None
}

fn read_box_header<R: Read + Seek>(
    reader: &mut R,
    pos: u64,
    limit: u64,
) -> Option<([u8; 4], u64, u64)> {
    if pos + 8 > limit {
        return None;
    }
    reader.seek(SeekFrom::Start(pos)).ok()?;
    let mut hdr = [0u8; 8];
    reader.read_exact(&mut hdr).ok()?;
    let size32 = u32::from_be_bytes([hdr[0], hdr[1], hdr[2], hdr[3]]) as u64;
    let box_type = [hdr[4], hdr[5], hdr[6], hdr[7]];

    match size32 {
        0 => Some((box_type, 8, limit - pos)),
        1 => {
            if pos + 16 > limit {
                return None;
            }
            let mut ext = [0u8; 8];
            reader.read_exact(&mut ext).ok()?;
            let size64 = u64::from_be_bytes(ext);
            Some((box_type, 16, size64))
        }
        _ => Some((box_type, 8, size32)),
    }
}

fn parse_moov_box<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
) -> Option<InferredTime> {
    let mut mvhd_time: Option<DateTime<Local>> = None;
    let mut qt_creation_date: Option<DateTime<Local>> = None;

    let mut pos = start;
    while pos + 8 <= end {
        let (box_type, header_size, box_size) = match read_box_header(reader, pos, end) {
            Some(v) => v,
            None => break,
        };
        if box_size < header_size {
            break;
        }
        let child_start = pos + header_size;
        let child_end = pos.saturating_add(box_size).min(end);

        match &box_type {
            b"mvhd" => {
                if mvhd_time.is_none() {
                    mvhd_time = parse_mvhd_creation_time(reader, child_start, child_end);
                }
            }
            b"meta" => {
                if qt_creation_date.is_none() {
                    qt_creation_date = parse_qt_meta_creation_date(reader, child_start, child_end);
                }
            }
            b"udta" => {
                if qt_creation_date.is_none() {
                    qt_creation_date = parse_udta_for_meta(reader, child_start, child_end);
                }
            }
            _ => {}
        }

        pos = child_end;
    }

    if let Some(dt) = qt_creation_date {
        return Some(InferredTime {
            datetime: dt,
            source: TimeSource::VideoCreationTime,
            detail: "视频元数据 QuickTime creationdate".to_string(),
        });
    }

    if let Some(dt) = mvhd_time {
        return Some(InferredTime {
            datetime: dt,
            source: TimeSource::VideoCreationTime,
            detail: "视频元数据 MP4/MOV mvhd (UTC→本地)".to_string(),
        });
    }

    None
}

fn parse_mvhd_creation_time<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
) -> Option<DateTime<Local>> {
    if end - start < 8 {
        return None;
    }
    reader.seek(SeekFrom::Start(start)).ok()?;
    let mut ver_flags = [0u8; 4];
    reader.read_exact(&mut ver_flags).ok()?;
    let version = ver_flags[0];

    let mac_secs: u64 = match version {
        0 => {
            if end - start < 8 {
                return None;
            }
            let mut b = [0u8; 4];
            reader.read_exact(&mut b).ok()?;
            u32::from_be_bytes(b) as u64
        }
        1 => {
            if end - start < 12 {
                return None;
            }
            let mut b = [0u8; 8];
            reader.read_exact(&mut b).ok()?;
            u64::from_be_bytes(b)
        }
        _ => return None,
    };

    // Filter out invalid default timestamps: 0 (1904-01-01) or <= 1970-01-01.
    if mac_secs <= MAC_TO_UNIX_EPOCH_SECS {
        return None;
    }

    let unix_secs = (mac_secs - MAC_TO_UNIX_EPOCH_SECS) as i64;
    validated_local_from_unix_secs(unix_secs)
}

fn parse_udta_for_meta<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
) -> Option<DateTime<Local>> {
    let mut pos = start;
    while pos + 8 <= end {
        let (box_type, header_size, box_size) = read_box_header(reader, pos, end)?;
        if box_size < header_size {
            break;
        }
        let child_start = pos + header_size;
        let child_end = pos.saturating_add(box_size).min(end);
        if &box_type == b"meta" {
            if let Some(dt) = parse_qt_meta_creation_date(reader, child_start, child_end) {
                return Some(dt);
            }
        }
        pos = child_end;
    }
    None
}

/// Parses Apple QuickTime `meta` (`keys` + `ilst`) for `com.apple.quicktime.creationdate`.
fn parse_qt_meta_creation_date<R: Read + Seek>(
    reader: &mut R,
    start: u64,
    end: u64,
) -> Option<DateTime<Local>> {
    // Limit read size to avoid excessive memory allocation on malformed files.
    let len = end.saturating_sub(start);
    if len < 16 || len > 512 * 1024 {
        return None;
    }
    reader.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = vec![0u8; len as usize];
    reader.read_exact(&mut buf).ok()?;

    // QuickTime `meta` may start directly with child boxes (no 4-byte fullbox header)
    // or with a 4-byte version/flags header (ISO BMFF style). Try both offsets.
    parse_qt_meta_slice(&buf).or_else(|| {
        if buf.len() > 4 {
            parse_qt_meta_slice(&buf[4..])
        } else {
            None
        }
    })
}

fn parse_qt_meta_slice(buf: &[u8]) -> Option<DateTime<Local>> {
    let mut target_key_index: Option<u32> = None;
    let mut ilst_slice: Option<&[u8]> = None;

    let mut pos = 0usize;
    while pos + 8 <= buf.len() {
        let size = u32::from_be_bytes([buf[pos], buf[pos + 1], buf[pos + 2], buf[pos + 3]]) as usize;
        if size < 8 || pos + size > buf.len() {
            break;
        }
        let btype = &buf[pos + 4..pos + 8];
        let payload = &buf[pos + 8..pos + size];

        if btype == b"keys" && payload.len() >= 8 {
            let entry_count =
                u32::from_be_bytes([payload[4], payload[5], payload[6], payload[7]]);
            let mut kpos = 8usize;
            for idx in 1..=entry_count {
                if kpos + 8 > payload.len() {
                    break;
                }
                let ksize = u32::from_be_bytes([
                    payload[kpos],
                    payload[kpos + 1],
                    payload[kpos + 2],
                    payload[kpos + 3],
                ]) as usize;
                if ksize < 8 || kpos + ksize > payload.len() {
                    break;
                }
                let key_name = &payload[kpos + 8..kpos + ksize];
                if key_name == b"com.apple.quicktime.creationdate" {
                    target_key_index = Some(idx);
                }
                kpos += ksize;
            }
        } else if btype == b"ilst" {
            ilst_slice = Some(payload);
        }

        pos += size;
    }

    let key_idx = target_key_index?;
    let ilst = ilst_slice?;

    let mut ipos = 0usize;
    while ipos + 8 <= ilst.len() {
        let isize = u32::from_be_bytes([ilst[ipos], ilst[ipos + 1], ilst[ipos + 2], ilst[ipos + 3]])
            as usize;
        if isize < 8 || ipos + isize > ilst.len() {
            break;
        }
        let idx =
            u32::from_be_bytes([ilst[ipos + 4], ilst[ipos + 5], ilst[ipos + 6], ilst[ipos + 7]]);
        if idx == key_idx {
            let item = &ilst[ipos + 8..ipos + isize];
            if item.len() >= 16 && &item[4..8] == b"data" {
                let dsize = u32::from_be_bytes([item[0], item[1], item[2], item[3]]) as usize;
                if dsize >= 16 && dsize <= item.len() {
                    if let Ok(text) = std::str::from_utf8(&item[16..dsize]) {
                        return parse_iso8601_datetime(text.trim());
                    }
                }
            }
        }
        ipos += isize;
    }

    None
}

fn parse_iso8601_datetime(s: &str) -> Option<DateTime<Local>> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(s) {
        let local = dt.with_timezone(&Local);
        if local.year() >= MIN_VALID_YEAR && local.year() <= max_valid_year() {
            return Some(local);
        }
    }
    // QuickTime frequently uses "+0800" without colon, e.g. "2026-04-23T11:55:23+0800"
    if let Ok(dt) = DateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S%z") {
        let local = dt.with_timezone(&Local);
        if local.year() >= MIN_VALID_YEAR && local.year() <= max_valid_year() {
            return Some(local);
        }
    }
    if let Ok(naive) = NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S") {
        return build_validated_local_datetime(
            naive.year(),
            naive.month(),
            naive.day(),
            naive.hour(),
            naive.minute(),
            naive.second(),
        );
    }
    None
}

use chrono::Timelike;

/// Priority 4: Reads Google Takeout JSON content and extracts `photoTakenTime.timestamp`.
pub fn parse_takeout_json_str(content: &str) -> Option<InferredTime> {
    let val: serde_json::Value = serde_json::from_str(content).ok()?;
    let ts_val = val.get("photoTakenTime")?.get("timestamp")?;

    let secs: i64 = match ts_val {
        serde_json::Value::String(s) => s.trim().parse::<i64>().ok()?,
        serde_json::Value::Number(n) => n.as_i64()?,
        _ => return None,
    };

    let dt = validated_local_from_unix_secs(secs)?;
    Some(InferredTime {
        datetime: dt,
        source: TimeSource::TakeoutJson,
        detail: "Google Takeout JSON".to_string(),
    })
}

/// Locates a sibling Google Takeout JSON sidecar on disk for the given media path.
///
/// Checks:
/// 1. `<file_path>.json` (classic Takeout)
/// 2. `<file_path>.supplemental-metadata.json` (newer Takeout format)
/// 3. `<file_path>.supplemental-metadat.json` / truncated 46-char Takeout filenames
pub fn read_takeout_json_for_path(media_path: &Path) -> Option<InferredTime> {
    let candidates = takeout_json_candidate_names(media_path);
    for candidate in candidates {
        if candidate.is_file() {
            if let Ok(content) = std::fs::read_to_string(&candidate) {
                if let Some(inferred) = parse_takeout_json_str(&content) {
                    return Some(inferred);
                }
            }
        }
    }
    None
}

pub fn takeout_json_candidate_names(media_path: &Path) -> Vec<std::path::PathBuf> {
    let mut out = Vec::new();
    let Some(file_name) = media_path.file_name().and_then(|s| s.to_str()) else {
        return out;
    };
    let parent = media_path.parent().unwrap_or_else(|| Path::new(""));

    out.push(parent.join(format!("{file_name}.json")));
    out.push(parent.join(format!("{file_name}.supplemental-metadata.json")));

    // Google Takeout truncates combined name+suffix to ~46 chars in some archives.
    let truncated: String = file_name.chars().take(46).collect();
    if truncated != file_name {
        out.push(parent.join(format!("{truncated}.json")));
    }

    out
}

/// Helper to create a valid UTC DateTime (used by tests & cross-checks).
#[allow(dead_code)]
pub fn utc_from_unix_secs(secs: i64) -> Option<DateTime<Utc>> {
    DateTime::<Utc>::from_timestamp(secs, 0)
}
