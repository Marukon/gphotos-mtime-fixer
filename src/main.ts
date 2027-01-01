import './styles.css';
import {
  detectAndroidMediaProvider,
  exportUnrecognizedReport,
  getPlatformInfo,
  isTauriRuntime,
  listenTaskProgress,
  pickDirectory,
  pickZipFile,
  rebuildAndroidMediaStore,
  requestAndroidStoragePermission,
  runDirFix,
  runZipFix,
} from './api';
import { icons } from './icons';
import type {
  FileRecord,
  FileStatus,
  FixOptions,
  FixReport,
  PlatformInfo,
  ProgressEvent,
  TimeSource,
} from './types';

type TabPage = 'home' | 'results' | 'settings';
type WorkMode = 'zip' | 'dir';
type ResultFilter = 'all' | 'ready_or_fixed' | 'metadata' | 'filename' | 'unrecognized' | 'errors';
type ThemeMode = 'system' | 'light' | 'dark';

interface AppState {
  tab: TabPage;
  mode: WorkMode;
  zipPath: string;
  outputDir: string;
  targetDir: string;
  options: FixOptions;
  autoScanMedia: boolean;
  theme: ThemeMode;
  platform: PlatformInfo;
  running: boolean;
  progress: ProgressEvent | null;
  lastRunWasDry: boolean;
  report: FixReport | null;
  lastMediaScanText: string | null;
  filter: ResultFilter;
  searchQuery: string;
  detectedMediaPkg: string | null;
}

const state: AppState = {
  tab: 'home',
  mode: 'zip',
  zipPath: '',
  outputDir: '',
  targetDir: '',
  options: {
    dry_run: true,
    strategy: 'filename_first',
    timezone_shift_minutes: 0,
    set_creation_time_windows: true,
    enable_root_fallback: false,
    include_non_media: false,
    skip_json_sidecars: false,
  },
  autoScanMedia: true,
  theme: (localStorage.getItem('gphotos-theme') as ThemeMode) || 'system',
  platform: {
    os: 'unknown',
    isAndroid: false,
    isWindows: false,
    storageGranted: true,
    sdkInt: 0,
    rootAvailable: false,
  },
  running: false,
  progress: null,
  lastRunWasDry: true,
  report: null,
  lastMediaScanText: null,
  filter: 'all',
  searchQuery: '',
  detectedMediaPkg: null,
};

function applyTheme(theme: ThemeMode): void {
  state.theme = theme;
  localStorage.setItem('gphotos-theme', theme);
  if (theme === 'system') {
    document.documentElement.removeAttribute('data-theme');
  } else {
    document.documentElement.setAttribute('data-theme', theme);
  }
}

function showToast(message: string, kind: 'success' | 'warn' | 'error' = 'success'): void {
  const region = document.getElementById('toast-region');
  if (!region) return;
  const el = document.createElement('div');
  el.className = `toast ${kind}`;
  el.textContent = message;
  region.appendChild(el);
  window.setTimeout(() => el.remove(), 4200);
}

function escapeHtml(raw: string): string {
  return raw
    .replaceAll('&', '&amp;')
    .replaceAll('<', '&lt;')
    .replaceAll('>', '&gt;')
    .replaceAll('"', '&quot;')
    .replaceAll("'", '&#39;');
}

function formatSourceBadge(source: TimeSource, detail: string): string {
  switch (source) {
    case 'exif_date_time_original':
    case 'exif_create_date':
    case 'video_creation_time':
      return `<span class="pill pill-info">${escapeHtml(detail)}</span>`;
    case 'known_filename':
      return `<span class="pill pill-accent">${escapeHtml(detail)}</span>`;
    case 'generic_filename':
    case 'takeout_json':
      return `<span class="pill pill-muted">${escapeHtml(detail)}</span>`;
    case 'unknown':
      return `<span class="pill pill-warn">未识别</span>`;
  }
}

function formatStatusBadge(status: FileStatus): string {
  switch (status) {
    case 'preview_ready':
      return `<span class="pill pill-accent">待写入 (预览)</span>`;
    case 'preview_already_synced':
      return `<span class="pill pill-muted">时间已一致</span>`;
    case 'fixed':
      return `<span class="pill pill-success">已修复</span>`;
    case 'fixed_via_root':
      return `<span class="pill pill-success">已修复 (Root)</span>`;
    case 'skipped_already_synced':
      return `<span class="pill pill-muted">已准确·跳过</span>`;
    case 'unrecognized':
      return `<span class="pill pill-warn">未识别</span>`;
    case 'permission_denied':
      return `<span class="pill pill-danger">权限受限</span>`;
    case 'error':
      return `<span class="pill pill-danger">异常</span>`;
  }
}

