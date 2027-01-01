# GPhotos Time Fixer

<p align="center">
  <a href="./README.md">简体中文</a> | <strong>English</strong>
</p>

A **100% GUI, zero-terminal** cross-platform tool (**Windows portable single-file `.exe`** & **Android `.apk`**) powered by a shared **Rust core engine + Tauri v2**. It fixes scrambled file modification timestamps (`mtime`) on photos and videos downloaded and extracted from Google Photos Web / Takeout, restoring proper chronological gallery sorting.

---

## Key Features

- **Zero File-Data Modification Guarantee**: Strictly updates filesystem timestamps only (`mtime`; plus `CreationTime` and `LastWriteTime` on Windows via `FILE_WRITE_ATTRIBUTES`). **Never alters EXIF metadata or media bytes inside photos/videos.**
- **Visual Dry-Run Preview First**: Enabled by default (`Dry-Run`), presenting a searchable, filterable table (`File Name | Source | Original Time | Target Time | Status`) before committing a single disk write.
- **Two Unified Working Modes**:
  1. **Mode 1 — Extract & Fix from ZIP (Recommended)**: Streams entries directly from a Google Photos `.zip` archive to the output folder and sets `mtime` immediately after flushing and closing each file handle (ignoring bogus ZIP header timestamps). Works **rootless** on Android with `MANAGE_EXTERNAL_STORAGE`.
  2. **Mode 2 — Batch Fix Existing Directory**: Recursively scans already-extracted directories in parallel (`walkdir` + `rayon`), with full Unicode/CJK, whitespace, and nested subdirectory support.
- **Configurable Time Inference Order (Fast Mode by Default)**:
  - **Filename-First (Default — Ultra Fast)**: `Known Filename Patterns` (zero disk I/O) → `EXIF / MP4·MOV Metadata` → `Generic Filename Heuristics` → `Google Takeout JSON`
  - **Metadata-First (Optional)**: `EXIF / MP4·MOV Metadata` → `Known Filename Patterns` → `Generic Filename Heuristics` → `Google Takeout JSON`
  - Supports common mobile & Google Photos patterns (`IMG2026...`, `VID2026...`, `IMG_2026...`, `Screenshot_YYYY-MM-DD-HH-MM-SS...`, `mmexport<13-digit-ms>`, `wx_camera_...`, `PXL_...` UTC→local, generic dates, and 10/13-digit Unix timestamps) with `1990..=current_year+1` sanity validation and hex-hash collision protection.
- **Android Capabilities (Rootless First + Optional Root Enhancements)**:
  - Native Android 15/16 `WindowInsetsCompat` (`systemBars` + `displayCutout`) support so status bars and punch-holes/islands never overlap the UI.
  - Guided `MANAGE_EXTERNAL_STORAGE` permission request and native SAF ZIP/directory pickers.
  - Automatic `MediaScannerConnection.scanFile()` refresh after fixing files—no reboot or MediaStore wipe needed.
  - Optional **Root Fallback** (remaps `/storage/emulated/0/...` to `/data/media/0/...` on FUSE `EPERM`) and **Rebuild MediaStore Index (Root)** tool (auto-detects `com.google.android.providers.media.module` or `com.android.providers.media.module`, skips `.overlay` packages, and requires double confirmation).
- **Thoughtful Cross-Platform UI**: System / Light / Dark themes, timezone offset fine-tuning, unrecognized file CSV export, desktop sidebar navigation, and mobile bottom tab bar with responsive stacked result cards.

---

## Workspace Structure

```text
gphotos-mtime-fixer/
├── Cargo.toml                           # Cargo Workspace root
├── crates/
│   ├── photo-fixer-core/                # Shared pure-Rust core engine (Windows / Android / Linux)
│   │   ├── src/
│   │   │   ├── parser.rs                # 5 known filename rules + generic fallback + hash/range guards
│   │   │   ├── exif_reader.rs           # EXIF (kamadak-exif) + pure-Rust MP4/MOV parser + Takeout JSON
│   │   │   ├── zip_extractor.rs         # Mode 1: streaming ZIP extract & immediate mtime fix (UTF-8/GB18030)
│   │   │   ├── scanner.rs               # Mode 2: parallel recursive directory scan & batch fix
│   │   │   ├── time_setter.rs           # Win32 SetFileTime / filetime / Android Root fallback
│   │   │   └── types.rs                 # Shared models, options, stats & progress events
│   │   └── tests/core_tests.rs          # Unit & integration test suite
│   └── tauri-plugin-android-bridge/     # Local Tauri v2 Android plugin (Permissions/SAF/MediaScanner/Root/Insets)
├── src-tauri/                           # Tauri v2 desktop & mobile backend shell and IPC commands
├── src/                                 # Responsive Light/Dark GUI frontend (TypeScript + Vanilla CSS)
└── .github/workflows/
    ├── build.yml                        # CI builds Windows portable .exe & persistently signed Android .apk
    └── release.yml                      # Manual workflow_dispatch GitHub Release publisher (+ SHA256SUMS.txt)
```

