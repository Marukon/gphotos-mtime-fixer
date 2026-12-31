use std::collections::HashMap;
use std::fs::{self, File};
use std::io::{BufWriter, Cursor, Read};
use std::path::{Component, Path, PathBuf};
use std::time::Instant;

use chrono::{DateTime, Duration, Local};
use zip::ZipArchive;

use crate::exif_reader::{
    parse_takeout_json_str, read_metadata_from_path, read_metadata_from_reader,
    takeout_json_candidate_names,
};
use crate::parser::{
    build_validated_local_datetime, parse_generic_filename, parse_known_filename,
};
use crate::time_setter::{set_file_timestamp, SetTimeOutcome};
use crate::types::{
    format_local_time, is_image_extension, is_media_extension, is_video_extension, FileRecord,
    FileStatus, FixOptions, FixReport, FixerError, InferredTime, InferenceStrategy, ProgressEvent,
    ScanSummary, TimeSource,
};

/// Maximum bytes to read into memory when inspecting EXIF/MP4 metadata during ZIP Dry-Run.
const DRY_RUN_IMAGE_READ_LIMIT: u64 = 32 * 1024 * 1024;
const DRY_RUN_VIDEO_READ_LIMIT: u64 = 8 * 1024 * 1024;
const TAKEOUT_JSON_MAX_SIZE: u64 = 2 * 1024 * 1024;

