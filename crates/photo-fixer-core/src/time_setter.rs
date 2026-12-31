use std::io::ErrorKind;
use std::path::Path;

use chrono::{DateTime, Local};
use filetime::FileTime;

use crate::types::FixerError;

/// Outcome of attempting to set filesystem timestamps on a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetTimeOutcome {
    /// Updated normally via standard OS filesystem APIs (zero Root required).
    AppliedStandard,
    /// Updated via Android Root fallback (`/data/media/0/...`).
    AppliedViaRoot,
}

/// Sets filesystem timestamps ONLY — strictly NEVER opens the file for content modification.
///
/// - Windows: Updates both `CreationTime` (when `set_creation_time_windows` is true) and
///   `LastWriteTime` using Win32 `SetFileTime` with `FILE_WRITE_ATTRIBUTES` access only.
/// - Unix / Android: Updates `mtime` via `filetime::set_file_mtime`. If `EPERM` /
///   `PermissionDenied` is encountered (Android FUSE restriction on pre-existing files) and
///   `enable_root_fallback` is true, translates `/storage/emulated/0/...` to `/data/media/0/...`
///   and updates `mtime` via `su`.
pub fn set_file_timestamp(
    path: &Path,
    target: DateTime<Local>,
    set_creation_time_windows: bool,
    enable_root_fallback: bool,
) -> Result<SetTimeOutcome, FixerError> {
    let unix_secs = target.timestamp();
    let nanos = target.timestamp_subsec_nanos();

    match set_standard_timestamp(path, unix_secs, nanos, set_creation_time_windows) {
        Ok(()) => Ok(SetTimeOutcome::AppliedStandard),
        Err(err) if is_permission_error(&err) => {
            if enable_root_fallback {
                set_timestamp_via_android_root(path, unix_secs)?;
                Ok(SetTimeOutcome::AppliedViaRoot)
            } else {
                Err(FixerError::PermissionDenied(format!(
                    "{} ({err})",
                    path.display()
                )))
            }
        }
        Err(err) => Err(FixerError::Io(err)),
    }
}

/// Reads the current filesystem `mtime` of a file if it exists.
pub fn get_file_mtime(path: &Path) -> Option<DateTime<Local>> {
    let meta = std::fs::metadata(path).ok()?;
    let modified = meta.modified().ok()?;
    Some(DateTime::<Local>::from(modified))
}

/// Returns true if the current mtime is already within ±2 seconds of the target timestamp
/// (accounting for FAT32 / exFAT 2-second timestamp granularity).
pub fn is_mtime_already_synced(current: Option<DateTime<Local>>, target: DateTime<Local>) -> bool {
    match current {
        Some(cur) => (cur.timestamp() - target.timestamp()).abs() <= 2,
        None => false,
    }
}

fn is_permission_error(err: &std::io::Error) -> bool {
    if err.kind() == ErrorKind::PermissionDenied {
        return true;
    }
    // EPERM (1) or EACCES (13) on Linux/Android FUSE
    matches!(err.raw_os_error(), Some(1) | Some(13))
}

#[cfg(windows)]
fn set_standard_timestamp(
    path: &Path,
    unix_secs: i64,
    nanos: u32,
    set_creation_time: bool,
) -> std::io::Result<()> {
    if !set_creation_time {
        let ft = FileTime::from_unix_time(unix_secs, nanos);
        return filetime::set_file_mtime(path, ft);
    }

    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, SetFileTime, FILE_FLAG_BACKUP_SEMANTICS, FILE_SHARE_DELETE, FILE_SHARE_READ,
        FILE_SHARE_WRITE, FILE_WRITE_ATTRIBUTES, OPEN_EXISTING,
    };

    // Convert Unix epoch to Windows FILETIME (100-nanosecond intervals since 1601-01-01 UTC).
    const UNIX_TO_WIN_SECS: i64 = 11_644_473_600;
    let ticks = (unix_secs + UNIX_TO_WIN_SECS)
        .checked_mul(10_000_000)
        .and_then(|v| v.checked_add((nanos / 100) as i64))
        .ok_or_else(|| std::io::Error::new(ErrorKind::InvalidInput, "timestamp overflow"))?;

    let ft = FILETIME {
        dwLowDateTime: (ticks as u64 & 0xFFFF_FFFF) as u32,
        dwHighDateTime: ((ticks as u64) >> 32) as u32,
    };

    let wide: Vec<u16> = OsStr::new(path)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    unsafe {
        let handle = CreateFileW(
            wide.as_ptr(),
            FILE_WRITE_ATTRIBUTES,
            FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE,
            ptr::null(),
            OPEN_EXISTING,
            FILE_FLAG_BACKUP_SEMANTICS,
            ptr::null_mut(),
        );
        if handle == INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        // Set both CreationTime and LastWriteTime; leave LastAccessTime unchanged (null).
        let ok = SetFileTime(handle, &ft, ptr::null(), &ft);
        let err = if ok == 0 {
            Some(std::io::Error::last_os_error())
        } else {
            None
        };
        CloseHandle(handle);
        match err {
            Some(e) => Err(e),
            None => Ok(()),
        }
    }
}

#[cfg(not(windows))]
fn set_standard_timestamp(
    path: &Path,
    unix_secs: i64,
    nanos: u32,
    _set_creation_time: bool,
) -> std::io::Result<()> {
    let ft = FileTime::from_unix_time(unix_secs, nanos);
    #[allow(deprecated)]
    filetime::set_file_mtime(path, ft)
}

/// Maps Android FUSE external storage paths to their real lower filesystem path under
/// `/data/media/0/...` so Root `touch` can bypass FUSE `utimensat` restrictions.
pub fn map_to_android_root_path(path: &Path) -> String {
    let raw = path.to_string_lossy();
    if let Some(rest) = raw.strip_prefix("/storage/emulated/0") {
        return format!("/data/media/0{rest}");
    }
    if let Some(rest) = raw.strip_prefix("/sdcard") {
        return format!("/data/media/0{rest}");
    }
    raw.into_owned()
}

/// Escapes a path for safe single-quoted POSIX shell interpolation.
pub fn shell_single_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

fn set_timestamp_via_android_root(path: &Path, unix_secs: i64) -> Result<(), FixerError> {
    let root_path = map_to_android_root_path(path);
    let quoted = shell_single_quote(&root_path);
    // Toybox/busybox/GNU touch all support `touch -d @<epoch> <file>` on Android.
    let cmd = format!("touch -d @{unix_secs} {quoted}");
    let output = std::process::Command::new("su")
        .args(["-c", &cmd])
        .output()
        .map_err(|e| FixerError::RootFallbackFailed(format!("无法调用 su: {e}")))?;

    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(FixerError::RootFallbackFailed(format!(
            "su 执行失败 ({}): {}",
            output.status, stderr
        )))
    }
}