---

## Downloads & Releases

- **CI Artifacts**: Every push to `main` runs `CI Build (Windows Portable & Android APK)`, producing:
  - **Windows**: `GPhotos-Time-Fixer-Windows-Portable.exe` (single-file portable executable, no installer)
  - **Android**: `GPhotos-Time-Fixer-Android-arm64.apk` (release-optimized and signed with a persistent release keystore for seamless in-place upgrades)
- **Manual GitHub Release**: Open **Actions → Manual Release (Windows Portable & Android APK) → Run workflow**, enter a version tag (e.g., `v0.1.0`), and it automatically tests, builds, and publishes a GitHub Release with the Windows portable `.exe`, signed Android `.apk`, and `SHA256SUMS.txt`.

---

## Local Development & Build

```bash
# 1. Run pure-Rust core tests
cargo test -p photo-fixer-core

# 2. Install frontend dependencies & start dev preview
npm install
npm run dev

# 3. Build Windows portable single-file executable (no installer)
npx tauri build --no-bundle

# 4. Build Android APK (requires Android SDK / NDK and aarch64-linux-android Rust target)
npx tauri android init
npx tauri android build --apk --target aarch64
```

---

## Acknowledgments & Open-Source Credits

This project is made possible by the following open-source projects and libraries:

### Cross-Platform Framework & Frontend Tooling
- [Tauri v2](https://github.com/tauri-apps/tauri) (`tauri`, `tauri-build`, `tauri-plugin`, `tauri-plugin-dialog`, `@tauri-apps/api`, `@tauri-apps/cli`) — Cross-platform desktop and mobile application framework
- [Vite](https://github.com/vitejs/vite) — Fast frontend build tool
- [TypeScript](https://github.com/microsoft/TypeScript) — Typed JavaScript toolchain

### Rust Core Engine Crates
- [kamadak-exif](https://github.com/kamadak/exif-rs) — Pure-Rust read-only EXIF metadata parser
- [zip (zip-rs)](https://github.com/zip-rs/zip2) — Pure-Rust streaming ZIP archive reader
- [filetime](https://github.com/alexcrichton/filetime) — Cross-platform filesystem timestamp manipulation
- [windows-sys](https://github.com/microsoft/windows-rs) — Win32 API bindings for updating `CreationTime` and `LastWriteTime` on Windows
- [chrono](https://github.com/chronotope/chrono) — Date, time, and timezone utilities
- [regex](https://github.com/rust-lang/regex) — High-performance regular expression engine
- [walkdir](https://github.com/BurntSushi/walkdir) — Recursive directory traversal
- [rayon](https://github.com/rayon-rs/rayon) — Data-parallel multi-threaded execution
- [encoding_rs](https://github.com/hsivonen/encoding_rs) — UTF-8 / GB18030 CJK filename decoding for ZIP archives
- [serde](https://github.com/serde-rs/serde) & [serde_json](https://github.com/serde-rs/json) — Serialization and Google Takeout JSON parsing
- [thiserror](https://github.com/dtolnay/thiserror) — Ergonomic Rust error definitions
- [tempfile](https://github.com/Stebalien/tempfile) — Temporary directory fixtures for integration tests

### Android Native Libraries
- [AndroidX](https://developer.android.com/jetpack/androidx) (`androidx.core:core-ktx`, `androidx.appcompat`, `androidx.documentfile`) — Edge-to-edge `WindowInsetsCompat`, SAF document handling, and Android compatibility

### License
Licensed under the [MIT License](./Cargo.toml).
