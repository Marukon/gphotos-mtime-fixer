mod commands;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_android_bridge::init())
        .invoke_handler(tauri::generate_handler![
            commands::get_platform_info,
            commands::request_android_storage_permission,
            commands::pick_zip_file,
            commands::pick_directory,
            commands::run_zip_fix,
            commands::run_dir_fix,
            commands::export_unrecognized_report,
            commands::detect_android_media_provider,
            commands::rebuild_android_media_store,
        ])
        .run(tauri::generate_context!())
        .expect("error while running GPhotos Time Fixer");
}
