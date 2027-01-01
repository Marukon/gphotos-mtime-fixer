package com.marukon.gphotosfixer.bridge

import android.Manifest
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import android.provider.MediaStore
import android.provider.OpenableColumns
import android.content.res.Configuration
import android.provider.Settings
import android.view.View
import android.webkit.WebView
import androidx.activity.result.ActivityResult
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.InvokeArg
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSArray
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.io.File
import java.io.FileOutputStream
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger

@InvokeArg
class ScanMediaArgs {
    var paths: Array<String> = emptyArray()
}

@InvokeArg
class RebuildMediaStoreArgs {
    var packageName: String = ""
}

@TauriPlugin
class AndroidBridgePlugin(private val activity: Activity) : Plugin(activity) {

    companion object {
        private val ALLOWED_MEDIA_PACKAGES = setOf(
            "com.android.providers.media.module",
            "com.google.android.providers.media.module"
        )
    }

    override fun load(webView: WebView) {
        super.load(webView)
        // Ensure Android 15/16 edge-to-edge system bars & punch-hole/island cutouts
        // never overlap the WebView UI across all OEM skins.
        activity.runOnUiThread {
            val contentView = activity.findViewById<View>(android.R.id.content) ?: return@runOnUiThread
            val isNight = (activity.resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK) ==
                Configuration.UI_MODE_NIGHT_YES
            contentView.setBackgroundColor(if (isNight) 0xFF101413.toInt() else 0xFFF5F6F3.toInt())
            val controller = WindowInsetsControllerCompat(activity.window, contentView)
            controller.isAppearanceLightStatusBars = !isNight
            controller.isAppearanceLightNavigationBars = !isNight

            ViewCompat.setOnApplyWindowInsetsListener(contentView) { view, windowInsets ->
                val bars = windowInsets.getInsets(
                    WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout()
                )
                view.setPadding(bars.left, bars.top, bars.right, bars.bottom)
                WindowInsetsCompat.CONSUMED
            }
            ViewCompat.requestApplyInsets(contentView)
        }
    }

    @Command
    fun checkStoragePermission(invoke: Invoke) {
        val granted = isAllFilesAccessGranted()
        val ret = JSObject()
        ret.put("granted", granted)
        ret.put("sdkInt", Build.VERSION.SDK_INT)
        ret.put("isAndroid", true)
        invoke.resolve(ret)
    }

