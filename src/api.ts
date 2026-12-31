import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import type {
  ExportCsvResponse,
  FileRecord,
  FixOptions,
  MediaProviderInfo,
  PlatformInfo,
  ProgressEvent,
  RebuildMediaStoreResponse,
  TaskExecutionResponse,
} from './types';

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export async function getPlatformInfo(): Promise<PlatformInfo> {
  if (!isTauriRuntime()) {
    return {
      os: 'preview',
      isAndroid: false,
      isWindows: true,
      storageGranted: true,
      sdkInt: 0,
      rootAvailable: false,
    };
  }
  return invoke<PlatformInfo>('get_platform_info');
}

export async function requestAndroidStoragePermission(): Promise<{ granted: boolean }> {
  if (!isTauriRuntime()) {
    return { granted: true };
  }
  return invoke<{ granted: boolean }>('request_android_storage_permission');
}

export async function pickZipFile(): Promise<string | null> {
  if (!isTauriRuntime()) {
    return 'D:/Downloads/takeout-20260601-谷歌相册.zip';
  }
  return invoke<string | null>('pick_zip_file');
}

export async function pickDirectory(title?: string): Promise<string | null> {
  if (!isTauriRuntime()) {
    return title?.includes('输出')
      ? 'D:/Pictures/谷歌相册已修复'
      : 'D:/Pictures/谷歌相册解压目录';
  }
  return invoke<string | null>('pick_directory', { title: title ?? null });
}

export async function listenTaskProgress(
  handler: (event: ProgressEvent) => void,
): Promise<UnlistenFn> {
  if (!isTauriRuntime()) {
    return () => {};
  }
  return listen<ProgressEvent>('task-progress', (evt) => handler(evt.payload));
}

export async function runZipFix(
  zipPath: string,
  outputDir: string,
  options: FixOptions,
  autoScanMedia: boolean,
  onDemoProgress?: (evt: ProgressEvent) => void,
): Promise<TaskExecutionResponse> {
  if (!isTauriRuntime()) {
    return runDemoSimulation(options, onDemoProgress, outputDir);
  }
  return invoke<TaskExecutionResponse>('run_zip_fix', {
    zipPath,
    outputDir,
    options,
    autoScanMedia,
  });
}

export async function runDirFix(
  targetDir: string,
  options: FixOptions,
  autoScanMedia: boolean,
  onDemoProgress?: (evt: ProgressEvent) => void,
): Promise<TaskExecutionResponse> {
  if (!isTauriRuntime()) {
    return runDemoSimulation(options, onDemoProgress, targetDir);
  }
  return invoke<TaskExecutionResponse>('run_dir_fix', {
    targetDir,
    options,
    autoScanMedia,
  });
}

export async function exportUnrecognizedReport(
  records: FileRecord[],
): Promise<ExportCsvResponse> {
  if (!isTauriRuntime()) {
    const unrecognized = records.filter((r) => r.status === 'unrecognized');
    const lines = ['文件名,相对路径,完整路径,原始时间,状态说明'];
    for (const r of unrecognized) {
      lines.push(
        `"${r.file_name}","${r.relative_path}","${r.full_path}","${r.original_time ?? ''}","${r.message ?? ''}"`,
      );
    }
    const csvContent = lines.join('\n');
    const blob = new Blob(['\uFEFF' + csvContent], { type: 'text/csv;charset=utf-8;' });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = 'unrecognized_photos_preview.csv';
    a.click();
    URL.revokeObjectURL(url);
    return { savedPath: '浏览器下载目录/unrecognized_photos_preview.csv', csvContent, count: unrecognized.length };
  }
  return invoke<ExportCsvResponse>('export_unrecognized_report', { records });
}

export async function detectAndroidMediaProvider(): Promise<MediaProviderInfo> {
  if (!isTauriRuntime()) {
    return {
      packageName: 'com.google.android.providers.media.module',
      candidates: ['com.google.android.providers.media.module'],
    };
  }
  return invoke<MediaProviderInfo>('detect_android_media_provider');
}

