export type InferenceStrategy = 'filename_first' | 'metadata_first';

export type TimeSource =
  | 'exif_date_time_original'
  | 'exif_create_date'
  | 'video_creation_time'
  | 'known_filename'
  | 'generic_filename'
  | 'takeout_json'
  | 'unknown';

export type FileStatus =
  | 'preview_ready'
  | 'preview_already_synced'
  | 'fixed'
  | 'fixed_via_root'
  | 'skipped_already_synced'
  | 'unrecognized'
  | 'permission_denied'
  | 'error';

export interface FileRecord {
  file_name: string;
  relative_path: string;
  full_path: string;
  source: TimeSource;
  source_detail: string;
  original_time: string | null;
  target_time: string | null;
  target_timestamp: number | null;
  status: FileStatus;
  message: string | null;
}

export interface ScanSummary {
  total_files: number;
  exif_video_hits: number;
  known_filename_hits: number;
  generic_filename_hits: number;
  takeout_json_hits: number;
  unrecognized: number;
  fixed_count: number;
  fixed_via_root_count: number;
  already_synced_count: number;
  permission_denied_count: number;
  error_count: number;
  elapsed_ms: number;
}

export interface FixReport {
  summary: ScanSummary;
  records: FileRecord[];
  touched_paths: string[];
}

export interface FixOptions {
  dry_run: boolean;
  strategy: InferenceStrategy;
  timezone_shift_minutes: number;
  set_creation_time_windows: boolean;
  enable_root_fallback: boolean;
  include_non_media: boolean;
  skip_json_sidecars: boolean;
}

export interface ProgressEvent {
  processed: number;
  total: number;
  current_file: string;
  phase: string;
}

export interface PlatformInfo {
  os: string;
  isAndroid: boolean;
  isWindows: boolean;
  storageGranted: boolean;
  sdkInt: number;
  rootAvailable: boolean;
}

export interface ScanMediaResponse {
  scannedCount: number;
  totalCount: number;
}

export interface TaskExecutionResponse {
  report: FixReport;
  mediaScan: ScanMediaResponse | null;
}

export interface MediaProviderInfo {
  packageName: string | null;
  candidates: string[];
}

export interface RebuildMediaStoreResponse {
  success: boolean;
  output: string;
}

export interface ExportCsvResponse {
  savedPath: string | null;
  csvContent: string;
  count: number;
}