    @Command
    fun requestStoragePermission(invoke: Invoke) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            if (!Environment.isExternalStorageManager()) {
                val intent = try {
                    Intent(
                        Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION,
                        Uri.parse("package:${activity.packageName}")
                    )
                } catch (_: Exception) {
                    Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION)
                }
                startActivityForResult(invoke, intent, "onPermissionSettingsReturned")
                return
            }
        } else {
            val perms = arrayOf(
                Manifest.permission.READ_EXTERNAL_STORAGE,
                Manifest.permission.WRITE_EXTERNAL_STORAGE
            )
            ActivityCompat.requestPermissions(activity, perms, 1001)
        }
        checkStoragePermission(invoke)
    }

    @ActivityCallback
    private fun onPermissionSettingsReturned(invoke: Invoke, _result: ActivityResult) {
        checkStoragePermission(invoke)
    }

    @Command
    fun pickDirectory(invoke: Invoke) {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT_TREE).apply {
            addFlags(
                Intent.FLAG_GRANT_READ_URI_PERMISSION or
                    Intent.FLAG_GRANT_WRITE_URI_PERMISSION or
                    Intent.FLAG_GRANT_PERSISTABLE_URI_PERMISSION
            )
        }
        startActivityForResult(invoke, intent, "onDirectoryPicked")
    }

    @ActivityCallback
    private fun onDirectoryPicked(invoke: Invoke, result: ActivityResult) {
        val ret = JSObject()
        if (result.resultCode != Activity.RESULT_OK || result.data?.data == null) {
            ret.put("path", null)
            ret.put("cancelled", true)
            invoke.resolve(ret)
            return
        }
        val uri = result.data!!.data!!
        val resolved = resolveTreeUriToFilePath(uri)
        ret.put("path", resolved)
        ret.put("cancelled", resolved == null)
        invoke.resolve(ret)
    }

    @Command
    fun pickZipFile(invoke: Invoke) {
        val intent = Intent(Intent.ACTION_OPEN_DOCUMENT).apply {
            addCategory(Intent.CATEGORY_OPENABLE)
            type = "*/*"
            putExtra(
                Intent.EXTRA_MIME_TYPES,
                arrayOf("application/zip", "application/x-zip-compressed", "application/octet-stream")
            )
        }
        startActivityForResult(invoke, intent, "onZipPicked")
    }

    @ActivityCallback
    private fun onZipPicked(invoke: Invoke, result: ActivityResult) {
        val ret = JSObject()
        if (result.resultCode != Activity.RESULT_OK || result.data?.data == null) {
            ret.put("path", null)
            ret.put("cancelled", true)
            invoke.resolve(ret)
            return
        }
        val uri = result.data!!.data!!
        val resolved = resolveDocumentUriToFilePath(uri) ?: copyUriToCacheFile(uri)
        ret.put("path", resolved)
        ret.put("cancelled", resolved == null)
        invoke.resolve(ret)
    }

    @Command
    fun scanMediaFiles(invoke: Invoke) {
        val args = invoke.parseArgs(ScanMediaArgs::class.java)
        val paths = args.paths.filter { it.isNotBlank() }.toTypedArray()

        if (paths.isEmpty()) {
            val ret = JSObject()
            ret.put("scannedCount", 0)
            ret.put("totalCount", 0)
            invoke.resolve(ret)
            return
        }

        Thread {
            val latch = CountDownLatch(paths.size)
            val scanned = AtomicInteger(0)
            try {
                MediaScannerConnection.scanFile(
                    activity.applicationContext,
                    paths,
                    null
                ) { _, uri ->
                    if (uri != null) {
                        scanned.incrementAndGet()
                    }
                    latch.countDown()
                }
                latch.await(20, TimeUnit.SECONDS)
            } catch (_: Exception) {
                // Best-effort MediaScanner notification
            }
            val ret = JSObject()
            ret.put("scannedCount", scanned.get())
            ret.put("totalCount", paths.size)
            invoke.resolve(ret)
        }.start()
    }

    @Command
    fun checkRootAvailable(invoke: Invoke) {
        Thread {
            val available = try {
                val proc = ProcessBuilder("su", "-c", "id")
                    .redirectErrorStream(true)
                    .start()
                val ok = proc.waitFor(5, TimeUnit.SECONDS) && proc.exitValue() == 0
                ok
            } catch (_: Exception) {
                false
            }
            val ret = JSObject()
            ret.put("available", available)
            invoke.resolve(ret)
        }.start()
    }

    @Command
    fun detectMediaProviderPackage(invoke: Invoke) {
        Thread {
            val candidates = mutableListOf<String>()
            var selected: String? = null
            try {
                val proc = ProcessBuilder("su", "-c", "pm list packages")
                    .redirectErrorStream(true)
                    .start()
                val output = proc.inputStream.bufferedReader().readText()
                proc.waitFor(10, TimeUnit.SECONDS)

                for (line in output.lineSequence()) {
                    val pkg = line.trim().removePrefix("package:")
                    if (pkg.isBlank() || pkg.contains(".overlay", ignoreCase = true)) {
                        continue
                    }
                    if (pkg in ALLOWED_MEDIA_PACKAGES) {
                        candidates.add(pkg)
                    }
                }
                // Prefer Google Media Provider if present, otherwise AOSP Media Provider
                selected = candidates.firstOrNull { it == "com.google.android.providers.media.module" }
                    ?: candidates.firstOrNull { it == "com.android.providers.media.module" }
            } catch (_: Exception) {
                // Root unavailable or denied
            }

            val ret = JSObject()
            ret.put("packageName", selected)
            val arr = JSArray()
            candidates.forEach { arr.put(it) }
            ret.put("candidates", arr)
            invoke.resolve(ret)
        }.start()
    }

    @Command
    fun rebuildMediaStore(invoke: Invoke) {
        val args = invoke.parseArgs(RebuildMediaStoreArgs::class.java)
        val pkg = args.packageName.trim()

        if (pkg !in ALLOWED_MEDIA_PACKAGES) {
            invoke.reject("安全拦截：仅允许清理系统媒体存储包名 ($ALLOWED_MEDIA_PACKAGES)")
            return
        }

        Thread {
            try {
                val proc = ProcessBuilder("su", "-c", "pm clear $pkg")
                    .redirectErrorStream(true)
                    .start()
                val output = proc.inputStream.bufferedReader().readText().trim()
                val finished = proc.waitFor(15, TimeUnit.SECONDS)
                val success = finished && proc.exitValue() == 0

                val ret = JSObject()
                ret.put("success", success)
                ret.put("output", if (output.isEmpty()) "Executed pm clear $pkg" else output)
                invoke.resolve(ret)
            } catch (e: Exception) {
                invoke.reject("Root 执行失败: ${e.message}")
            }
        }.start()
    }

    private fun isAllFilesAccessGranted(): Boolean {
        return if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            Environment.isExternalStorageManager()
        } else {
            ContextCompat.checkSelfPermission(
                activity,
                Manifest.permission.WRITE_EXTERNAL_STORAGE
            ) == PackageManager.PERMISSION_GRANTED
        }
    }

    private fun resolveTreeUriToFilePath(treeUri: Uri): String? {
        return try {
            val docId = DocumentsContract.getTreeDocumentId(treeUri)
            documentIdToExternalPath(docId)
        } catch (_: Exception) {
            null
        }
    }

    private fun resolveDocumentUriToFilePath(uri: Uri): String? {
        if ("file".equals(uri.scheme, ignoreCase = true)) {
            return uri.path
        }
        try {
            if (DocumentsContract.isDocumentUri(activity, uri)) {
                val docId = DocumentsContract.getDocumentId(uri)
                when (uri.authority) {
                    "com.android.externalstorage.documents" -> {
                        val path = documentIdToExternalPath(docId)
                        if (path != null && File(path).exists()) return path
                    }
                    "com.android.providers.downloads.documents" -> {
                        if (docId.startsWith("raw:")) {
                            val raw = docId.removePrefix("raw:")
                            if (File(raw).exists()) return raw
                        }
                    }
                }
            }
            // Attempt MediaStore _data lookup as fallback
            activity.contentResolver.query(
                uri,
                arrayOf(MediaStore.MediaColumns.DATA),
                null,
                null,
                null
            )?.use { cursor ->
                if (cursor.moveToFirst()) {
                    val idx = cursor.getColumnIndex(MediaStore.MediaColumns.DATA)
                    if (idx >= 0) {
                        val candidate = cursor.getString(idx)
                        if (!candidate.isNullOrBlank() && File(candidate).exists()) {
                            return candidate
                        }
                    }
                }
            }
        } catch (_: Exception) {
            // Fall through to cache copy if needed
        }
        return null
    }

    private fun documentIdToExternalPath(docId: String): String? {
        val parts = docId.split(":", limit = 2)
        if (parts.isEmpty()) return null
        val volume = parts[0]
        val rel = if (parts.size > 1) parts[1].trimStart('/') else ""

        return if ("primary".equals(volume, ignoreCase = true)) {
            val base = Environment.getExternalStorageDirectory().absolutePath
            if (rel.isEmpty()) base else "$base/$rel"
        } else if (volume.isNotBlank() && !volume.equals("home", ignoreCase = true)) {
            if (rel.isEmpty()) "/storage/$volume" else "/storage/$volume/$rel"
        } else {
            val base = Environment.getExternalStorageDirectory().absolutePath
            if (rel.isEmpty()) "$base/Documents" else "$base/Documents/$rel"
        }
    }

    private fun copyUriToCacheFile(uri: Uri): String? {
        return try {
            var displayName = "selected_archive.zip"
            activity.contentResolver.query(uri, null, null, null, null)?.use { cursor ->
                val idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME)
                if (idx >= 0 && cursor.moveToFirst()) {
                    cursor.getString(idx)?.let { displayName = it }
                }
            }
            val cacheDir = File(activity.cacheDir, "zip_imports").apply { mkdirs() }
            val outFile = File(cacheDir, displayName)
            activity.contentResolver.openInputStream(uri)?.use { input ->
                FileOutputStream(outFile).use { output ->
                    input.copyTo(output, bufferSize = 64 * 1024)
                }
            }
            outFile.absolutePath
        } catch (_: Exception) {
            null
        }
    }
}
