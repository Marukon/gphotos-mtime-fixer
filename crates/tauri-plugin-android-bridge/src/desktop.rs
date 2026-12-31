use serde::de::DeserializeOwned;
use tauri::{plugin::PluginApi, AppHandle, Runtime};

use crate::models::*;

pub fn init<R: Runtime, C: DeserializeOwned>(
    app: &AppHandle<R>,
    _api: PluginApi<R, C>,
) -> crate::Result<AndroidBridge<R>> {
    Ok(AndroidBridge(app.clone()))
}

/// Desktop implementation of AndroidBridge (graceful no-ops for Windows/Linux/macOS).
pub struct AndroidBridge<R: Runtime>(AppHandle<R>);

impl<R: Runtime> AndroidBridge<R> {
    pub fn check_storage_permission(&self) -> crate::Result<StoragePermissionStatus> {
        Ok(StoragePermissionStatus {
            granted: true,
            sdk_int: 0,
            is_android: false,
        })
    }

    pub fn request_storage_permission(&self) -> crate::Result<StoragePermissionStatus> {
        self.check_storage_permission()
    }

    pub fn pick_directory(&self) -> crate::Result<PickPathResponse> {
        Ok(PickPathResponse {
            path: None,
            cancelled: true,
        })
    }

    pub fn pick_zip_file(&self) -> crate::Result<PickPathResponse> {
        Ok(PickPathResponse {
            path: None,
            cancelled: true,
        })
    }

    pub fn scan_media_files(&self, paths: Vec<String>) -> crate::Result<ScanMediaResponse> {
        let count = paths.len();
        Ok(ScanMediaResponse {
            scanned_count: count,
            total_count: count,
        })
    }

    pub fn check_root_available(&self) -> crate::Result<RootStatusResponse> {
        Ok(RootStatusResponse { available: false })
    }

    pub fn detect_media_provider_package(&self) -> crate::Result<MediaProviderInfo> {
        Ok(MediaProviderInfo {
            package_name: None,
            candidates: Vec::new(),
        })
    }

    pub fn rebuild_media_store(&self, _package_name: String) -> crate::Result<RebuildMediaStoreResponse> {
        Ok(RebuildMediaStoreResponse {
            success: false,
            output: "仅 Android 设备支持媒体库索引重建".to_string(),
        })
    }
}
