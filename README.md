# GPhotos Time Fixer — 谷歌相册修改时间跨端修复工具

<p align="center">
  <strong>简体中文</strong> | <a href="./README_EN.md">English</a>
</p>

一款完全图形界面（GUI）、零终端操作的跨端工具（支持 **Windows 绿色单文件版** 与 **Android APK**），基于 **Rust 共享核心引擎 + Tauri v2** 构建，用于解决从 Google Photos（谷歌相册）网页端打包下载并解压后，照片和视频的文件修改时间（`mtime`）错乱导致相册排序异常的问题。

---

## 核心特性

- **零文件数据修改铁律**：只修改文件系统层面的时间属性（`mtime`，Windows 上同步设置 `CreationTime` 与 `LastWriteTime`），**绝不改动图片/视频内部的 EXIF 或媒体字节**。
- **可视化 Dry-Run 预览优先**：默认开启“仅预览（不写入磁盘）”，在对照表中核对 `文件名 | 识别来源 | 原时间 | 目标时间 | 状态`，确认后再一键执行。
- **两种工作模式（双端统一提供）**：
  1. **模式一：ZIP 边解压边修复（推荐）**：流式解压 Google Photos 导出的 `.zip`，每写入并关闭一个文件句柄后**立即**修正 `mtime`（不信任 ZIP 头时间）。Android 端配合 `MANAGE_EXTERNAL_STORAGE` 权限**默认免 Root**。
  2. **模式二：事后批量修复（已解压目录）**：基于 `walkdir` + `rayon` 递归多线程扫描已解压文件夹，全面兼容中文路径、空格路径与多层子目录。
- **可切换的时间推断优先级（默认极速模式）**：
  - **极速优先（默认）**：`已知文件名规则`（纯内存正则，零磁盘 I/O） → `EXIF / MP4·MOV 元数据` → `通用文件名正则推理` → `Google Takeout JSON`
  - **精准优先（可选）**：`EXIF / MP4·MOV 元数据` → `已知文件名规则` → `通用文件名正则推理` → `Google Takeout JSON`
  - 完整覆盖实测 5 种常见格式（`IMG2026...`、`VID2026...`、`IMG_2026...`、`Screenshot_...`、`mmexport13位毫秒`）以及 `wx_camera_`、`PXL_`、通用日期与 Unix 时间戳，内置 `1990..=当前年份+1` 合理性校验与十六进制哈希防误判机制。
- **Android 平台能力（免 Root 优先 + 可选 Root 增强）**：
  - 自动适配 Android 15/16 状态栏、灵动岛/挖孔与底部手势条安全区（`WindowInsetsCompat`）。
  - 自动申请 `MANAGE_EXTERNAL_STORAGE` 所有文件访问权限，并提供原生目录 / ZIP 文件选择器。
  - 修复完成后自动调用 `MediaScannerConnection.scanFile()` 刷新系统相册，免重启、免清数据。
  - 可选开启 **Root 回退增强**（遇到 FUSE `Operation not permitted` 时自动映射到 `/data/media/0/...`）与 **重建媒体库索引（需 Root）**（自动跳过 `.overlay` 包并二次弹窗确认）。
- **外观与细节**：支持跟随系统 / 浅色 / 深色主题切换、时区偏移微调、未识别文件 CSV 导出，桌面侧边栏与移动端底部标签栏自适应布局。

---

## Workspace 目录结构

```text
gphotos-mtime-fixer/
├── Cargo.toml                           # Cargo Workspace 根配置
├── crates/
│   ├── photo-fixer-core/                # 纯 Rust 跨端共享核心引擎（Windows / Android / Linux 共用）
│   │   ├── src/
│   │   │   ├── parser.rs                # 5 种已知文件名规则 + 通用正则 + 哈希防误判 + 时间合理性校验
│   │   │   ├── exif_reader.rs           # EXIF (kamadak-exif) + 纯 Rust MP4/MOV mvhd/QuickTime + Takeout JSON
│   │   │   ├── zip_extractor.rs         # 模式一：ZIP 流式解压并立即修复 mtime（支持 UTF-8 / GB18030 中文）
│   │   │   ├── scanner.rs               # 模式二：walkdir + rayon 并行递归目录扫描与批量修复
│   │   │   ├── time_setter.rs           # 跨端时间写入（Win32 SetFileTime / filetime / Android Root 回退）
│   │   │   └── types.rs                 # 共享数据模型与统计结构
│   │   └── tests/core_tests.rs          # 单元与集成测试套件
│   └── tauri-plugin-android-bridge/     # 本地 Tauri v2 Android 原生插件（权限/SAF选择器/MediaScanner/Root/安全区）
├── src-tauri/                           # Tauri v2 统一跨端壳与 IPC 命令层
├── src/                                 # 响应式浅色/深色 GUI 前端（TypeScript + 原生 CSS）
└── .github/workflows/
    ├── build.yml                        # CI 自动编译 Windows 绿色单文件版 (.exe) 与持久化签名 Android (.apk)
    └── release.yml                      # 手动触发发布 GitHub Release（附带双端产物与 SHA256SUMS.txt）
```