function filteredRecords(): FileRecord[] {
  if (!state.report) return [];
  const q = state.searchQuery.trim().toLowerCase();
  return state.report.records.filter((r) => {
    if (q) {
      const hay = `${r.file_name} ${r.relative_path} ${r.source_detail}`.toLowerCase();
      if (!hay.includes(q)) return false;
    }
    switch (state.filter) {
      case 'all':
        return true;
      case 'ready_or_fixed':
        return ['preview_ready', 'fixed', 'fixed_via_root'].includes(r.status);
      case 'metadata':
        return ['exif_date_time_original', 'exif_create_date', 'video_creation_time'].includes(
          r.source,
        );
      case 'filename':
        return ['known_filename', 'generic_filename', 'takeout_json'].includes(r.source);
      case 'unrecognized':
        return r.status === 'unrecognized';
      case 'errors':
        return r.status === 'permission_denied' || r.status === 'error';
    }
  });
}

async function executeTask(overrideDryRun?: boolean): Promise<void> {
  if (state.running) return;
  const dryRun = overrideDryRun ?? state.options.dry_run;
  const opts: FixOptions = { ...state.options, dry_run: dryRun };

  if (state.mode === 'zip') {
    if (!state.zipPath.trim()) {
      showToast('请先选择一个 Google Photos 导出的 ZIP 压缩包', 'warn');
      return;
    }
    if (!state.outputDir.trim()) {
      showToast('请先选择解压输出目标文件夹', 'warn');
      return;
    }
  } else if (!state.targetDir.trim()) {
    showToast('请先选择需要批量修复的已解压目录', 'warn');
    return;
  }

  if (state.platform.isAndroid && !state.platform.storageGranted && !dryRun) {
    showToast('请先授予 Android“所有文件访问权限”后再写入磁盘', 'warn');
    return;
  }

  state.running = true;
  state.lastRunWasDry = dryRun;
  state.lastMediaScanText = null;
  state.progress = {
    processed: 0,
    total: 0,
    current_file: '正在初始化...',
    phase: dryRun ? 'scanning' : 'fixing',
  };
  render();

  const onDemoProgress = (evt: ProgressEvent) => {
    state.progress = evt;
    updateProgressDomOnly();
  };

  try {
    const res =
      state.mode === 'zip'
        ? await runZipFix(state.zipPath, state.outputDir, opts, state.autoScanMedia, onDemoProgress)
        : await runDirFix(state.targetDir, opts, state.autoScanMedia, onDemoProgress);

    state.report = res.report;
    state.options.dry_run = dryRun;
    if (res.mediaScan && res.mediaScan.totalCount > 0) {
      state.lastMediaScanText = `已通知系统媒体库重新扫描 ${res.mediaScan.scannedCount}/${res.mediaScan.totalCount} 个文件`;
    }

    state.running = false;
    state.tab = 'results';
    state.filter = 'all';
    render();

    const s = res.report.summary;
    if (dryRun) {
      showToast(
        `预览完成：共 ${s.total_files} 个媒体文件，可识别 ${s.total_files - s.unrecognized} 个`,
        'success',
      );
    } else {
      showToast(
        `修复完成：成功修复 ${s.fixed_count} 个文件（耗时 ${s.elapsed_ms} ms）`,
        s.permission_denied_count > 0 || s.error_count > 0 ? 'warn' : 'success',
      );
    }
  } catch (err) {
    state.running = false;
    render();
    showToast(`执行失败：${String(err)}`, 'error');
  }
}

function updateProgressDomOnly(): void {
  const fill = document.getElementById('live-progress-fill');
  const label = document.getElementById('live-progress-label');
  const fileEl = document.getElementById('live-progress-file');
  if (!state.progress || !fill || !label || !fileEl) return;
  const pct =
    state.progress.total > 0
      ? Math.min(100, Math.round((state.progress.processed / state.progress.total) * 100))
      : 10;
  fill.style.width = `${pct}%`;
  label.textContent =
    state.progress.total > 0
      ? `${state.progress.processed} / ${state.progress.total} (${pct}%)`
      : '扫描中...';
  fileEl.textContent = state.progress.current_file || '处理中...';
}

async function openRebuildMediaStoreDialog(): Promise<void> {
  const dialog = document.getElementById('rebuild-dialog') as HTMLDialogElement | null;
  const pkgEl = document.getElementById('rebuild-dialog-pkg');
  if (!dialog || !pkgEl) return;

  showToast('正在检测 Android 媒体存储包名...', 'success');
  try {
    const info = await detectAndroidMediaProvider();
    if (!info.packageName) {
      showToast(
        '未检测到可清理的系统媒体存储包名（或未获得 Root 权限）。已自动跳过 .overlay 包。',
        'warn',
      );
      return;
    }
    state.detectedMediaPkg = info.packageName;
    pkgEl.textContent = info.packageName;
    dialog.returnValue = '';
    dialog.showModal();
  } catch (err) {
    showToast(`检测媒体库包名失败：${String(err)}`, 'error');
  }
}

