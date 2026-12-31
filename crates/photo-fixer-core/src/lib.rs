pub mod exif_reader;
pub mod parser;
pub mod scanner;
pub mod time_setter;
pub mod types;
pub mod zip_extractor;

pub use exif_reader::{
    parse_takeout_json_str, read_image_exif, read_metadata_from_path, read_metadata_from_reader,
    read_takeout_json_for_path, read_video_creation_time,
};
pub use parser::{parse_generic_filename, parse_known_filename};
pub use scanner::scan_and_fix_directory;
pub use time_setter::{
    get_file_mtime, is_mtime_already_synced, map_to_android_root_path, set_file_timestamp,
    SetTimeOutcome,
};
pub use types::{
    FileRecord, FileStatus, FixOptions, FixReport, FixerError, InferredTime, InferenceStrategy,
    ProgressEvent, ScanSummary, TimeSource,
};
pub use zip_extractor::{extract_and_fix_zip, infer_time_for_disk_file};

/// Formats unrecognized records from a report into a UTF-8 CSV string for export.
pub fn export_unrecognized_csv(records: &[FileRecord]) -> String {
    let mut out = String::from("文件名,相对路径,完整路径,原始时间,状态说明\n");
    for r in records
        .iter()
        .filter(|r| r.status == FileStatus::Unrecognized)
    {
        let orig = r.original_time.as_deref().unwrap_or("");
        let msg = r.message.as_deref().unwrap_or("");
        out.push_str(&format!(
            "{},{},{},{},{}\n",
            csv_escape(&r.file_name),
            csv_escape(&r.relative_path),
            csv_escape(&r.full_path),
            csv_escape(orig),
            csv_escape(msg),
        ));
    }
    out
}

fn csv_escape(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}