/// Mode 1: Extract a Google Photos `.zip` archive directly to `output_dir`, setting each file's
/// `mtime` (and Windows `CreationTime`) immediately after closing its write handle.
///
/// When `options.dry_run` is `true`, no files or directories are created on disk; entries are
/// inspected and returned as preview records.
pub fn extract_and_fix_zip<F>(
    zip_path: &Path,
    output_dir: &Path,
    options: &FixOptions,
    mut on_progress: F,
) -> Result<FixReport, FixerError>
where
    F: FnMut(ProgressEvent),
{
    let started = Instant::now();
    if !zip_path.is_file() {
        return Err(FixerError::InvalidPath(format!(
            "ZIP 文件不存在: {}",
            zip_path.display()
        )));
    }

    let file = File::open(zip_path)?;
    let mut archive = ZipArchive::new(file)?;
    let total_entries = archive.len();

    // Pass 1: Pre-index Google Takeout `.json` sidecars inside the ZIP so Priority 4 works
    // regardless of entry ordering and during Dry-Run preview.
    let mut takeout_jsons: HashMap<String, String> = HashMap::new();
    for i in 0..total_entries {
        let Ok(mut entry) = archive.by_index(i) else {
            continue;
        };
        if entry.is_dir() || entry.size() > TAKEOUT_JSON_MAX_SIZE {
            continue;
        }
        let rel_str = decode_zip_entry_name(entry.name_raw());
        if rel_str.to_ascii_lowercase().ends_with(".json") {
            let mut buf = String::new();
            if entry.read_to_string(&mut buf).is_ok() {
                takeout_jsons.insert(normalize_zip_key(&rel_str), buf);
            }
        }
    }

    if !options.dry_run {
        fs::create_dir_all(output_dir)?;
    }

    let mut summary = ScanSummary::default();
    let mut records = Vec::new();
    let mut touched_paths = Vec::new();

    for i in 0..total_entries {
        let mut entry = archive.by_index(i)?;
        let rel_str = decode_zip_entry_name(entry.name_raw());

        let Some(sanitized_rel) = sanitize_relative_path(&rel_str) else {
            continue;
        };

        if entry.is_dir() {
            if !options.dry_run {
                let dir_path = output_dir.join(&sanitized_rel);
                let _ = fs::create_dir_all(dir_path);
            }
            continue;
        }

        let file_name = sanitized_rel
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();
        if file_name.is_empty() || file_name.starts_with("._") || file_name == ".DS_Store" {
            continue;
        }

        let ext = sanitized_rel
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("");
        let is_json = ext.eq_ignore_ascii_case("json");
        let is_media = is_media_extension(ext);

        let dest_path = output_dir.join(&sanitized_rel);

        // Non-media files (such as Takeout JSON sidecars): extract unless skipped, do not count as media.
        if !is_media && !options.include_non_media {
            if !options.dry_run && !(is_json && options.skip_json_sidecars) {
                if let Some(parent) = dest_path.parent() {
                    fs::create_dir_all(parent)?;
                }
                let out_file = File::create(&dest_path)?;
                let mut writer = BufWriter::new(out_file);
                std::io::copy(&mut entry, &mut writer)?;
                drop(writer);
            }
            continue;
        }

        let zip_header_time = zip_entry_header_time(&entry).map(format_local_time);
        let rel_display = sanitized_rel.to_string_lossy().replace('\\', "/");

        on_progress(ProgressEvent {
            processed: records.len(),
            total: total_entries,
            current_file: file_name.clone(),
            phase: if options.dry_run {
                "previewing_zip".to_string()
            } else {
                "extracting_zip".to_string()
            },
        });

        let takeout_content = find_takeout_json_in_map(&takeout_jsons, &sanitized_rel);

        if options.dry_run {
            let inferred = infer_time_from_zip_entry(
                &file_name,
                ext,
                &mut entry,
                takeout_content.as_deref(),
                options.strategy,
            );
            let record = build_dry_run_record(
                file_name,
                rel_display,
                dest_path.to_string_lossy().into_owned(),
                zip_header_time,
                inferred,
                options.timezone_shift_minutes,
            );
            update_summary_from_record(&mut summary, &record);
            records.push(record);
        } else {
            // Stream directly to disk, flush, and close handle BEFORE setting mtime.
            if let Some(parent) = dest_path.parent() {
                fs::create_dir_all(parent)?;
            }
            {
                let out_file = File::create(&dest_path)?;
                let mut writer = BufWriter::new(out_file);
                std::io::copy(&mut entry, &mut writer)?;
                // Explicitly flush and drop file handle before reading metadata or setting mtime.
                std::io::Write::flush(&mut writer)?;
            }

            // Infer timestamp (in FilenameFirst mode, known filenames skip re-opening disk file).
            let inferred = infer_time_for_disk_file(
                &dest_path,
                &file_name,
                takeout_content.as_deref(),
                options.strategy,
            );

            let record = apply_and_build_record(
                file_name,
                rel_display,
                &dest_path,
                zip_header_time,
                inferred,
                options,
            );
            if matches!(record.status, FileStatus::Fixed | FileStatus::FixedViaRoot)
                || dest_path.is_file()
            {
                touched_paths.push(dest_path.to_string_lossy().into_owned());
            }
            update_summary_from_record(&mut summary, &record);
            records.push(record);
        }
    }

    summary.elapsed_ms = started.elapsed().as_millis() as u64;
    on_progress(ProgressEvent {
        processed: summary.total_files,
        total: summary.total_files,
        current_file: String::new(),
        phase: "completed".to_string(),
    });

    Ok(FixReport {
        summary,
        records,
        touched_paths,
    })
}

/// Infers time for an already-extracted file on disk following the configured strategy.
pub fn infer_time_for_disk_file(
    path: &Path,
    file_name: &str,
    preloaded_takeout_json: Option<&str>,
    strategy: InferenceStrategy,
) -> Option<InferredTime> {
    match strategy {
        InferenceStrategy::FilenameFirst => parse_known_filename(file_name)
            .or_else(|| read_metadata_from_path(path))
            .or_else(|| parse_generic_filename(file_name))
            .or_else(|| {
                preloaded_takeout_json
                    .and_then(parse_takeout_json_str)
                    .or_else(|| crate::exif_reader::read_takeout_json_for_path(path))
            }),
        InferenceStrategy::MetadataFirst => read_metadata_from_path(path)
            .or_else(|| parse_known_filename(file_name))
            .or_else(|| parse_generic_filename(file_name))
            .or_else(|| {
                preloaded_takeout_json
                    .and_then(parse_takeout_json_str)
                    .or_else(|| crate::exif_reader::read_takeout_json_for_path(path))
            }),
    }
}