function renderSidebar(): string {
  const resultCount = state.report?.summary.total_files ?? 0;
  const unrecCount = state.report?.summary.unrecognized ?? 0;
  const envLabel = !isTauriRuntime()
    ? '浏览器预览模式'
    : state.platform.isAndroid
      ? `Android API ${state.platform.sdkInt}`
      : state.platform.isWindows
        ? 'Windows 桌面端'
        : `Desktop (${state.platform.os})`;

  return `
    <aside class="sidebar" aria-label="主导航">
      <div class="brand">
        <div class="brand-mark">${icons.logo}</div>
        <div>
          <div class="brand-title">GPhotos Time Fixer</div>
          <div class="brand-sub">相册时间跨端修复</div>
        </div>
      </div>

      <nav class="nav-list">
        <button type="button" class="nav-item" data-nav="home" aria-current="${state.tab === 'home' ? 'page' : 'false'}">
          ${icons.home}
          <span>工作台</span>
        </button>
        <button type="button" class="nav-item" data-nav="results" aria-current="${state.tab === 'results' ? 'page' : 'false'}">
          ${icons.results}
          <span>预览与结果</span>
          ${resultCount > 0 ? `<span class="nav-badge">${resultCount}</span>` : ''}
        </button>
        <button type="button" class="nav-item" data-nav="settings" aria-current="${state.tab === 'settings' ? 'page' : 'false'}">
          ${icons.settings}
          <span>设置与工具</span>
        </button>
      </nav>

      <div class="sidebar-footer">
        <div class="env-row">
          <span><span class="env-dot ${state.platform.isAndroid && !state.platform.storageGranted ? 'warn' : ''}"></span>${escapeHtml(envLabel)}</span>
        </div>
        <div class="env-row">
          <span>核心引擎</span>
          <span class="mono">Rust Core</span>
        </div>
        ${
          unrecCount > 0
            ? `<div class="env-row"><span>未识别项</span><span class="mono">${unrecCount}</span></div>`
            : ''
        }
      </div>
    </aside>
  `;
}