export async function rebuildAndroidMediaStore(
  packageName: string,
): Promise<RebuildMediaStoreResponse> {
  if (!isTauriRuntime()) {
    return {
      success: true,
      output: `[预览演示] 模拟执行 pm clear ${packageName}`,
    };
  }
  return invoke<RebuildMediaStoreResponse>('rebuild_android_media_store', { packageName });
}

/** Realistic interactive preview when running via `npm run dev` outside Tauri shell. */
async function runDemoSimulation(
  options: FixOptions,
  onProgress?: (evt: ProgressEvent) => void,
  baseDir = 'D:/Pictures/谷歌相册',
): Promise<TaskExecutionResponse> {
  const sampleRecords: FileRecord[] = [
    {
      file_name: 'IMG20260423115523.jpg',
      relative_path: '2026 春季旅行/IMG20260423115523.jpg',
      full_path: `${baseDir}/2026 春季旅行/IMG20260423115523.jpg`,
      source: options.strategy === 'metadata_first' ? 'exif_date_time_original' : 'known_filename',
      source_detail:
        options.strategy === 'metadata_first'
          ? 'EXIF DateTimeOriginal'
          : '文件名规则: IMG+14位时间',
      original_time: '2026-12-31 16:20:00',
      target_time: '2026-04-23 11:55:23',
      target_timestamp: 1776916523,
      status: options.dry_run ? 'preview_ready' : 'fixed',
      message: null,
    },
    {
      file_name: 'VID20261016194259.mp4',
      relative_path: '2026 秋季视频/VID20261016194259.mp4',
      full_path: `${baseDir}/2026 秋季视频/VID20261016194259.mp4`,
      source: options.strategy === 'metadata_first' ? 'video_creation_time' : 'known_filename',
      source_detail:
        options.strategy === 'metadata_first'
          ? '视频元数据 MP4/MOV mvhd (UTC→本地)'
          : '文件名规则: VID+14位时间',
      original_time: '2026-12-31 16:20:01',
      target_time: '2026-10-16 19:42:59',
      target_timestamp: 1792150979,
      status: options.dry_run ? 'preview_ready' : 'fixed',
      message: null,
    },
    {
      file_name: 'IMG_20260506_185316.jpg',
      relative_path: '日常记录/IMG_20260506_185316.jpg',
      full_path: `${baseDir}/日常记录/IMG_20260506_185316.jpg`,
      source: 'known_filename',
      source_detail: '文件名规则: IMG_YYYYMMDD_HHMMSS',
      original_time: '2026-12-31 16:20:02',
      target_time: '2026-05-06 18:53:16',
      target_timestamp: 1778064796,
      status: options.dry_run ? 'preview_ready' : 'fixed',
      message: null,
    },
    {
      file_name: 'Screenshot_2026-05-31-18-52-08-05_e39d2c7de19156b0683cd93e8735f348.jpg',
      relative_path: '截图/Screenshot_2026-05-31-18-52-08-05_e39d2c7de19156b0683cd93e8735f348.jpg',
      full_path: `${baseDir}/截图/Screenshot_2026-05-31-18-52-08-05_e39d2c7de19156b0683cd93e8735f348.jpg`,
      source: 'known_filename',
      source_detail: '文件名规则: Screenshot 时间',
      original_time: '2026-12-31 16:20:02',
      target_time: '2026-05-31 18:52:08',
      target_timestamp: 1780224728,
      status: options.dry_run ? 'preview_ready' : 'fixed',
      message: null,
    },
    {
      file_name: 'Mmexport1776262106957.jpg',
      relative_path: '微信保存/Mmexport1776262106957.jpg',
      full_path: `${baseDir}/微信保存/Mmexport1776262106957.jpg`,
      source: 'known_filename',
      source_detail: '文件名规则: mmexport 13位毫秒时间戳',
      original_time: '2026-12-31 16:20:03',
      target_time: '2026-04-15 22:08:26',
      target_timestamp: 1776262106,
      status: options.dry_run ? 'preview_ready' : 'fixed',
      message: null,
    },
    {
      file_name: '京都夜景_无日期命名.jpg',
      relative_path: '2026 春季旅行/京都夜景_无日期命名.jpg',
      full_path: `${baseDir}/2026 春季旅行/京都夜景_无日期命名.jpg`,
      source: 'exif_date_time_original',
      source_detail: 'EXIF DateTimeOriginal',
      original_time: '2026-12-31 16:20:04',
      target_time: '2026-04-24 20:14:09',
      target_timestamp: 1777032849,
      status: options.dry_run ? 'preview_ready' : 'fixed',
      message: null,
    },
    {
      file_name: 'wx_camera_1776262106957.mp4',
      relative_path: '微信视频/wx_camera_1776262106957.mp4',
      full_path: `${baseDir}/微信视频/wx_camera_1776262106957.mp4`,
      source: 'generic_filename',
      source_detail: '通用推理: 13位毫秒时间戳',
      original_time: '2026-12-31 16:20:04',
      target_time: '2026-04-15 22:08:26',
      target_timestamp: 1776262106,
      status: options.dry_run ? 'preview_ready' : 'fixed',
      message: null,
    },
    {
      file_name: 'family_portrait.png',
      relative_path: '老照片/family_portrait.png',
      full_path: `${baseDir}/老照片/family_portrait.png`,
      source: 'takeout_json',
      source_detail: 'Google Takeout JSON',
      original_time: '2026-12-31 16:20:05',
      target_time: '2021-02-12 10:00:00',
      target_timestamp: 1613095200,
      status: options.dry_run ? 'preview_ready' : 'fixed',
      message: null,
    },
    {
      file_name: 'e39d2c7de19156b0683cd93e8735f348.jpg',
      relative_path: '未分类/e39d2c7de19156b0683cd93e8735f348.jpg',
      full_path: `${baseDir}/未分类/e39d2c7de19156b0683cd93e8735f348.jpg`,
      source: 'unknown',
      source_detail: '未能识别',
      original_time: '2026-12-31 16:20:06',
      target_time: null,
      target_timestamp: null,
      status: 'unrecognized',
      message: '未在文件名、元数据或 Takeout JSON 中找到有效时间',
    },
  ];

  for (let i = 0; i < sampleRecords.length; i++) {
    onProgress?.({
      processed: i + 1,
      total: sampleRecords.length,
      current_file: sampleRecords[i].file_name,
      phase: options.dry_run ? 'scanning' : 'fixing',
    });
    await new Promise((r) => setTimeout(r, 45));
  }

  const exifHits = sampleRecords.filter((r) =>
    ['exif_date_time_original', 'exif_create_date', 'video_creation_time'].includes(r.source),
  ).length;
  const knownHits = sampleRecords.filter((r) => r.source === 'known_filename').length;
  const genericHits = sampleRecords.filter((r) => r.source === 'generic_filename').length;
  const jsonHits = sampleRecords.filter((r) => r.source === 'takeout_json').length;
  const unrecognized = sampleRecords.filter((r) => r.source === 'unknown').length;

  return {
    report: {
      summary: {
        total_files: sampleRecords.length,
        exif_video_hits: exifHits,
        known_filename_hits: knownHits,
        generic_filename_hits: genericHits,
        takeout_json_hits: jsonHits,
        unrecognized,
        fixed_count: options.dry_run ? 0 : sampleRecords.length - unrecognized,
        fixed_via_root_count: 0,
        already_synced_count: 0,
        permission_denied_count: 0,
        error_count: 0,
        elapsed_ms: 412,
      },
      records: sampleRecords,
      touched_paths: options.dry_run ? [] : sampleRecords.map((r) => r.full_path),
    },
    mediaScan: null,
  };
}
