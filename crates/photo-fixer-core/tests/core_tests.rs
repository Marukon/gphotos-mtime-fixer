use std::fs::{self, File};
use std::io::{Cursor, Write};

use chrono::{Datelike, TimeZone, Timelike, Utc};
use photo_fixer_core::{
    export_unrecognized_csv, extract_and_fix_zip, get_file_mtime, map_to_android_root_path,
    parse_generic_filename, parse_known_filename, parse_takeout_json_str, read_image_exif,
    read_video_creation_time, scan_and_fix_directory, FileStatus, FixOptions, InferenceStrategy,
    TimeSource,
};
use tempfile::TempDir;
use zip::write::SimpleFileOptions;
use zip::ZipWriter;

/// Helper: constructs a minimal valid JPEG containing an EXIF APP1 segment with DateTimeOriginal.
fn build_minimal_exif_jpeg(datetime_original: &str) -> Vec<u8> {
    // Minimal little-endian TIFF header + IFD0 pointing to ExifIFD with DateTimeOriginal (0x9003)
    let dt_bytes = format!("{datetime_original}\0").into_bytes();
    assert_eq!(dt_bytes.len(), 20);

    let mut tiff = Vec::new();
    // TIFF header: "II", 42, IFD0 offset = 8
    tiff.extend_from_slice(b"II");
    tiff.extend_from_slice(&42u16.to_le_bytes());
    tiff.extend_from_slice(&8u32.to_le_bytes());

    // IFD0 at offset 8: 1 entry (ExifIFDPointer = 0x8769)
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x8769u16.to_le_bytes()); // Tag: ExifIFDPointer
    tiff.extend_from_slice(&4u16.to_le_bytes()); // Type: LONG
    tiff.extend_from_slice(&1u32.to_le_bytes()); // Count: 1
    let exif_ifd_offset: u32 = 8 + 2 + 12 + 4; // = 26
    tiff.extend_from_slice(&exif_ifd_offset.to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes()); // Next IFD = 0

    // ExifIFD at offset 26: 1 entry (DateTimeOriginal = 0x9003)
    tiff.extend_from_slice(&1u16.to_le_bytes());
    tiff.extend_from_slice(&0x9003u16.to_le_bytes()); // Tag: DateTimeOriginal
    tiff.extend_from_slice(&2u16.to_le_bytes()); // Type: ASCII
    tiff.extend_from_slice(&20u32.to_le_bytes()); // Count: 20
    let dt_value_offset: u32 = exif_ifd_offset + 2 + 12 + 4; // = 44
    tiff.extend_from_slice(&dt_value_offset.to_le_bytes());
    tiff.extend_from_slice(&0u32.to_le_bytes()); // Next IFD = 0

    // Value at offset 44
    tiff.extend_from_slice(&dt_bytes);

    // Wrap into JPEG SOI + APP1(Exif\0\0 + tiff) + EOI
    let mut app1_payload = Vec::new();
    app1_payload.extend_from_slice(b"Exif\0\0");
    app1_payload.extend_from_slice(&tiff);
    let app1_len = (app1_payload.len() + 2) as u16;

    let mut jpeg = Vec::new();
    jpeg.extend_from_slice(&[0xFF, 0xD8]); // SOI
    jpeg.extend_from_slice(&[0xFF, 0xE1]); // APP1
    jpeg.extend_from_slice(&app1_len.to_be_bytes());
    jpeg.extend_from_slice(&app1_payload);
    jpeg.extend_from_slice(&[0xFF, 0xD9]); // EOI
    jpeg
}

/// Helper: constructs a minimal MP4 with `ftyp`, dummy `mdat`, and `moov/mvhd` (version 0).
fn build_minimal_mp4_mvhd_v0(mac_creation_time: u32) -> Vec<u8> {
    let mut out = Vec::new();

    // ftyp box (16 bytes)
    out.extend_from_slice(&16u32.to_be_bytes());
    out.extend_from_slice(b"ftyp");
    out.extend_from_slice(b"isom");
    out.extend_from_slice(&0u32.to_be_bytes());

    // mdat box (16 bytes dummy media payload)
    out.extend_from_slice(&16u32.to_be_bytes());
    out.extend_from_slice(b"mdat");
    out.extend_from_slice(&[0u8; 8]);

    // mvhd box (version 0): 8 byte header + 4 byte ver/flags + 4 byte creation + 4 byte mod + padding
    let mut mvhd = Vec::new();
    let mvhd_size: u32 = 8 + 100;
    mvhd.extend_from_slice(&mvhd_size.to_be_bytes());
    mvhd.extend_from_slice(b"mvhd");
    mvhd.extend_from_slice(&[0u8; 4]); // version 0, flags 0
    mvhd.extend_from_slice(&mac_creation_time.to_be_bytes());
    mvhd.extend_from_slice(&mac_creation_time.to_be_bytes());
    mvhd.resize(mvhd_size as usize, 0);

    // moov box wrapping mvhd
    let moov_size: u32 = 8 + mvhd.len() as u32;
    out.extend_from_slice(&moov_size.to_be_bytes());
    out.extend_from_slice(b"moov");
    out.extend_from_slice(&mvhd);

    out
}