function renderHomeView(): string {
  const isZip = state.mode === 'zip';
  const needsAndroidPerm = state.platform.isAndroid && !state.platform.storageGranted;
  const pct =
    state.progress && state.progress.total > 0
      ? Math.min(100, Math.round((state.progress.processed / state.progress.total) * 100))
      : 0;

  return `
    <div class="page-header">
      <div class="page-header-copy">
        <h1 class="page-title">修复谷歌相册文件时间</h1>
        <p class="page-subtitle">仅修改文件系统时间戳（mtime / 创建时间），严格保留图片与视频原始字节，绝不改动 EXIF。</p>
      </div>
    </div>

    ${
      !isTauriRuntime()
        ? `<div class="banner banner-info">
            <div class="banner-content">
              <strong>当前为浏览器界面预览模式</strong>
              <span>在 Windows 绿色版或 Android APK 中运行时，将自动调用本地 Rust 引擎与系统原生文件选择器。</span>
            </div>
          </div>`
        : ''
    }

    ${
      needsAndroidPerm
        ? `<div class="banner banner-warn">
            <div class="banner-content">
              <strong>需要授予 Android 所有文件访问权限 (MANAGE_EXTERNAL_STORAGE)</strong>
              <span>免 Root 解压与直接写入文件修改时间需开启此权限，开启后无需 Root 即可修复相册排序。</span>
            </div>
            <button type="button" class="btn btn-primary" id="btn-grant-storage">前往授权</button>
          </div>`
        : ''
    }

    <div class="stack">
      <section class="panel" aria-labelledby="mode-section-title">
        <div class="panel-header">
          <div class="panel-header-text">
            <h2 class="panel-title" id="mode-section-title">1. 选择工作模式</h2>
            <p class="panel-hint">Android 端强烈推荐使用模式一，边解压边写入可完全绕开 FUSE 限制，免 Root 生效。</p>
          </div>
        </div>
        <div class="mode-grid">
          <button type="button" class="mode-card ${isZip ? 'active' : ''}" data-mode="zip">
            <div class="mode-icon">${icons.zip}</div>
            <div class="mode-meta">
              <span class="mode-name">解压并直接修复 <span class="tag-rec">推荐</span></span>
              <span class="mode-desc">选择 Google Photos 下载的 .zip 文件与输出目录，流式解压后立即修正 mtime。</span>
            </div>
          </button>

          <button type="button" class="mode-card ${!isZip ? 'active' : ''}" data-mode="dir">
            <div class="mode-icon">${icons.folder}</div>
            <div class="mode-meta">
              <span class="mode-name">批量修复已有目录</span>
              <span class="mode-desc">递归扫描已解压的文件夹及中文子目录，多线程批量还原真实拍摄时间。</span>
            </div>
          </button>
        </div>
      </section>

      <section class="panel" aria-labelledby="path-section-title">
        <div class="panel-header">
          <div class="panel-header-text">
            <h2 class="panel-title" id="path-section-title">2. 选择文件与目录</h2>
            <p class="panel-hint">全面兼容中文路径、空格目录及多层嵌套子文件夹。</p>
          </div>
        </div>

        <div class="picker-group">
          ${
            isZip
              ? `
            <div>
              <label class="field-label" for="input-zip-path">Google Photos ZIP 压缩包</label>
              <div class="path-row">
                <input id="input-zip-path" class="path-display mono" type="text" placeholder="点击右侧按钮选择 .zip 文件..." value="${escapeHtml(state.zipPath)}" />
                <button type="button" class="btn btn-secondary" id="btn-pick-zip">${icons.zip} 选择 ZIP</button>
              </div>
            </div>
            <div>
              <label class="field-label" for="input-output-dir">解压输出目标目录</label>
              <div class="path-row">
                <input id="input-output-dir" class="path-display mono" type="text" placeholder="点击右侧按钮选择输出文件夹..." value="${escapeHtml(state.outputDir)}" />
                <button type="button" class="btn btn-secondary" id="btn-pick-out">${icons.folder} 选择目录</button>
              </div>
            </div>
          `
              : `
            <div>
              <label class="field-label" for="input-target-dir">待修复的已解压文件夹</label>
              <div class="path-row">
                <input id="input-target-dir" class="path-display mono" type="text" placeholder="点击右侧按钮选择相册文件夹..." value="${escapeHtml(state.targetDir)}" />
                <button type="button" class="btn btn-secondary" id="btn-pick-target">${icons.folder} 选择目录</button>
              </div>
            </div>
          `
          }
        </div>
      </section>

      <section class="panel" aria-labelledby="opts-section-title">
        <div class="panel-header">
          <div class="panel-header-text">
            <h2 class="panel-title" id="opts-section-title">3. 识别策略与安全选项</h2>
            <p class="panel-hint">默认开启“仅预览”和“已知文件名优先”，安全可控且扫描速度极快。</p>
          </div>
          <div class="segmented" role="group" aria-label="时间推断优先级">
            <button type="button" data-strategy="filename_first" class="${state.options.strategy === 'filename_first' ? 'active' : ''}">
              极速优先（文件名）
            </button>
            <button type="button" data-strategy="metadata_first" class="${state.options.strategy === 'metadata_first' ? 'active' : ''}">
              精准优先（元数据）
            </button>
          </div>
        </div>

        <div class="switch-list">
          <div class="switch-row">
            <div class="switch-info">
              <span class="switch-title">${icons.eye}<span class="switch-title-text">仅预览（不写入磁盘）</span></span>
              <span class="switch-desc">先在结果表格中核对“识别来源 / 原时间 / 目标时间”，确认无误后再一键执行。</span>
            </div>
            <label class="toggle" aria-label="仅预览模式开关">
              <input type="checkbox" id="sw-dry-run" ${state.options.dry_run ? 'checked' : ''} />
              <span class="toggle-slider"></span>
            </label>
          </div>

          <div class="switch-row">
            <div class="switch-info">
              <span class="switch-title">${icons.refresh}<span class="switch-title-text">修复后自动扫描媒体库（Android）</span></span>
              <span class="switch-desc">自动调用系统 MediaScanner 立即刷新相册排序，免重启、免 Root。</span>
            </div>
            <label class="toggle" aria-label="自动扫描媒体库">
              <input type="checkbox" id="sw-auto-scan" ${state.autoScanMedia ? 'checked' : ''} />
              <span class="toggle-slider"></span>
            </label>
          </div>

          <div class="switch-row">
            <div class="switch-info">
              <span class="switch-title">${icons.bolt}<span class="switch-title-text">Root 回退增强（可选）</span></span>
              <span class="switch-desc">当修复已存在文件触发 FUSE 权限拦截时，自动回退至 /data/media/0/ 真实路径修改。</span>
            </div>
            <label class="toggle" aria-label="Root回退增强">
              <input type="checkbox" id="sw-root-fallback" ${state.options.enable_root_fallback ? 'checked' : ''} />
              <span class="toggle-slider"></span>
            </label>
          </div>
        </div>
      </section>

      ${
        state.running && state.progress
          ? `
        <section class="panel progress-card" aria-live="polite">
          <div class="progress-head">
            <strong>${state.options.dry_run ? '正在扫描并推断时间...' : '正在执行时间修复...'}</strong>
            <span class="mono" id="live-progress-label">${state.progress.processed} / ${state.progress.total} (${pct}%)</span>
          </div>
          <div class="progress-track">
            <div class="progress-fill" id="live-progress-fill" style="width: ${Math.max(pct, 6)}%"></div>
          </div>
          <div class="progress-file mono" id="live-progress-file">${escapeHtml(state.progress.current_file)}</div>
        </section>
      `
          : ''
      }

      <div class="action-bar">
        <div class="safety-pill">
          ${icons.shield}
          <span>零文件内容修改承诺 · 当前时区微调 ${state.options.timezone_shift_minutes >= 0 ? '+' : ''}${state.options.timezone_shift_minutes} 分钟</span>
        </div>
        <button type="button" class="btn btn-primary btn-lg" id="btn-start-task" ${state.running ? 'disabled' : ''}>
          ${state.options.dry_run ? `${icons.eye} 开始扫描并预览` : `${icons.play} 立即执行修复`}
        </button>
      </div>
    </div>
  `;
}