fn infer_time_from_zip_entry<R: Read>(
    file_name: &str,
    ext: &str,
    entry: &mut zip::read::ZipFile<'_, R>,
    takeout_json: Option<&str>,
    strategy: InferenceStrategy,
) -> Option<InferredTime> {
    let read_meta = |entry: &mut zip::read::ZipFile<'_, R>| -> Option<InferredTime> {
        let limit = if is_image_extension(ext) {
            DRY_RUN_IMAGE_READ_LIMIT
        } else if is_video_extension(ext) {
            DRY_RUN_VIDEO_READ_LIMIT
        } else {
            return None;
        };
        let to_read = entry.size().min(limit) as usize;
        let mut buf = Vec::with_capacity(to_read.min(512 * 1024));
        let mut limited = entry.take(limit);
        if limited.read_to_end(&mut buf).is_err() {
            return None;
        }
        read_metadata_from_reader(ext, Cursor::new(buf))
    };

    match strategy {
        InferenceStrategy::FilenameFirst => parse_known_filename(file_name)
            .or_else(|| read_meta(entry))
            .or_else(|| parse_generic_filename(file_name))
            .or_else(|| takeout_json.and_then(parse_takeout_json_str)),
        InferenceStrategy::MetadataFirst => read_meta(entry)
            .or_else(|| parse_known_filename(file_name))
            .or_else(|| parse_generic_filename(file_name))
            .or_else(|| takeout_json.and_then(parse_takeout_json_str)),
    }
}

fn apply_shift(dt: DateTime<Local>, shift_minutes: i32) -> DateTime<Local> {
    if shift_minutes == 0 {
        dt
    } else {
        dt + Duration::minutes(shift_minutes as i64)
    }
}

fn build_dry_run_record(
    file_name: String,
    relative_path: String,
    full_path: String,
    original_time: Option<String>,
    inferred: Option<InferredTime>,
    shift_minutes: i32,
) -> FileRecord {
    match inferred {
        Some(inf) => {
            let adjusted = apply_shift(inf.datetime, shift_minutes);
            FileRecord {
                file_name,
                relative_path,
                full_path,
                source: inf.source,
                source_detail: inf.detail,
                original_time,
                target_time: Some(format_local_time(adjusted)),
                target_timestamp: Some(adjusted.timestamp()),
                status: FileStatus::PreviewReady,
                message: None,
            }
        }
        None => FileRecord {
            file_name,
            relative_path,
            full_path,
            source: TimeSource::Unknown,
            source_detail: "未能识别".to_string(),
            original_time,
            target_time: None,
            target_timestamp: None,
            status: FileStatus::Unrecognized,
            message: Some("未在文件名、元数据或 Takeout JSON 中找到有效时间".to_string()),
        },
    }
}

fn apply_and_build_record(
    file_name: String,
    relative_path: String,
    dest_path: &Path,
    original_time: Option<String>,
    inferred: Option<InferredTime>,
    options: &FixOptions,
) -> FileRecord {
    let full_path = dest_path.to_string_lossy().into_owned();
    let Some(inf) = inferred else {
        return FileRecord {
            file_name,
            relative_path,
            full_path,
            source: TimeSource::Unknown,
            source_detail: "未能识别".to_string(),
            original_time,
            target_time: None,
            target_timestamp: None,
            status: FileStatus::Unrecognized,
            message: Some("已解压，但无法推断拍摄时间".to_string()),
        };
    };

    let adjusted = apply_shift(inf.datetime, options.timezone_shift_minutes);
    match set_file_timestamp(
        dest_path,
        adjusted,
        options.set_creation_time_windows,
        options.enable_root_fallback,
    ) {
        Ok(SetTimeOutcome::AppliedStandard) => FileRecord {
            file_name,
            relative_path,
            full_path,
            source: inf.source,
            source_detail: inf.detail,
            original_time,
            target_time: Some(format_local_time(adjusted)),
            target_timestamp: Some(adjusted.timestamp()),
            status: FileStatus::Fixed,
            message: None,
        },
        Ok(SetTimeOutcome::AppliedViaRoot) => FileRecord {
            file_name,
            relative_path,
            full_path,
            source: inf.source,
            source_detail: inf.detail,
            original_time,
            target_time: Some(format_local_time(adjusted)),
            target_timestamp: Some(adjusted.timestamp()),
            status: FileStatus::FixedViaRoot,
            message: Some("通过 Root /data/media/0 回退修复".to_string()),
        },
        Err(FixerError::PermissionDenied(msg)) => FileRecord {
            file_name,
            relative_path,
            full_path,
            source: inf.source,
            source_detail: inf.detail,
            original_time,
            target_time: Some(format_local_time(adjusted)),
            target_timestamp: Some(adjusted.timestamp()),
            status: FileStatus::PermissionDenied,
            message: Some(format!("权限受限 (可尝试开启 Root 增强): {msg}")),
        },
        Err(err) => FileRecord {
            file_name,
            relative_path,
            full_path,
            source: inf.source,
            source_detail: inf.detail,
            original_time,
            target_time: Some(format_local_time(adjusted)),
            target_timestamp: Some(adjusted.timestamp()),
            status: FileStatus::Error,
            message: Some(err.to_string()),
        },
    }
}

