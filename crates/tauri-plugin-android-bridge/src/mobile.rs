use serde::de::DeserializeOwned;
use tauri::{
    plugin::{PluginApi, PluginHandle},
    AppHandle, Runtime,
};

use crate::models::*;

#[cfg(target_os = "android")]
const PLUGIN_IDENTIFIER: &str = "com.marukon.gphotosfixer.bridge";

pub fn init<R: Runtime, C: DeserializeOwned>(
    _app: &AppHandle<R>,
    api: PluginApi<R, C>,
) -> crate::Result<AndroidBridge<R>> {
    #[cfg(target_os = "android")]
    let handle = api.register_android_plugin(PLUGIN_IDENTIFIER, "AndroidBridgePlugin")?;
    #[cfg(target_os = "ios")]
    let handle = api.register_ios_plugin(init_plugin_android_bridge)?;
    Ok(AndroidBridge(handle))
}

/// Mobile implementation calling AndroidBridgePlugin.kt commands via JNI.
pub struct AndroidBridge<R: Runtime>(PluginHandle<R>);

impl<R: Runtime> AndroidBridge<R> {
    pub fn check_storage_permission(&self) -> crate::Result<StoragePermissionStatus> {
        self.0
            .run_mobile_plugin("checkStoragePermission", ())
            .map_err(Into::into)
    }

    pub fn request_storage_permission(&self) -> crate::Result<StoragePermissionStatus> {
        self.0
            .run_mobile_plugin("requestStoragePermission", ())
            .map_err(Into::into)
    }

    pub fn pick_directory(&self) -> crate::Result<PickPathResponse> {
        self.0
            .run_mobile_plugin("pickDirectory", ())
            .map_err(Into::into)
    }

    pub fn pick_zip_file(&self) -> crate::Result<PickPathResponse> {
        self.0
            .run_mobile_plugin("pickZipFile", ())
            .map_err(Into::into)
    }

    pub fn scan_media_files(&self, paths: Vec<String>) -> crate::Result<ScanMediaResponse> {
        self.0
            .run_mobile_plugin("scanMediaFiles", ScanMediaRequest { paths })
            .map_err(Into::into)
    }

    pub fn check_root_available(&self) -> crate::Result<RootStatusResponse> {
        self.0
            .run_mobile_plugin("checkRootAvailable", ())
            .map_err(Into::into)
    }

    pub fn detect_media_provider_package(&self) -> crate::Result<MediaProviderInfo> {
        self.0
            .run_mobile_plugin("detectMediaProviderPackage", ())
            .map_err(Into::into)
    }

    pub fn rebuild_media_store(
        &self,
        package_name: String,
    ) -> crate::Result<RebuildMediaStoreResponse> {
        self.0
            .run_mobile_plugin(
                "rebuildMediaStore",
                RebuildMediaStoreRequest { package_name },
            )
            .map_err(Into::into)
    }
}