function renderResultsView(): string {
  if (!state.report) {
    return `
      <div class="page-header">
        <div>
          <h1 class="page-title">预览与执行结果</h1>
          <p class="page-subtitle">在工作台选择 ZIP 压缩包或目录并开始扫描后，将在此展示详细对照表。</p>
        </div>
      </div>
      <section class="panel empty-state">
        <h3>尚无扫描记录</h3>
        <p>请先在“工作台”点击「开始扫描并预览」查看每张照片和视频的时间推断结果。</p>
        <div style="margin-top: 16px;">
          <button type="button" class="btn btn-primary" data-nav="home">返回工作台</button>
        </div>
      </section>
    `;
  }

  const s = state.report.summary;
  const rows = filteredRecords();
  const canApplyNow = state.lastRunWasDry && s.total_files - s.unrecognized > 0;
  const errorTotal = s.permission_denied_count + s.error_count;

  return `
    <div class="page-header">
      <div class="page-header-copy">
        <h1 class="page-title">${state.lastRunWasDry ? '时间推断预览（未写入磁盘）' : '执行结果报告'}</h1>
        <p class="page-subtitle">
          共处理 ${s.total_files} 个媒体文件 · 耗时 ${s.elapsed_ms} ms
          ${state.lastMediaScanText ? ` · ${escapeHtml(state.lastMediaScanText)}` : ''}
        </p>
      </div>
      <div class="page-header-actions">
        ${
          s.unrecognized > 0
            ? `<button type="button" class="btn btn-secondary" id="btn-export-csv">${icons.download} 导出未识别列表 (${s.unrecognized})</button>`
            : ''
        }
        ${
          canApplyNow
            ? `<button type="button" class="btn btn-primary" id="btn-apply-confirmed" ${state.running ? 'disabled' : ''}>${icons.check} 确认无误，一键执行写入</button>`
            : `<button type="button" class="btn btn-secondary" data-nav="home">返回工作台</button>`
        }
      </div>
    </div>

    ${
      s.permission_denied_count > 0
        ? `<div class="banner banner-warn">
            <div class="banner-content">
              <strong>检测到 ${s.permission_denied_count} 个文件触发 Android FUSE 权限限制 (Operation not permitted)</strong>
              <span>建议改用“模式一：ZIP 边解压边修复”（免 Root），或在工作台开启“Root 回退增强”后重试。</span>
            </div>
          </div>`
        : ''
    }

    <div class="stack">
      <div class="stats-grid" aria-label="统计摘要">
        <div class="stat-card">
          <span class="stat-label">媒体文件总数</span>
          <span class="stat-value">${s.total_files}</span>
          <span class="stat-sub">${state.lastRunWasDry ? '仅预览模式' : `成功修复 ${s.fixed_count} 项`}</span>
        </div>
        <div class="stat-card info">
          <span class="stat-label">EXIF / 视频元数据</span>
          <span class="stat-value">${s.exif_video_hits}</span>
          <span class="stat-sub">DateTimeOriginal / mvhd</span>
        </div>
        <div class="stat-card accent">
          <span class="stat-label">已知文件名命中</span>
          <span class="stat-value">${s.known_filename_hits}</span>
          <span class="stat-sub">IMG / VID / Screenshot / mmexport</span>
        </div>
        <div class="stat-card success">
          <span class="stat-label">通用推理 / Takeout</span>
          <span class="stat-value">${s.generic_filename_hits + s.takeout_json_hits}</span>
          <span class="stat-sub">正则 ${s.generic_filename_hits} · JSON ${s.takeout_json_hits}</span>
        </div>
        <div class="stat-card warn">
          <span class="stat-label">未识别文件</span>
          <span class="stat-value">${s.unrecognized}</span>
          <span class="stat-sub">${s.unrecognized > 0 ? '可筛选并导出 CSV' : '全部已识别'}</span>
        </div>
      </div>

      <section class="panel">
        <div class="toolbar">
          <div class="filter-tabs" role="tablist" aria-label="按类别筛选结果">
            <button type="button" class="filter-tab ${state.filter === 'all' ? 'active' : ''}" data-filter="all">全部 (${s.total_files})</button>
            <button type="button" class="filter-tab ${state.filter === 'ready_or_fixed' ? 'active' : ''}" data-filter="ready_or_fixed">${state.lastRunWasDry ? '待写入' : '已修复'}</button>
            <button type="button" class="filter-tab ${state.filter === 'metadata' ? 'active' : ''}" data-filter="metadata">元数据 (${s.exif_video_hits})</button>
            <button type="button" class="filter-tab ${state.filter === 'filename' ? 'active' : ''}" data-filter="filename">文件名/JSON (${s.known_filename_hits + s.generic_filename_hits + s.takeout_json_hits})</button>
            <button type="button" class="filter-tab ${state.filter === 'unrecognized' ? 'active' : ''}" data-filter="unrecognized">未识别 (${s.unrecognized})</button>
            ${
              errorTotal > 0
                ? `<button type="button" class="filter-tab ${state.filter === 'errors' ? 'active' : ''}" data-filter="errors">受限/异常 (${errorTotal})</button>`
                : ''
            }
          </div>

          <div class="search-box">
            ${icons.search}
            <input
              type="search"
              id="input-search-records"
              class="search-input"
              placeholder="搜索文件名或子目录..."
              value="${escapeHtml(state.searchQuery)}"
              aria-label="搜索结果列表"
            />
          </div>
        </div>

        ${
          rows.length === 0
            ? `<div class="empty-state"><h3>当前筛选条件下没有匹配文件</h3><p>尝试切换筛选标签或清空搜索关键词。</p></div>`
            : `
          <div tabindex="0" role="region" aria-labelledby="results-table-caption" class="table-wrapper">
            <table class="results-table">
              <caption id="results-table-caption">照片与视频修改时间预览及执行结果表</caption>
              <thead>
                <tr>
                  <th scope="col">文件名</th>
                  <th scope="col">识别来源</th>
                  <th scope="col">原时间</th>
                  <th scope="col">目标时间</th>
                  <th scope="col">状态</th>
                </tr>
              </thead>
              <tbody>
                ${rows
                  .map(
                    (r) => `
                  <tr>
                    <th scope="row" class="file-cell">
                      <div class="file-name">${escapeHtml(r.file_name)}</div>
                      <div class="file-rel mono">${escapeHtml(r.relative_path)}</div>
                    </th>
                    <td>${formatSourceBadge(r.source, r.source_detail)}</td>
                    <td class="mono time-col">${escapeHtml(r.original_time ?? '—')}</td>
                    <td class="mono time-col"><strong>${escapeHtml(r.target_time ?? '—')}</strong></td>
                    <td>
                      ${formatStatusBadge(r.status)}
                      ${r.message ? `<span class="cell-note">${escapeHtml(r.message)}</span>` : ''}
                    </td>
                  </tr>
                `,
                  )
                  .join('')}
              </tbody>
            </table>
          </div>
        `
        }
      </section>
    </div>
  `;
}