pub(crate) fn update_summary_from_record(summary: &mut ScanSummary, record: &FileRecord) {
    summary.total_files += 1;
    match record.source {
        TimeSource::ExifDateTimeOriginal
        | TimeSource::ExifCreateDate
        | TimeSource::VideoCreationTime => summary.exif_video_hits += 1,
        TimeSource::KnownFilename => summary.known_filename_hits += 1,
        TimeSource::GenericFilename => summary.generic_filename_hits += 1,
        TimeSource::TakeoutJson => summary.takeout_json_hits += 1,
        TimeSource::Unknown => summary.unrecognized += 1,
    }
    match record.status {
        FileStatus::Fixed => summary.fixed_count += 1,
        FileStatus::FixedViaRoot => {
            summary.fixed_count += 1;
            summary.fixed_via_root_count += 1;
        }
        FileStatus::SkippedAlreadySynced | FileStatus::PreviewAlreadySynced => {
            summary.already_synced_count += 1
        }
        FileStatus::PermissionDenied => summary.permission_denied_count += 1,
        FileStatus::Error => summary.error_count += 1,
        FileStatus::PreviewReady | FileStatus::Unrecognized => {}
    }
}

/// Decodes raw ZIP entry name bytes, supporting both UTF-8 and GB18030/GBK (common on Windows).
fn decode_zip_entry_name(raw: &[u8]) -> String {
    match std::str::from_utf8(raw) {
        Ok(s) => s.to_string(),
        Err(_) => {
            let (decoded, _, _) = encoding_rs::GB18030.decode(raw);
            decoded.into_owned()
        }
    }
}

/// Prevents Zip-Slip directory traversal while preserving nested subdirectories and CJK/space names.
fn sanitize_relative_path(raw: &str) -> Option<PathBuf> {
    let normalized = raw.replace('\\', "/");
    let mut out = PathBuf::new();
    for comp in Path::new(&normalized).components() {
        match comp {
            Component::Normal(part) => out.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if out.as_os_str().is_empty() {
        None
    } else {
        Some(out)
    }
}

fn normalize_zip_key(path: &str) -> String {
    path.replace('\\', "/").trim_start_matches("./").to_string()
}

fn find_takeout_json_in_map(
    map: &HashMap<String, String>,
    sanitized_rel: &Path,
) -> Option<String> {
    for candidate in takeout_json_candidate_names(sanitized_rel) {
        let key = normalize_zip_key(&candidate.to_string_lossy());
        if let Some(content) = map.get(&key) {
            return Some(content.clone());
        }
    }
    None
}

fn zip_entry_header_time<R: Read>(entry: &zip::read::ZipFile<'_, R>) -> Option<DateTime<Local>> {
    let dt = entry.last_modified()?;
    build_validated_local_datetime(
        dt.year() as i32,
        dt.month() as u32,
        dt.day() as u32,
        dt.hour() as u32,
        dt.minute() as u32,
        dt.second() as u32,
    )
}