---

## 下载与发布

- **CI 构建产物**：每次推送到 `main` 分支后，可在 GitHub Actions 的 `CI Build (Windows Portable & Android APK)` 中下载最新构建：
  - **Windows**：单文件绿色版 `GPhotos-Time-Fixer-Windows-Portable.exe`（免安装，双击即用）
  - **Android**：已使用持久化 Release 密钥签名的 `GPhotos-Time-Fixer-Android-arm64.apk`（后续版本支持直接覆盖升级）
- **手动发布 Release**：进入 GitHub Actions → `Manual Release (Windows Portable & Android APK)` → 点击 **Run workflow**，输入版本号（如 `v0.1.0`）即可自动测试、编译并发布包含 Windows 绿色版 `.exe`、签名 Android `.apk` 与 `SHA256SUMS.txt` 的 GitHub Release。

---

## 本地开发与构建

```bash
# 1. 运行纯 Rust 核心库测试
cargo test -p photo-fixer-core

# 2. 安装前端依赖并启动预览
npm install
npm run dev

# 3. 本地构建 Windows 绿色单文件版（不生成安装包）
npx tauri build --no-bundle

# 4. 本地构建 Android APK（需安装 Android SDK / NDK 与 aarch64-linux-android target）
npx tauri android init
npx tauri android build --apk --target aarch64
```

---

## 致谢与开源许可

本项目的构建离不开以下优秀开源项目与社区库的支持，在此一并致谢：

### 跨端应用框架与前端工具
- [Tauri v2](https://github.com/tauri-apps/tauri) (`tauri`, `tauri-build`, `tauri-plugin`, `tauri-plugin-dialog`, `@tauri-apps/api`, `@tauri-apps/cli`) — 轻量化跨端桌面与移动端应用框架
- [Vite](https://github.com/vitejs/vite) — 现代前端构建工具
- [TypeScript](https://github.com/microsoft/TypeScript) — 强类型 JavaScript 超集

### Rust 核心引擎依赖
- [kamadak-exif](https://github.com/kamadak/exif-rs) — 纯 Rust EXIF 元数据只读解析库
- [zip (zip-rs)](https://github.com/zip-rs/zip2) — 纯 Rust ZIP 压缩包流式读取与解压库
- [filetime](https://github.com/alexcrichton/filetime) — 跨平台文件时间戳设置库
- [windows-sys](https://github.com/microsoft/windows-rs) — Windows Win32 API 绑定（用于同步更新 `CreationTime` 与 `LastWriteTime`）
- [chrono](https://github.com/chronotope/chrono) — Rust 日期、时间与时区处理库
- [regex](https://github.com/rust-lang/regex) — 高性能正则表达式引擎
- [walkdir](https://github.com/BurntSushi/walkdir) — 递归目录遍历库
- [rayon](https://github.com/rayon-rs/rayon) — Rust 数据并行多线程库
- [encoding_rs](https://github.com/hsivonen/encoding_rs) — UTF-8 / GB18030 中文文件名解码支持
- [serde](https://github.com/serde-rs/serde) & [serde_json](https://github.com/serde-rs/json) — 高效序列化与 Google Takeout JSON 解析
- [thiserror](https://github.com/dtolnay/thiserror) — Rust 结构化错误定义宏
- [tempfile](https://github.com/Stebalien/tempfile) — 自动化测试临时目录支持

### Android 原生支持
- [AndroidX](https://developer.android.com/jetpack/androidx) (`androidx.core:core-ktx`, `androidx.appcompat`, `androidx.documentfile`) — 窗口安全区（`WindowInsetsCompat`）、SAF 存储访问框架与系统兼容支持

### 开源协议
本项目采用 [MIT License](./Cargo.toml) 开源发布。