function renderSettingsView(): string {
  const shift = state.options.timezone_shift_minutes;
  return `
    <div class="page-header">
      <div class="page-header-copy">
        <h1 class="page-title">设置与平台工具</h1>
        <p class="page-subtitle">配置推断顺序、时区偏移微调、外观主题及 Android 系统媒体库维护工具。</p>
      </div>
    </div>

    <div class="stack">
      <section class="panel">
        <div class="panel-header" style="margin-bottom: 0;">
          <div class="panel-header-text">
            <h2 class="panel-title">外观与主题</h2>
            <p class="panel-hint">自动适配 Windows 与 Android 深浅色系统设置，也可手动切换。</p>
          </div>
          <div class="segmented" role="group" aria-label="界面主题">
            <button type="button" data-theme-choice="system" class="${state.theme === 'system' ? 'active' : ''}">跟随系统</button>
            <button type="button" data-theme-choice="light" class="${state.theme === 'light' ? 'active' : ''}">浅色</button>
            <button type="button" data-theme-choice="dark" class="${state.theme === 'dark' ? 'active' : ''}">深色</button>
          </div>
        </div>
      </section>

      <section class="panel">
        <div class="panel-header">
          <div class="panel-header-text">
            <h2 class="panel-title">${icons.clock}<span>时区偏移微调</span></h2>
            <p class="panel-hint">若遇到相机时钟偏差或跨时区导出导致整体快/慢数小时，可在此统一加减分钟数（默认 0）。</p>
          </div>
        </div>
        <div class="tz-controls">
          <div class="tz-input-row">
            <label for="input-tz-shift" style="font-size: 13px; font-weight: 550;">偏移量（分钟）：</label>
            <input id="input-tz-shift" class="tz-input" type="number" step="30" min="-1440" max="1440" value="${shift}" />
          </div>
          <div class="preset-chips">
            <button type="button" class="chip" data-tz-preset="-480">-8 小时</button>
            <button type="button" class="chip" data-tz-preset="-60">-1 小时</button>
            <button type="button" class="chip" data-tz-preset="0">归零 (0)</button>
            <button type="button" class="chip" data-tz-preset="60">+1 小时</button>
            <button type="button" class="chip" data-tz-preset="480">+8 小时</button>
          </div>
        </div>
      </section>

      <section class="panel">
        <div class="panel-header">
          <div class="panel-header-text">
            <h2 class="panel-title">文件系统与解压选项</h2>
            <p class="panel-hint">控制 Windows 创建时间同步及 Takeout 伴随 JSON 文件处理行为。</p>
          </div>
        </div>
        <div class="switch-list">
          <div class="switch-row">
            <div class="switch-info">
              <span class="switch-title"><span class="switch-title-text">Windows 同步修改创建时间 (CreationTime)</span></span>
              <span class="switch-desc">通过 Win32 SetFileTime 仅写文件时间属性，同步更新创建与修改时间，不触碰文件数据。</span>
            </div>
            <label class="toggle">
              <input type="checkbox" id="sw-win-ctime" ${state.options.set_creation_time_windows ? 'checked' : ''} />
              <span class="toggle-slider"></span>
            </label>
          </div>

          <div class="switch-row">
            <div class="switch-info">
              <span class="switch-title"><span class="switch-title-text">ZIP 解压时跳过写入 Takeout .json 伴随文件</span></span>
              <span class="switch-desc">核心引擎仍会在内存中读取 ZIP 内的 .json 兜底时间，开启后不会在目标相册留下多余的 .json 文件。</span>
            </div>
            <label class="toggle">
              <input type="checkbox" id="sw-skip-json" ${state.options.skip_json_sidecars ? 'checked' : ''} />
              <span class="toggle-slider"></span>
            </label>
          </div>
        </div>
      </section>

      <section class="panel">
        <div class="panel-header">
          <div class="panel-header-text">
            <h2 class="panel-title">Android 专属维护工具</h2>
            <p class="panel-hint">日常推荐免 Root 方案（所有文件权限 + MediaScanner）。仅在系统相册缓存顽固错乱时使用 Root 重建。</p>
          </div>
        </div>

        <div class="switch-list">
          <div class="tool-row">
            <div class="switch-info">
              <span class="switch-title"><span class="switch-title-text">所有文件访问权限</span></span>
              <span class="switch-desc">状态：${state.platform.isAndroid ? (state.platform.storageGranted ? '已授权' : '未授权') : '当前非 Android 端（无需申请）'}</span>
            </div>
            <button type="button" class="btn btn-secondary" id="btn-settings-storage" ${!state.platform.isAndroid ? 'disabled' : ''}>
              检查 / 申请权限
            </button>
          </div>

          <div class="tool-row">
            <div class="switch-info">
              <span class="switch-title"><span class="switch-title-text">重建媒体库索引（需 Root）</span></span>
              <span class="switch-desc">自动识别系统媒体存储包名（跳过 .overlay），二次确认后执行 pm clear 清理缓存。</span>
            </div>
            <button type="button" class="btn btn-danger" id="btn-rebuild-mediastore">
              重建媒体库索引（需 Root）
            </button>
          </div>
        </div>
      </section>
    </div>
  `;
}

