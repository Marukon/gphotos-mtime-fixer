use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Controls the order in which time inference strategies are executed.
///
/// - `FilenameFirst` (recommended default): Checks high-confidence known filename rules
///   in-memory first (zero file I/O), then falls back to EXIF/video metadata, generic
///   filename inference, and Google Takeout JSON.
/// - `MetadataFirst`: Always reads internal EXIF/MP4 metadata first, then known filename
///   rules, generic filename inference, and Google Takeout JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum InferenceStrategy {
    #[default]
    FilenameFirst,
    MetadataFirst,
}

/// Identifies which inference rule produced the target timestamp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TimeSource {
    ExifDateTimeOriginal,
    ExifCreateDate,
    VideoCreationTime,
    KnownFilename,
    GenericFilename,
    TakeoutJson,
    Unknown,
}

impl TimeSource {
    pub fn is_metadata(self) -> bool {
        matches!(
            self,
            Self::ExifDateTimeOriginal | Self::ExifCreateDate | Self::VideoCreationTime
        )
    }
}

/// Result status for a single processed media file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileStatus {
    /// Dry-run: valid timestamp inferred and ready to apply.
    PreviewReady,
    /// Dry-run: file mtime already matches the inferred timestamp (within ±2s).
    PreviewAlreadySynced,
    /// Applied: mtime (and CreationTime on Windows) updated successfully.
    Fixed,
    /// Applied via Android Root `/data/media/0/...` fallback.
    FixedViaRoot,
    /// Skipped: file mtime was already accurate.
    SkippedAlreadySynced,
    /// No timestamp could be inferred from metadata, filename, or Takeout JSON.
    Unrecognized,
    /// Hit EPERM / Operation not permitted (e.g. Android FUSE on existing file).
    PermissionDenied,
    /// Other filesystem or archive error.
    Error,
}

/// Internal result of time inference before applying timezone shift or filesystem write.
#[derive(Debug, Clone)]
pub struct InferredTime {
    pub datetime: DateTime<Local>,
    pub source: TimeSource,
    pub detail: String,
}

/// Per-file preview or execution record displayed in the GUI table.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileRecord {
    pub file_name: String,
    pub relative_path: String,
    pub full_path: String,
    pub source: TimeSource,
    pub source_detail: String,
    pub original_time: Option<String>,
    pub target_time: Option<String>,
    pub target_timestamp: Option<i64>,
    pub status: FileStatus,
    pub message: Option<String>,
}

/// Aggregate statistics shown in the GUI summary cards.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ScanSummary {
    pub total_files: usize,
    pub exif_video_hits: usize,
    pub known_filename_hits: usize,
    pub generic_filename_hits: usize,
    pub takeout_json_hits: usize,
    pub unrecognized: usize,
    pub fixed_count: usize,
    pub fixed_via_root_count: usize,
    pub already_synced_count: usize,
    pub permission_denied_count: usize,
    pub error_count: usize,
    pub elapsed_ms: u64,
}

/// Complete report returned by both Mode 1 (ZIP extract & fix) and Mode 2 (batch dir fix).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FixReport {
    pub summary: ScanSummary,
    pub records: Vec<FileRecord>,
    /// Absolute paths of files created or modified on disk (for Android MediaScannerConnection).
    pub touched_paths: Vec<String>,
}

/// User-configurable options passed from GUI to core engine.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FixOptions {
    /// When true, scans/inspects and returns preview records without writing to disk.
    pub dry_run: bool,
    /// Order of filename vs EXIF/video metadata inference.
    pub strategy: InferenceStrategy,
    /// Optional fine-tuning offset in minutes applied to inferred timestamps (default: 0).
    pub timezone_shift_minutes: i32,
    /// On Windows, synchronize CreationTime alongside LastWriteTime (default: true).
    pub set_creation_time_windows: bool,
    /// On Android, fall back to `/data/media/0/...` via `su` on EPERM (default: false).
    pub enable_root_fallback: bool,
    /// Whether to also process non-media files (default: false).
    pub include_non_media: bool,
    /// In ZIP mode, skip extracting Google Takeout `.json` sidecar files to target dir.
    pub skip_json_sidecars: bool,
}

impl Default for FixOptions {
    fn default() -> Self {
        Self {
            dry_run: true,
            strategy: InferenceStrategy::FilenameFirst,
            timezone_shift_minutes: 0,
            set_creation_time_windows: true,
            enable_root_fallback: false,
            include_non_media: false,
            skip_json_sidecars: false,
        }
    }
}

/// Real-time progress update emitted to the GUI during long operations.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProgressEvent {
    pub processed: usize,
    pub total: usize,
    pub current_file: String,
    pub phase: String,
}

/// Core library error type.
#[derive(Debug, Error)]
pub enum FixerError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("Invalid path: {0}")]
    InvalidPath(String),
    #[error("Permission denied (Operation not permitted): {0}")]
    PermissionDenied(String),
    #[error("Root fallback failed: {0}")]
    RootFallbackFailed(String),
}

/// Known photo extensions (case-insensitive).
pub const IMAGE_EXTENSIONS: &[&str] = &[
    "jpg", "jpeg", "heic", "heif", "webp", "png", "tif", "tiff", "dng", "gif", "bmp", "avif",
    "cr2", "nef", "arw", "rw2", "orf",
];

/// Known video extensions (case-insensitive).
pub const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mov", "m4v", "3gp", "3g2", "mkv", "avi", "webm", "mts", "m2ts", "ts", "flv", "wmv",
];

pub fn is_image_extension(ext: &str) -> bool {
    let lower = ext.to_ascii_lowercase();
    IMAGE_EXTENSIONS.contains(&lower.as_str())
}

pub fn is_video_extension(ext: &str) -> bool {
    let lower = ext.to_ascii_lowercase();
    VIDEO_EXTENSIONS.contains(&lower.as_str())
}

pub fn is_media_extension(ext: &str) -> bool {
    is_image_extension(ext) || is_video_extension(ext)
}

pub fn format_local_time(dt: DateTime<Local>) -> String {
    dt.format("%Y-%m-%d %H:%M:%S").to_string()
}

pub fn format_system_time(st: std::time::SystemTime) -> String {
    let dt: DateTime<Local> = st.into();
    format_local_time(dt)
}