#[test]
fn test_all_five_known_filename_formats() {
    // 1a. IMG20260423115523.jpg
    let r1 = parse_known_filename("IMG20260423115523.jpg").expect("Rule 1 lowercase ext");
    assert_eq!(r1.source, TimeSource::KnownFilename);
    assert_eq!(
        (
            r1.datetime.year(),
            r1.datetime.month(),
            r1.datetime.day(),
            r1.datetime.hour(),
            r1.datetime.minute(),
            r1.datetime.second()
        ),
        (2026, 4, 23, 11, 55, 23)
    );

    // 1b. IMG20261230202111.JPG (uppercase extension)
    let r1b = parse_known_filename("IMG20261230202111.JPG").expect("Rule 1 uppercase ext");
    assert_eq!(
        (
            r1b.datetime.year(),
            r1b.datetime.month(),
            r1b.datetime.day(),
            r1b.datetime.hour(),
            r1b.datetime.minute(),
            r1b.datetime.second()
        ),
        (2026, 12, 30, 20, 21, 11)
    );

    // 2. VID20261016194259.mp4
    let r2 = parse_known_filename("VID20261016194259.mp4").expect("Rule 2 VID");
    assert_eq!(
        (
            r2.datetime.year(),
            r2.datetime.month(),
            r2.datetime.day(),
            r2.datetime.hour(),
            r2.datetime.minute(),
            r2.datetime.second()
        ),
        (2026, 10, 16, 19, 42, 59)
    );

    // 3. IMG_20260506_185316.jpg
    let r3 = parse_known_filename("IMG_20260506_185316.jpg").expect("Rule 3 IMG_underscore");
    assert_eq!(
        (
            r3.datetime.year(),
            r3.datetime.month(),
            r3.datetime.day(),
            r3.datetime.hour(),
            r3.datetime.minute(),
            r3.datetime.second()
        ),
        (2026, 5, 6, 18, 53, 16)
    );

    // 4. Screenshot_2026-05-31-18-52-08-05_e39d2c7de19156b0683cd93e8735f348.jpg
    let r4 = parse_known_filename(
        "Screenshot_2026-05-31-18-52-08-05_e39d2c7de19156b0683cd93e8735f348.jpg",
    )
    .expect("Rule 4 Screenshot");
    assert_eq!(
        (
            r4.datetime.year(),
            r4.datetime.month(),
            r4.datetime.day(),
            r4.datetime.hour(),
            r4.datetime.minute(),
            r4.datetime.second()
        ),
        (2026, 5, 31, 18, 52, 8)
    );

    // 5a & 5b. Mmexport1776262106957.jpg / mmexport1776262106957.jpg
    let r5a = parse_known_filename("Mmexport1776262106957.jpg").expect("Rule 5 capitalized");
    let r5b = parse_known_filename("mmexport1776262106957.jpg").expect("Rule 5 lowercase");
    assert_eq!(r5a.datetime.timestamp(), 1_776_262_106);
    assert_eq!(r5b.datetime.timestamp(), 1_776_262_106);
}

#[test]
fn test_generic_filename_fallback_and_hash_protection() {
    // WeChat camera 13-digit ms
    let wx = parse_generic_filename("wx_camera_1776262106957.jpg").expect("wx_camera");
    assert_eq!(wx.source, TimeSource::GenericFilename);
    assert_eq!(wx.datetime.timestamp(), 1_776_262_106);

    // Pixel PXL (UTC -> Local)
    let pxl = parse_generic_filename("PXL_20260506_105316123.jpg").expect("PXL");
    let expected_utc = Utc.with_ymd_and_hms(2026, 5, 6, 10, 53, 16).unwrap();
    assert_eq!(pxl.datetime.timestamp(), expected_utc.timestamp());

    // Separated datetime with Chinese prefix
    let cn = parse_generic_filename("旅行照片 2025-11-08 14.30.22.png").expect("Chinese separated");
    assert_eq!(
        (cn.datetime.year(), cn.datetime.month(), cn.datetime.day()),
        (2025, 11, 8)
    );

    // Hash and invalid dates MUST be rejected
    assert!(parse_generic_filename("e39d2c7de19156b0683cd93e8735f348.jpg").is_none());
    assert!(parse_generic_filename("a1776262106957deadbeefcafe123456.jpg").is_none());
    assert!(parse_known_filename("IMG19850101120000.jpg").is_none());
    assert!(parse_known_filename("IMG20261332999999.jpg").is_none());
    assert!(parse_generic_filename("DSC00123.jpg").is_none());
}