function render(): void {
  const root = document.getElementById('app');
  if (!root) return;

  const content =
    state.tab === 'home'
      ? renderHomeView()
      : state.tab === 'results'
        ? renderResultsView()
        : renderSettingsView();

  root.innerHTML = `
    <div class="app-shell">
      ${renderSidebar()}
      <main class="main-area">${content}</main>
    </div>
  `;

  bindEvents();
}

function bindEvents(): void {
  // Navigation buttons
  document.querySelectorAll<HTMLElement>('[data-nav]').forEach((el) => {
    el.addEventListener('click', () => {
      const target = el.dataset.nav as TabPage;
      state.tab = target;
      render();
    });
  });

  // Work mode selector
  document.querySelectorAll<HTMLElement>('[data-mode]').forEach((el) => {
    el.addEventListener('click', () => {
      state.mode = el.dataset.mode as WorkMode;
      render();
    });
  });

  // Inference strategy selector
  document.querySelectorAll<HTMLElement>('[data-strategy]').forEach((el) => {
    el.addEventListener('click', () => {
      state.options.strategy = el.dataset.strategy as FixOptions['strategy'];
      render();
    });
  });

  // Path inputs & native pickers
  const zipInput = document.getElementById('input-zip-path') as HTMLInputElement | null;
  zipInput?.addEventListener('input', () => {
    state.zipPath = zipInput.value;
  });

  const outInput = document.getElementById('input-output-dir') as HTMLInputElement | null;
  outInput?.addEventListener('input', () => {
    state.outputDir = outInput.value;
  });

  const targetInput = document.getElementById('input-target-dir') as HTMLInputElement | null;
  targetInput?.addEventListener('input', () => {
    state.targetDir = targetInput.value;
  });

  document.getElementById('btn-pick-zip')?.addEventListener('click', async () => {
    try {
      const p = await pickZipFile();
      if (p) {
        state.zipPath = p;
        render();
      }
    } catch (err) {
      showToast(`选择 ZIP 失败：${String(err)}`, 'error');
    }
  });

  document.getElementById('btn-pick-out')?.addEventListener('click', async () => {
    try {
      const p = await pickDirectory('选择解压输出目录');
      if (p) {
        state.outputDir = p;
        render();
      }
    } catch (err) {
      showToast(`选择输出目录失败：${String(err)}`, 'error');
    }
  });

  document.getElementById('btn-pick-target')?.addEventListener('click', async () => {
    try {
      const p = await pickDirectory('选择待修复的已解压文件夹');
      if (p) {
        state.targetDir = p;
        render();
      }
    } catch (err) {
      showToast(`选择目录失败：${String(err)}`, 'error');
    }
  });

  // Switches
  const swDry = document.getElementById('sw-dry-run') as HTMLInputElement | null;
  swDry?.addEventListener('change', () => {
    state.options.dry_run = swDry.checked;
    render();
  });

  const swScan = document.getElementById('sw-auto-scan') as HTMLInputElement | null;
  swScan?.addEventListener('change', () => {
    state.autoScanMedia = swScan.checked;
  });

  const swRoot = document.getElementById('sw-root-fallback') as HTMLInputElement | null;
  swRoot?.addEventListener('change', () => {
    state.options.enable_root_fallback = swRoot.checked;
  });

  const swWinCtime = document.getElementById('sw-win-ctime') as HTMLInputElement | null;
  swWinCtime?.addEventListener('change', () => {
    state.options.set_creation_time_windows = swWinCtime.checked;
  });

  const swSkipJson = document.getElementById('sw-skip-json') as HTMLInputElement | null;
  swSkipJson?.addEventListener('change', () => {
    state.options.skip_json_sidecars = swSkipJson.checked;
  });

  // Main execution actions
  document.getElementById('btn-start-task')?.addEventListener('click', () => {
    void executeTask();
  });

  document.getElementById('btn-apply-confirmed')?.addEventListener('click', () => {
    void executeTask(false);
  });

  // Android permission buttons
  const grantHandler = async () => {
    try {
      const res = await requestAndroidStoragePermission();
      state.platform.storageGranted = res.granted;
      render();
      showToast(
        res.granted ? '已获得所有文件访问权限' : '尚未授予权限，请在系统设置中开启',
        res.granted ? 'success' : 'warn',
      );
    } catch (err) {
      showToast(`权限请求失败：${String(err)}`, 'error');
    }
  };
  document.getElementById('btn-grant-storage')?.addEventListener('click', grantHandler);
  document.getElementById('btn-settings-storage')?.addEventListener('click', grantHandler);

  // Results filters & search
  document.querySelectorAll<HTMLElement>('[data-filter]').forEach((el) => {
    el.addEventListener('click', () => {
      state.filter = el.dataset.filter as ResultFilter;
      render();
    });
  });

  const searchInput = document.getElementById('input-search-records') as HTMLInputElement | null;
  searchInput?.addEventListener('input', () => {
    state.searchQuery = searchInput.value;
    const pos = searchInput.selectionStart ?? searchInput.value.length;
    render();
    const fresh = document.getElementById('input-search-records') as HTMLInputElement | null;
    fresh?.focus();
    fresh?.setSelectionRange(pos, pos);
  });

  document.getElementById('btn-export-csv')?.addEventListener('click', async () => {
    if (!state.report) return;
    try {
      const res = await exportUnrecognizedReport(state.report.records);
      if (res.savedPath) {
        showToast(`已导出 ${res.count} 条未识别记录至 ${res.savedPath}`, 'success');
      } else {
        showToast('已取消导出', 'warn');
      }
    } catch (err) {
      showToast(`导出 CSV 失败：${String(err)}`, 'error');
    }
  });

  // Settings theme & timezone
  document.querySelectorAll<HTMLElement>('[data-theme-choice]').forEach((el) => {
    el.addEventListener('click', () => {
      applyTheme(el.dataset.themeChoice as ThemeMode);
      render();
    });
  });

  const tzInput = document.getElementById('input-tz-shift') as HTMLInputElement | null;
  tzInput?.addEventListener('change', () => {
    const val = Number.parseInt(tzInput.value, 10);
    state.options.timezone_shift_minutes = Number.isFinite(val) ? val : 0;
  });

  document.querySelectorAll<HTMLElement>('[data-tz-preset]').forEach((el) => {
    el.addEventListener('click', () => {
      state.options.timezone_shift_minutes = Number.parseInt(el.dataset.tzPreset || '0', 10);
      render();
    });
  });

  // Root rebuild MediaStore button
  document.getElementById('btn-rebuild-mediastore')?.addEventListener('click', () => {
    void openRebuildMediaStoreDialog();
  });
}

function setupModalListeners(): void {
  const dialog = document.getElementById('rebuild-dialog') as HTMLDialogElement | null;
  if (!dialog) return;

  dialog.addEventListener('close', async () => {
    const choice = dialog.returnValue;
    dialog.returnValue = '';
    if (choice !== 'confirm' || !state.detectedMediaPkg) return;

    try {
      const res = await rebuildAndroidMediaStore(state.detectedMediaPkg);
      if (res.success) {
        showToast(
          `媒体库缓存已清理 (${state.detectedMediaPkg})！请立即重启手机并等待相册重建完成。`,
          'success',
        );
      } else {
        showToast(`重建未执行：${res.output}`, 'warn');
      }
    } catch (err) {
      showToast(`执行 pm clear 失败：${String(err)}`, 'error');
    }
  });
}

async function bootstrap(): Promise<void> {
  applyTheme(state.theme);
  setupModalListeners();

  try {
    state.platform = await getPlatformInfo();
  } catch {
    // Keep defaults if unavailable
  }

  await listenTaskProgress((evt) => {
    state.progress = evt;
    updateProgressDomOnly();
  });

  render();
}

void bootstrap();
