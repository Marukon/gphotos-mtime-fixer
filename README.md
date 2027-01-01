# GPhotos Time Fixer — 谷歌相册修改时间跨端修复工具

一款完全图形界面（GUI）、零终端操作的跨端工具（支持 **Windows** 与 **Android**），基于 **Rust 共享核心引擎 + Tauri v2** 构建，用于解决从 Google Photos 网页端打包下载并解压后，照片和视频的文件修改时间（`mtime`）错乱导致相册排序异常的问题。

## 核心特性

- **零文件数据修改铁律**：只修改文件系统层面的时间属性（`mtime`，Windows 上同步设置 `CreationTime` 与 `LastWriteTime`），**绝不改动图片/视频内部的 EXIF 或媒体字节**。
- **可视化 Dry-Run 预览优先**：默认开启“仅预览（不写入磁盘）”，在对照表中核对 `文件名 | 识别来源 | 原时间 | 目标时间 | 状态`，确认后再一键执行。
- **两种工作模式**：
  1. **模式一：ZIP 边解压边修复（推荐）**：流式解压 Google Photos 导出的 `.zip`，每写入并关闭一个文件句柄后**立即**修正 `mtime`（不信任 ZIP 头时间）。Android 端配合 `MANAGE_EXTERNAL_STORAGE` 权限**默认免 Root**。
  2. **模式二：事后批量修复（已解压目录）**：递归多线程扫描已解压文件夹，全面兼容中文路径、空格路径和多层子目录。
- **可切换的时间推断优先级（默认极速模式）**：
  - **极速优先（默认）**：`已知文件名规则`（零磁盘读取） → `EXIF / MP4·MOV 元数据` → `通用文件名正则推理` → `Google Takeout JSON`
  - **精准优先（可选）**：`EXIF / MP4·MOV 元数据` → `已知文件名规则` → `通用文件名正则推理` → `Google Takeout JSON`
  - 完整覆盖实测 5 种格式（`IMG2026...`、`VID2026...`、`IMG_2026...`、`Screenshot_...`、`mmexport13位毫秒`）以及 `wx_camera_`、`PXL_`、通用日期与 Unix 时间戳，并内置 `1990..=当前年份+1` 合理性校验与十六进制哈希防误判机制。
- **Android 平台能力（免 Root 优先 + 可选 Root 增强）**：
  - 自动申请 `MANAGE_EXTERNAL_STORAGE` 所有文件访问权限。
  - 修复完成后自动调用 `MediaScannerConnection.scanFile()` 刷新系统相册，无需重启或清数据。
  - 可选开启 **Root 回退增强**（遇到 FUSE `Operation not permitted` 时自动映射到 `/data/media/0/...`）与 **重建媒体库索引（需 Root）**（自动跳过 `.overlay` 包并二次弹窗确认）。

## Workspace 目录结构

```text
gphotos-mtime-fixer/
├── Cargo.toml                           # Cargo Workspace 根配置
├── crates/
│   ├── photo-fixer-core/                # 纯 Rust 跨端共享核心引擎（Windows / Android / Linux 共用）
│   │   ├── src/
│   │   │   ├── parser.rs                # 5 种已知文件名规则 + 通用正则 + 哈希防误判 + 时间合理性校验
│   │   │   ├── exif_reader.rs           # EXIF (kamadak-exif) + 纯 Rust MP4/MOV mvhd/QuickTime + Takeout JSON
│   │   │   ├── zip_extractor.rs         # 模式一：ZIP 流式解压并立即修复 mtime（支持 GBK/UTF-8 中文）
│   │   │   ├── scanner.rs               # 模式二：walkdir + rayon 并行递归目录扫描与批量修复
│   │   │   ├── time_setter.rs           # 跨端时间写入（Win32 SetFileTime / filetime / Android Root 回退）
│   │   │   └── types.rs                 # 共享数据模型与统计结构
│   │   └── tests/core_tests.rs          # 完整单元测试与集成测试
│   └── tauri-plugin-android-bridge/     # 本地 Tauri v2 Android 原生插件（权限/SAF选择器/MediaScanner/Root）
├── src-tauri/                           # Tauri v2 统一跨端壳与 IPC 命令层
├── src/                                 # 响应式浅色/深色 GUI 前端（桌面侧边栏 + Android 底部导航）
└── .github/workflows/build.yml          # GitHub Actions 自动编译 Windows (.exe/.msi) 与 Android (.apk)
```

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

也可以前往仓库 **GitHub Actions**：
- `CI Build (Windows Portable & Android APK)`：每次提交自动编译 **Windows 绿色单文件版 `.exe`** 与 **已签名 Android `.apk`**。
- `Manual Release (Windows Portable & Android APK)`：点击 **Run workflow** 手动输入版本号（如 `v0.1.0`），自动编译并创建 GitHub Release，附带 Windows 绿色版 `.exe`、Android `.apk` 与 `SHA256SUMS.txt`。
