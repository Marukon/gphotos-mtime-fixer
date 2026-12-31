use std::path::PathBuf;

use chrono::Local;
use photo_fixer_core::{
    export_unrecognized_csv, extract_and_fix_zip, scan_and_fix_directory, FileRecord, FixOptions,
    FixReport,
};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Runtime};
use tauri_plugin_android_bridge::{
    AndroidBridgeExt, MediaProviderInfo, RebuildMediaStoreResponse, ScanMediaResponse,
    StoragePermissionStatus,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlatformInfo {
    pub os: String,
    pub is_android: bool,
    pub is_windows: bool,
    pub storage_granted: bool,
    pub sdk_int: i32,
    pub root_available: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TaskExecutionResponse {
    pub report: FixReport,
    pub media_scan: Option<ScanMediaResponse>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportCsvResponse {
    pub saved_path: Option<String>,
    pub csv_content: String,
    pub count: usize,
}

#[tauri::command]
pub async fn get_platform_info<R: Runtime>(app: AppHandle<R>) -> Result<PlatformInfo, String> {
    let os = std::env::consts::OS.to_string();
    let is_android = cfg!(target_os = "android");
    let is_windows = cfg!(target_os = "windows");

    let perm = app
        .android_bridge()
        .check_storage_permission()
        .unwrap_or(StoragePermissionStatus {
            granted: !is_android,
            sdk_int: 0,
            is_android,
        });

    let root = app
        .android_bridge()
        .check_root_available()
        .map(|r| r.available)
        .unwrap_or(false);

    Ok(PlatformInfo {
        os,
        is_android,
        is_windows,
        storage_granted: perm.granted,
        sdk_int: perm.sdk_int,
        root_available: root,
    })
}

#[tauri::command]
pub async fn request_android_storage_permission<R: Runtime>(
    app: AppHandle<R>,
) -> Result<StoragePermissionStatus, String> {
    app.android_bridge()
        .request_storage_permission()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn pick_zip_file<R: Runtime>(app: AppHandle<R>) -> Result<Option<String>, String> {
    #[cfg(target_os = "android")]
    {
        let res = app
            .android_bridge()
            .pick_zip_file()
            .map_err(|e| e.to_string())?;
        return Ok(if res.cancelled { None } else { res.path });
    }

    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_dialog::DialogExt;
        let picked = app
            .dialog()
            .file()
            .set_title("选择 Google Photos 导出的 ZIP 压缩包")
            .add_filter("ZIP 压缩包", &["zip", "ZIP"])
            .blocking_pick_file();

        Ok(picked.and_then(|fp| fp.into_path().ok().map(|p| p.to_string_lossy().into_owned())))
    }
}

#[tauri::command]
pub async fn pick_directory<R: Runtime>(
    app: AppHandle<R>,
    title: Option<String>,
) -> Result<Option<String>, String> {
    #[cfg(target_os = "android")]
    {
        let _ = title;
        let res = app
            .android_bridge()
            .pick_directory()
            .map_err(|e| e.to_string())?;
        return Ok(if res.cancelled { None } else { res.path });
    }

    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_dialog::DialogExt;
        let dialog_title = title.unwrap_or_else(|| "选择文件夹".to_string());
        let picked = app
            .dialog()
            .file()
            .set_title(dialog_title)
            .blocking_pick_folder();

        Ok(picked.and_then(|fp| fp.into_path().ok().map(|p| p.to_string_lossy().into_owned())))
    }
}

#[tauri::command]
pub async fn run_zip_fix<R: Runtime>(
    app: AppHandle<R>,
    zip_path: String,
    output_dir: String,
    options: FixOptions,
    auto_scan_media: bool,
) -> Result<TaskExecutionResponse, String> {
    let app_for_progress = app.clone();
    let zip_buf = PathBuf::from(&zip_path);
    let out_buf = PathBuf::from(&output_dir);
    let opts_clone = options.clone();

    let report = tauri::async_runtime::spawn_blocking(move || {
        extract_and_fix_zip(&zip_buf, &out_buf, &opts_clone, |evt| {
            let _ = app_for_progress.emit("task-progress", evt);
        })
    })
    .await
    .map_err(|e| format!("后台任务执行中断: {e}"))?
    .map_err(|e| e.to_string())?;

    let media_scan = if !options.dry_run && auto_scan_media && !report.touched_paths.is_empty() {
        app.android_bridge()
            .scan_media_files(report.touched_paths.clone())
            .ok()
    } else {
        None
    };

    Ok(TaskExecutionResponse { report, media_scan })
}

#[tauri::command]
pub async fn run_dir_fix<R: Runtime>(
    app: AppHandle<R>,
    target_dir: String,
    options: FixOptions,
    auto_scan_media: bool,
) -> Result<TaskExecutionResponse, String> {
    let app_for_progress = app.clone();
    let dir_buf = PathBuf::from(&target_dir);
    let opts_clone = options.clone();

    let report = tauri::async_runtime::spawn_blocking(move || {
        scan_and_fix_directory(&dir_buf, &opts_clone, |evt| {
            let _ = app_for_progress.emit("task-progress", evt);
        })
    })
    .await
    .map_err(|e| format!("后台任务执行中断: {e}"))?
    .map_err(|e| e.to_string())?;

    let media_scan = if !options.dry_run && auto_scan_media && !report.touched_paths.is_empty() {
        app.android_bridge()
            .scan_media_files(report.touched_paths.clone())
            .ok()
    } else {
        None
    };

    Ok(TaskExecutionResponse { report, media_scan })
}

#[tauri::command]
pub async fn export_unrecognized_report<R: Runtime>(
    app: AppHandle<R>,
    records: Vec<FileRecord>,
) -> Result<ExportCsvResponse, String> {
    let count = records
        .iter()
        .filter(|r| r.status == photo_fixer_core::FileStatus::Unrecognized)
        .count();
    let csv_content = export_unrecognized_csv(&records);
    let default_name = format!(
        "unrecognized_photos_{}.csv",
        Local::now().format("%Y%m%d_%H%M%S")
    );

    #[cfg(target_os = "android")]
    {
        let _ = app;
        let out_path = PathBuf::from("/storage/emulated/0/Download").join(&default_name);
        // Prepend UTF-8 BOM so Excel/WPS on Windows & Android displays Chinese cleanly.
        let mut with_bom = String::from("\u{FEFF}");
        with_bom.push_str(&csv_content);
        let saved_path = match std::fs::write(&out_path, with_bom) {
            Ok(()) => Some(out_path.to_string_lossy().into_owned()),
            Err(_) => None,
        };
        return Ok(ExportCsvResponse {
            saved_path,
            csv_content,
            count,
        });
    }

    #[cfg(not(target_os = "android"))]
    {
        use tauri_plugin_dialog::DialogExt;
        let save_target = app
            .dialog()
            .file()
            .set_title("导出未识别文件列表 (CSV)")
            .set_file_name(&default_name)
            .add_filter("CSV 表格", &["csv"])
            .blocking_save_file();

        let saved_path = if let Some(fp) = save_target {
            if let Ok(path) = fp.into_path() {
                let mut with_bom = String::from("\u{FEFF}");
                with_bom.push_str(&csv_content);
                std::fs::write(&path, with_bom).map_err(|e| format!("保存 CSV 失败: {e}"))?;
                Some(path.to_string_lossy().into_owned())
            } else {
                None
            }
        } else {
            None
        };

        Ok(ExportCsvResponse {
            saved_path,
            csv_content,
            count,
        })
    }
}

#[tauri::command]
pub async fn detect_android_media_provider<R: Runtime>(
    app: AppHandle<R>,
) -> Result<MediaProviderInfo, String> {
    app.android_bridge()
        .detect_media_provider_package()
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn rebuild_android_media_store<R: Runtime>(
    app: AppHandle<R>,
    package_name: String,
) -> Result<RebuildMediaStoreResponse, String> {
    app.android_bridge()
        .rebuild_media_store(package_name)
        .map_err(|e| e.to_string())
}
