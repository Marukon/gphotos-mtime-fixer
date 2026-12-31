use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;
use std::time::Instant;

use chrono::{DateTime, Duration, Local};
use rayon::prelude::*;
use walkdir::WalkDir;

use crate::time_setter::{
    get_file_mtime, is_mtime_already_synced, set_file_timestamp, SetTimeOutcome,
};
use crate::types::{
    format_local_time, is_media_extension, FileRecord, FileStatus, FixOptions, FixReport,
    FixerError, ProgressEvent, ScanSummary, TimeSource,
};
use crate::zip_extractor::{infer_time_for_disk_file, update_summary_from_record};

/// Mode 2: Recursively scans an already-extracted directory and previews or fixes `mtime`
/// (plus Windows `CreationTime`) in parallel using Rayon.
///
/// Full Unicode / Chinese / whitespace paths and nested subdirectories are preserved.
pub fn scan_and_fix_directory<F>(
    root_dir: &Path,
    options: &FixOptions,
    on_progress: F,
) -> Result<FixReport, FixerError>
where
    F: Fn(ProgressEvent) + Send + Sync,
{
    let started = Instant::now();
    if !root_dir.is_dir() {
        return Err(FixerError::InvalidPath(format!(
            "目录不存在或无法访问: {}",
            root_dir.display()
        )));
    }

    let files: Vec<PathBuf> = WalkDir::new(root_dir)
        .follow_links(false)
        .into_iter()
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .filter(|path| should_process_file(path, options.include_non_media))
        .collect();

    let total = files.len();
    let processed_counter = AtomicUsize::new(0);
    let progress_lock = Mutex::new(());

    let results: Vec<(FileRecord, Option<String>)> = files
        .par_iter()
        .map(|path| {
            let file_name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_string();
            let relative_path = path
                .strip_prefix(root_dir)
                .unwrap_or(path)
                .to_string_lossy()
                .replace('\\', "/");

            let record_and_touched = process_single_file(path, file_name.clone(), relative_path, options);

            let done = processed_counter.fetch_add(1, Ordering::Relaxed) + 1;
            // Throttle progress emissions slightly on very large libraries while keeping UI smooth.
            if done == total || done <= 20 || done % 8 == 0 {
                if let Ok(_guard) = progress_lock.try_lock() {
                    on_progress(ProgressEvent {
                        processed: done,
                        total,
                        current_file: file_name,
                        phase: if options.dry_run {
                            "scanning".to_string()
                        } else {
                            "fixing".to_string()
                        },
                    });
                }
            }

            record_and_touched
        })
        .collect();

    let mut records = Vec::with_capacity(results.len());
    let mut touched_paths = Vec::new();
    let mut summary = ScanSummary::default();

    for (rec, touched) in results {
        update_summary_from_record(&mut summary, &rec);
        if let Some(p) = touched {
            touched_paths.push(p);
        }
        records.push(rec);
    }

    records.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    summary.elapsed_ms = started.elapsed().as_millis() as u64;

    on_progress(ProgressEvent {
        processed: total,
        total,
        current_file: String::new(),
        phase: "completed".to_string(),
    });

    Ok(FixReport {
        summary,
        records,
        touched_paths,
    })
}

fn should_process_file(path: &Path, include_non_media: bool) -> bool {
    let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
        return false;
    };
    if name.starts_with("._") || name == ".DS_Store" || name.eq_ignore_ascii_case("thumbs.db") {
        return false;
    }
    if include_non_media {
        return true;
    }
    path.extension()
        .and_then(|s| s.to_str())
        .is_some_and(is_media_extension)
}

fn apply_shift(dt: DateTime<Local>, shift_minutes: i32) -> DateTime<Local> {
    if shift_minutes == 0 {
        dt
    } else {
        dt + Duration::minutes(shift_minutes as i64)
    }
}

fn process_single_file(
    path: &Path,
    file_name: String,
    relative_path: String,
    options: &FixOptions,
) -> (FileRecord, Option<String>) {
    let full_path = path.to_string_lossy().into_owned();
    let original_dt = get_file_mtime(path);
    let original_time = original_dt.map(format_local_time);

    let inferred = infer_time_for_disk_file(path, &file_name, None, options.strategy);
    let Some(inf) = inferred else {
        return (
            FileRecord {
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
            None,
        );
    };

    let target_dt = apply_shift(inf.datetime, options.timezone_shift_minutes);
    let target_time = Some(format_local_time(target_dt));
    let target_timestamp = Some(target_dt.timestamp());
    let already_synced = is_mtime_already_synced(original_dt, target_dt);

    if options.dry_run {
        return (
            FileRecord {
                file_name,
                relative_path,
                full_path,
                source: inf.source,
                source_detail: inf.detail,
                original_time,
                target_time,
                target_timestamp,
                status: if already_synced {
                    FileStatus::PreviewAlreadySynced
                } else {
                    FileStatus::PreviewReady
                },
                message: None,
            },
            None,
        );
    }

    if already_synced {
        return (
            FileRecord {
                file_name,
                relative_path,
                full_path,
                source: inf.source,
                source_detail: inf.detail,
                original_time,
                target_time,
                target_timestamp,
                status: FileStatus::SkippedAlreadySynced,
                message: Some("时间已准确，无需写入".to_string()),
            },
            None,
        );
    }

    match set_file_timestamp(
        path,
        target_dt,
        options.set_creation_time_windows,
        options.enable_root_fallback,
    ) {
        Ok(SetTimeOutcome::AppliedStandard) => (
            FileRecord {
                file_name,
                relative_path,
                full_path: full_path.clone(),
                source: inf.source,
                source_detail: inf.detail,
                original_time,
                target_time,
                target_timestamp,
                status: FileStatus::Fixed,
                message: None,
            },
            Some(full_path),
        ),
        Ok(SetTimeOutcome::AppliedViaRoot) => (
            FileRecord {
                file_name,
                relative_path,
                full_path: full_path.clone(),
                source: inf.source,
                source_detail: inf.detail,
                original_time,
                target_time,
                target_timestamp,
                status: FileStatus::FixedViaRoot,
                message: Some("通过 Root /data/media/0 回退修复".to_string()),
            },
            Some(full_path),
        ),
        Err(FixerError::PermissionDenied(msg)) => (
            FileRecord {
                file_name,
                relative_path,
                full_path,
                source: inf.source,
                source_detail: inf.detail,
                original_time,
                target_time,
                target_timestamp,
                status: FileStatus::PermissionDenied,
                message: Some(format!("权限受限 (请开启 Root 增强或使用模式一重新解压): {msg}")),
            },
            None,
        ),
        Err(err) => (
            FileRecord {
                file_name,
                relative_path,
                full_path,
                source: inf.source,
                source_detail: inf.detail,
                original_time,
                target_time,
                target_timestamp,
                status: FileStatus::Error,
                message: Some(err.to_string()),
            },
            None,
        ),
    }
}
