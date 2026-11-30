package com.koda.player

import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.os.Environment
import android.provider.MediaStore
import android.provider.Settings
import androidx.core.content.FileProvider
import org.videolan.libvlc.LibVLC
import java.io.File
import java.lang.ref.WeakReference

object KodaBridge {
    @Volatile
    private var appContext: Context? = null

    @Volatile
    private var activityRef: WeakReference<MainActivity>? = null

    @Volatile
    private var libVlc: LibVLC? = null

    fun attachActivity(activity: MainActivity) {
        appContext = activity.applicationContext
        activityRef = WeakReference(activity)
    }

    @JvmStatic
    fun initApp(activity: Activity): String {
        val ctx = activity.applicationContext
        appContext = ctx
        if (activity is MainActivity) {
            activityRef = WeakReference(activity)
        }
        val ptr = ensureLibVlc(ctx)
        val filesDir = ctx.filesDir?.absolutePath ?: ""
        val cacheDir = ctx.cacheDir?.absolutePath ?: ""
        return "$filesDir\n$cacheDir\n$ptr"
    }

    @Synchronized
    private fun ensureLibVlc(ctx: Context): Long {
        val existing = libVlc ?: runCatching {
            LibVLC(ctx, arrayListOf("--no-video", "--quiet", "--no-osd", "--http-reconnect"))
        }.getOrNull()?.also { libVlc = it } ?: return 0L

        return extractNativeInstance(existing)
    }

    private fun extractNativeInstance(instance: LibVLC): Long {
        var cls: Class<*>? = instance.javaClass
        while (cls != null) {
            try {
                val field = cls.getDeclaredField("mInstance")
                field.isAccessible = true
                return field.getLong(instance)
            } catch (_: NoSuchFieldException) {
                cls = cls.superclass
            } catch (_: Throwable) {
                return 0L
            }
        }
        return 0L
    }

    @JvmStatic
    fun resolveYouTubeAudio(videoId: String, preferOpus: Boolean): String =
        YouTubeExtractor.resolveAudioUrl(videoId, preferOpus)

    @JvmStatic
    fun updatePlayback(
        title: String,
        artist: String,
        album: String,
        durationMs: Long,
        positionMs: Long,
        playing: Boolean,
        art: String,
    ) {
        val ctx = appContext ?: return
        KodaPlaybackService.update(ctx, title, artist, album, durationMs, positionMs, playing, art)
    }

    @JvmStatic
    fun getMusicDirs(): String {
        val ctx = appContext ?: return ""
        val dirs = linkedSetOf<String>()

        runCatching {
            val uri = MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
            val projection = arrayOf(MediaStore.Audio.Media.DATA)
            ctx.contentResolver.query(uri, projection, "${MediaStore.Audio.Media.IS_MUSIC} != 0", null, null)
                ?.use { cursor ->
                    val col = cursor.getColumnIndex(MediaStore.Audio.Media.DATA)
                    while (col >= 0 && cursor.moveToNext()) {
                        val path = cursor.getString(col) ?: continue
                        val parent = File(path).parentFile
                        if (parent != null && parent.isDirectory && parent.canRead()) {
                            dirs.add(parent.absolutePath)
                        }
                    }
                }
        }

        listOfNotNull(
            Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC),
            Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
        ).forEach { folder ->
            if (folder.isDirectory && folder.canRead()) {
                dirs.add(folder.absolutePath)
            }
        }

        return dirs.joinToString("\n")
    }

    @JvmStatic
    fun requestAudioPermission() {
        val activity = activityRef?.get() ?: return
        activity.runOnUiThread {
            activity.requestMediaAndNotificationPermissions()
        }
    }

    @JvmStatic
    fun copyToClipboard(text: String): Boolean {
        val ctx = appContext ?: return false
        return runCatching {
            val cm = ctx.getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
            cm.setPrimaryClip(ClipData.newPlainText("Koda", text))
            true
        }.getOrDefault(false)
    }

    @JvmStatic
    fun installApk(apkPath: String): String {
        val ctx = appContext ?: return "ERR:Contexto Android no disponible"
        val file = File(apkPath)
        if (!file.isFile) {
            return "ERR:No se encontró el APK descargado"
        }

        if (!ctx.packageManager.canRequestPackageInstalls()) {
            val permIntent = Intent(
                Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                Uri.parse("package:${ctx.packageName}"),
            ).apply {
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            ctx.startActivity(permIntent)
            return "PERMISSION:Activa 'Permitir desde esta fuente' para Koda y pulsa Instalar de nuevo."
        }

        return runCatching {
            val uri = FileProvider.getUriForFile(ctx, "${ctx.packageName}.fileprovider", file)
            val intent = Intent(Intent.ACTION_VIEW).apply {
                setDataAndType(uri, "application/vnd.android.package-archive")
                addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            }
            ctx.startActivity(intent)
            "OK"
        }.getOrElse { e ->
            "ERR:${e.message ?: "No se pudo abrir el instalador"}"
        }
    }

    fun safeSetInsets(top: Float, bottom: Float, left: Float, right: Float) {
        runCatching { nativeSetInsets(top, bottom, left, right) }
    }

    fun safeMediaAction(code: Int) {
        runCatching { nativeMediaAction(code) }
    }

    fun safeMediaSeek(positionMs: Long) {
        runCatching { nativeMediaSeek(positionMs) }
    }

    fun safeOnBackPressed(): Boolean =
        runCatching { nativeOnBackPressed() }.getOrDefault(false)

    fun safeOnLibraryPermissionGranted() {
        runCatching { nativeOnLibraryPermissionGranted() }
    }

    @JvmStatic
    external fun nativeSetInsets(top: Float, bottom: Float, left: Float, right: Float)

    @JvmStatic
    external fun nativeMediaAction(code: Int)

    @JvmStatic
    external fun nativeMediaSeek(positionMs: Long)

    @JvmStatic
    external fun nativeOnBackPressed(): Boolean

    @JvmStatic
    external fun nativeOnLibraryPermissionGranted()
}