#[test]
fn test_exif_and_mp4_metadata_readers() {
    let jpeg = build_minimal_exif_jpeg("2025:08:15 09:30:45");
    let exif_res = read_image_exif(&mut Cursor::new(&jpeg)).expect("should read EXIF");
    assert_eq!(exif_res.source, TimeSource::ExifDateTimeOriginal);
    assert_eq!(
        (
            exif_res.datetime.year(),
            exif_res.datetime.month(),
            exif_res.datetime.day(),
            exif_res.datetime.hour(),
            exif_res.datetime.minute(),
            exif_res.datetime.second()
        ),
        (2025, 8, 15, 9, 30, 45)
    );

    // Valid MP4 creation_time: 2026-06-01T12:00:00Z
    let target_unix = Utc
        .with_ymd_and_hms(2026, 6, 1, 12, 0, 0)
        .unwrap()
        .timestamp() as u64;
    let mac_secs = (target_unix + 2_082_844_800) as u32;
    let mp4 = build_minimal_mp4_mvhd_v0(mac_secs);
    let vid_res = read_video_creation_time(&mut Cursor::new(&mp4)).expect("should read MP4 mvhd");
    assert_eq!(vid_res.source, TimeSource::VideoCreationTime);
    assert_eq!(vid_res.datetime.timestamp(), target_unix as i64);

    // Invalid default timestamps (1904-01-01 = 0, and 1970-01-01 = 2_082_844_800) must be filtered
    let mp4_1904 = build_minimal_mp4_mvhd_v0(0);
    assert!(read_video_creation_time(&mut Cursor::new(&mp4_1904)).is_none());

    let mp4_1970 = build_minimal_mp4_mvhd_v0(2_082_844_800);
    assert!(read_video_creation_time(&mut Cursor::new(&mp4_1970)).is_none());
}

#[test]
fn test_takeout_json_parsing() {
    let json = r#"{
        "title": "random_name.jpg",
        "photoTakenTime": {
            "timestamp": "1776262106",
            "formatted": "Apr 15, 2026, 2:08:26 PM UTC"
        }
    }"#;
    let res = parse_takeout_json_str(json).expect("should parse Takeout JSON");
    assert_eq!(res.source, TimeSource::TakeoutJson);
    assert_eq!(res.datetime.timestamp(), 1_776_262_106);
}

#[test]
fn test_zip_mode_dry_run_and_apply_with_chinese_paths() {
    let tmp = TempDir::new().unwrap();
    let zip_path = tmp.path().join("谷歌相册 2026 导出.zip");
    let out_dir = tmp.path().join("解压输出 目录");

    let jpeg_bytes = build_minimal_exif_jpeg("2025:07:20 16:45:00");
    let takeout_json = r#"{"photoTakenTime":{"timestamp":"1776262106"}}"#;

    // Build test ZIP archive
    {
        let file = File::create(&zip_path).unwrap();
        let mut zw = ZipWriter::new(file);
        let opts = SimpleFileOptions::default();

        zw.start_file("Takeout/2026 日本旅行/IMG20260423115523.jpg", opts)
            .unwrap();
        zw.write_all(b"fake-img-content").unwrap();

        zw.start_file("Takeout/2026 日本旅行/无规律命名.jpg", opts)
            .unwrap();
        zw.write_all(&jpeg_bytes).unwrap();

        zw.start_file("Takeout/微信图片/random_takeout.jpg", opts)
            .unwrap();
        zw.write_all(b"raw-bytes-untouched").unwrap();

        zw.start_file("Takeout/微信图片/random_takeout.jpg.json", opts)
            .unwrap();
        zw.write_all(takeout_json.as_bytes()).unwrap();

        zw.start_file("Takeout/未识别/mystery_file.jpg", opts)
            .unwrap();
        zw.write_all(b"no-exif-no-date").unwrap();

        zw.finish().unwrap();
    }

    // 1. Dry-Run must NOT create output_dir or write any files
    let dry_opts = FixOptions {
        dry_run: true,
        strategy: InferenceStrategy::FilenameFirst,
        ..Default::default()
    };
    let dry_report = extract_and_fix_zip(&zip_path, &out_dir, &dry_opts, |_| {}).unwrap();
    assert!(!out_dir.exists(), "Dry-run must never create output dir");
    assert_eq!(dry_report.summary.total_files, 4);
    assert_eq!(dry_report.summary.known_filename_hits, 1);
    assert_eq!(dry_report.summary.exif_video_hits, 1);
    assert_eq!(dry_report.summary.takeout_json_hits, 1);
    assert_eq!(dry_report.summary.unrecognized, 1);

    // 2. Apply mode extracts files, leaves bytes 100% untouched, and fixes mtime immediately
    let apply_opts = FixOptions {
        dry_run: false,
        strategy: InferenceStrategy::FilenameFirst,
        ..Default::default()
    };
    let report = extract_and_fix_zip(&zip_path, &out_dir, &apply_opts, |_| {}).unwrap();
    assert_eq!(report.summary.fixed_count, 3);
    assert_eq!(report.summary.unrecognized, 1);

    // Verify EXIF file content is byte-for-byte identical (iron rule: never modify file data)
    let extracted_exif = out_dir.join("Takeout/2026 日本旅行/无规律命名.jpg");
    assert_eq!(fs::read(&extracted_exif).unwrap(), jpeg_bytes);
    let mtime = get_file_mtime(&extracted_exif).unwrap();
    assert_eq!(
        (mtime.year(), mtime.month(), mtime.day(), mtime.hour(), mtime.minute()),
        (2025, 7, 20, 16, 45)
    );

    // Verify CSV export contains only unrecognized file
    let csv = export_unrecognized_csv(&report.records);
    assert!(csv.contains("mystery_file.jpg"));
    assert!(!csv.contains("IMG20260423115523.jpg"));
}

#[test]
fn test_directory_batch_fix_and_strategy_switch() {
    let tmp = TempDir::new().unwrap();
    let sub = tmp.path().join("子目录 照片");
    fs::create_dir_all(&sub).unwrap();

    // File with BOTH known filename (2026-04-23) AND EXIF (2024-01-02) to verify strategy priority!
    let dual_path = sub.join("IMG20260423115523.jpg");
    let jpeg_bytes = build_minimal_exif_jpeg("2024:01:02 03:04:05");
    fs::write(&dual_path, &jpeg_bytes).unwrap();

    // FilenameFirst picks 2026-04-23 without opening EXIF
    let ff_report = scan_and_fix_directory(
        tmp.path(),
        &FixOptions {
            dry_run: true,
            strategy: InferenceStrategy::FilenameFirst,
            ..Default::default()
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(ff_report.records[0].source, TimeSource::KnownFilename);
    assert_eq!(
        ff_report.records[0].target_time.as_deref(),
        Some("2026-04-23 11:55:23")
    );

    // MetadataFirst picks EXIF 2024-01-02
    let mf_report = scan_and_fix_directory(
        tmp.path(),
        &FixOptions {
            dry_run: false,
            strategy: InferenceStrategy::MetadataFirst,
            timezone_shift_minutes: 60, // +1 hour fine-tune
            ..Default::default()
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(mf_report.records[0].source, TimeSource::ExifDateTimeOriginal);
    assert_eq!(mf_report.records[0].status, FileStatus::Fixed);
    assert_eq!(
        mf_report.records[0].target_time.as_deref(),
        Some("2024-01-02 04:04:05")
    );

    // Verify file content untouched
    assert_eq!(fs::read(&dual_path).unwrap(), jpeg_bytes);
    let mtime = get_file_mtime(&dual_path).unwrap();
    assert_eq!(mtime.year(), 2024);
    assert_eq!(mtime.hour(), 4);
}

#[test]
fn test_android_root_path_mapping() {
    assert_eq!(
        map_to_android_root_path(std::path::Path::new(
            "/storage/emulated/0/DCIM/谷歌相册/IMG20260423115523.jpg"
        )),
        "/data/media/0/DCIM/谷歌相册/IMG20260423115523.jpg"
    );
    assert_eq!(
        map_to_android_root_path(std::path::Path::new("/sdcard/Pictures/a.jpg")),
        "/data/media/0/Pictures/a.jpg"
    );
}
