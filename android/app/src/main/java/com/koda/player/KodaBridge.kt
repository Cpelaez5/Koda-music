package com.koda.player

import android.Manifest
import android.app.Activity
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentValues
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.MediaStore
import android.provider.Settings
import androidx.core.content.ContextCompat
import androidx.core.content.FileProvider
import androidx.core.view.ViewCompat
import androidx.core.view.WindowInsetsCompat
import org.videolan.libvlc.LibVLC
import java.io.File
import java.lang.ref.WeakReference
import java.util.Locale

object KodaBridge {
    @Volatile
    private var appContext: Context? = null

    @Volatile
    private var activityRef: WeakReference<MainActivity>? = null

    @Volatile
    private var libVlc: LibVLC? = null

    @Volatile
    private var nativeLoaded: Boolean = false

    @Volatile
    private var remoteControlActive: Boolean = false

    @JvmStatic
    fun isRemoteControlActive(): Boolean = remoteControlActive

    private fun ensureNativeLoaded() {
        if (!nativeLoaded) {
            runCatching {
                System.loadLibrary("zuno_vlc")
                nativeLoaded = true
            }
        }
    }

    @Volatile
    private var insetTop: Float = 0f

    @Volatile
    private var insetBottom: Float = 0f

    @Volatile
    private var insetLeft: Float = 0f

    @Volatile
    private var insetRight: Float = 0f

    fun attachActivity(activity: MainActivity) {
        appContext = activity.applicationContext
        activityRef = WeakReference(activity)
        readInitialInsets(activity)
    }

    private fun readInitialInsets(activity: Activity) {
        val density = activity.resources.displayMetrics.density.coerceAtLeast(1f)
        val rootInsets = activity.window?.decorView?.let { ViewCompat.getRootWindowInsets(it) }
        if (rootInsets != null) {
            val bars = rootInsets.getInsets(
                WindowInsetsCompat.Type.systemBars() or
                    WindowInsetsCompat.Type.displayCutout() or
                    WindowInsetsCompat.Type.ime()
            )
            insetTop = bars.top / density
            insetBottom = bars.bottom / density
            insetLeft = bars.left / density
            insetRight = bars.right / density
            return
        }
        // Fallback before first layout pass so the UI never starts underneath the status bar.
        if (insetTop <= 0f) {
            val res = activity.resources
            val statusId = res.getIdentifier("status_bar_height", "dimen", "android")
            if (statusId > 0) {
                insetTop = res.getDimensionPixelSize(statusId) / density
            }
        }
        if (insetBottom <= 0f) {
            val res = activity.resources
            val navId = res.getIdentifier("navigation_bar_height", "dimen", "android")
            if (navId > 0) {
                // Gesture navigation bars are typically ~16-24dp; cap fallback cleanly until real insets arrive.
                insetBottom = (res.getDimensionPixelSize(navId) / density).coerceAtMost(24f)
            }
        }
    }

    @JvmStatic
    fun initApp(activity: Activity): String {
        ensureNativeLoaded()
        val ctx = activity.applicationContext
        appContext = ctx
        if (activity is MainActivity) {
            activityRef = WeakReference(activity)
        }
        readInitialInsets(activity)
        val ptr = ensureLibVlc(ctx)
        val filesDir = ctx.filesDir?.absolutePath ?: ""
        val cacheDir = ctx.cacheDir?.absolutePath ?: ""
        val insets = String.format(Locale.US, "%.2f,%.2f,%.2f,%.2f", insetTop, insetBottom, insetLeft, insetRight)
        // Koda DeepSound outputs directly via native AAudio Float32 (`AAUDIO_SESSION_ID_NONE`) and
        // computes FFT internally in Rust without Android Visualizer or OEM AudioEffect sessions.
        val session = 0
        return "$filesDir\n$cacheDir\n$ptr\n$insets\n$session"
    }

    @JvmStatic
    fun requestInsetsRefresh() {
        val activity = activityRef?.get() ?: return
        activity.runOnUiThread {
            activity.window?.decorView?.let { decor ->
                ViewCompat.requestApplyInsets(decor)
                readInitialInsets(activity)
                safeSetInsets(insetTop, insetBottom, insetLeft, insetRight)
            }
        }
    }

    @Synchronized
    private fun ensureLibVlc(ctx: Context): Long {
        val existing = libVlc ?: runCatching {
            // Initialises libVLC's Java side (JNI, Android audio). Koda's player uses its own
            // libVLC instance, created in Rust (src/vlc.rs) with the options that matter.
            LibVLC(ctx, arrayListOf("--no-video", "--quiet", "--no-osd"))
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
    fun downloadYouTubeAudio(videoId: String, preferOpus: Boolean, destPath: String): String =
        YouTubeExtractor.downloadAudioToFile(videoId, preferOpus, destPath)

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

    /// Koda's interface ended (the activity is gone): stop the playback service and its
    /// notification, whose buttons would otherwise point at nothing.
    @JvmStatic
    fun stopPlaybackService() {
        val ctx = appContext ?: return
        runCatching { ctx.stopService(android.content.Intent(ctx, KodaPlaybackService::class.java)) }
    }

    /// Opens Google's sign-in page for YouTube Music (see `GoogleLoginActivity`).
    @JvmStatic
    fun startGoogleSignIn() {
        val activity = activityRef?.get() ?: run { onGoogleSignIn(""); return }
        activity.runOnUiThread {
            activity.startActivity(android.content.Intent(activity, GoogleLoginActivity::class.java))
        }
    }

    /// The sign-in's session cookies, or "" when it was cancelled.
    @JvmStatic
    fun onGoogleSignIn(cookie: String) {
        runCatching { nativeOnGoogleSignIn(cookie) }
    }

    external fun nativeOnGoogleSignIn(cookie: String)

    /// Account sessions at rest (see `vault.rs`): AES-256-GCM with a key generated inside the
    /// Android Keystore, which never leaves it. In and out as base64; "" when anything fails.
    @JvmStatic
    fun vaultSeal(plainB64: String): String = runCatching {
        val cipher = javax.crypto.Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(javax.crypto.Cipher.ENCRYPT_MODE, vaultKey())
        val sealed = cipher.iv + cipher.doFinal(android.util.Base64.decode(plainB64, android.util.Base64.NO_WRAP))
        android.util.Base64.encodeToString(sealed, android.util.Base64.NO_WRAP)
    }.getOrDefault("")

    @JvmStatic
    fun vaultOpen(sealedB64: String): String = runCatching {
        val sealed = android.util.Base64.decode(sealedB64, android.util.Base64.NO_WRAP)
        val cipher = javax.crypto.Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(
            javax.crypto.Cipher.DECRYPT_MODE,
            vaultKey(),
            javax.crypto.spec.GCMParameterSpec(128, sealed, 0, 12),
        )
        val plain = cipher.doFinal(sealed, 12, sealed.size - 12)
        android.util.Base64.encodeToString(plain, android.util.Base64.NO_WRAP)
    }.getOrDefault("")

    private fun vaultKey(): javax.crypto.SecretKey {
        val alias = "koda_vault_v1"
        val store = java.security.KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(alias, null) as? javax.crypto.SecretKey)?.let { return it }
        val generator = javax.crypto.KeyGenerator.getInstance(
            android.security.keystore.KeyProperties.KEY_ALGORITHM_AES,
            "AndroidKeyStore",
        )
        generator.init(
            android.security.keystore.KeyGenParameterSpec.Builder(
                alias,
                android.security.keystore.KeyProperties.PURPOSE_ENCRYPT or
                    android.security.keystore.KeyProperties.PURPOSE_DECRYPT,
            )
                .setBlockModes(android.security.keystore.KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(android.security.keystore.KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build(),
        )
        return generator.generateKey()
    }

    /// The fast-scroll handle's band on the right edge (window px): Android's back gesture leaves
    /// it alone, like a native list's fast scroller. `bottom <= top` clears it.
    @JvmStatic
    fun setScrollHandleZone(top: Int, bottom: Int, width: Int) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.Q) return
        val act = activityRef?.get() ?: return
        act.runOnUiThread {
            val view = act.window.decorView
            view.systemGestureExclusionRects = if (bottom > top) {
                listOf(android.graphics.Rect(view.width - width, top, view.width, bottom))
            } else {
                emptyList()
            }
        }
    }

    @Volatile
    private var hosting: Boolean = false

    /** Another Koda may control this phone, so it has to stay awake and reachable. */
    @JvmStatic
    fun isHosting(): Boolean = hosting

    @JvmStatic
    fun setHosting(active: Boolean) {
        hosting = active
        val ctx = appContext ?: return
        KodaPlaybackService.updateHosting(ctx, active)
    }

    /** The phone's own music volume, 0 to 100. */
    @JvmStatic
    fun musicVolume(): Int {
        val audio = appContext?.getSystemService(Context.AUDIO_SERVICE) as? android.media.AudioManager ?: return 100
        val max = audio.getStreamMaxVolume(android.media.AudioManager.STREAM_MUSIC).coerceAtLeast(1)
        return Math.round(audio.getStreamVolume(android.media.AudioManager.STREAM_MUSIC) * 100f / max)
    }

    @JvmStatic
    fun setMusicVolume(percent: Int) {
        val audio = appContext?.getSystemService(Context.AUDIO_SERVICE) as? android.media.AudioManager ?: return
        val max = audio.getStreamMaxVolume(android.media.AudioManager.STREAM_MUSIC)
        // In "do not disturb" Android may refuse.
        runCatching {
            audio.setStreamVolume(android.media.AudioManager.STREAM_MUSIC, Math.round(percent.coerceIn(0, 100) * max / 100f), 0)
        }
    }

    /** The name the user gave the phone in Android's settings, or its model. */
    @JvmStatic
    fun deviceName(): String {
        val given = appContext?.let {
            runCatching { android.provider.Settings.Global.getString(it.contentResolver, android.provider.Settings.Global.DEVICE_NAME) }.getOrNull()
        }
        return given?.takeIf { it.isNotBlank() } ?: Build.MODEL.orEmpty()
    }

    @JvmStatic
    fun setRemoteVolumeState(active: Boolean, volumePct: Int) {
        remoteControlActive = active
        val ctx = appContext ?: return
        KodaPlaybackService.updateRemoteVolume(ctx, active, volumePct)
    }

    @JvmStatic
    fun hasAudioPermission(): Boolean {
        val ctx = appContext ?: return false
        val perm = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            Manifest.permission.READ_MEDIA_AUDIO
        } else {
            Manifest.permission.READ_EXTERNAL_STORAGE
        }
        return ContextCompat.checkSelfPermission(ctx, perm) == PackageManager.PERMISSION_GRANTED
    }

    private fun isExcludedAudioDir(path: String): Boolean {
        val lower = path.lowercase(Locale.ROOT)
        return lower.contains("/notifications") ||
            lower.contains("/ringtones") ||
            lower.contains("/alarms") ||
            lower.contains("whatsapp audio") ||
            lower.contains("whatsapp voice") ||
            lower.contains("/com.slack/")
    }

    @JvmStatic
    fun getMusicDirs(): String {
        val ctx = appContext ?: return ""
        val dirs = linkedSetOf<String>()

        listOfNotNull(
            Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC),
            Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS),
        ).forEach { folder ->
            if (folder.isDirectory && folder.canRead()) {
                dirs.add(folder.absolutePath)
            }
        }

        if (hasAudioPermission()) {
            runCatching {
                val uri = MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
                val projection = arrayOf(MediaStore.Audio.Media.DATA)
                ctx.contentResolver.query(uri, projection, "${MediaStore.Audio.Media.IS_MUSIC} != 0", null, null)
                    ?.use { cursor ->
                        val col = cursor.getColumnIndex(MediaStore.Audio.Media.DATA)
                        while (col >= 0 && cursor.moveToNext()) {
                            val path = cursor.getString(col) ?: continue
                            val parent = File(path).parentFile ?: continue
                            val abs = parent.absolutePath
                            if (parent.isDirectory && parent.canRead() && !isExcludedAudioDir(abs)) {
                                // Skip subfolders already covered by a parent root (e.g. Music/Telegram).
                                if (dirs.none { root -> abs == root || abs.startsWith("$root/") }) {
                                    dirs.add(abs)
                                }
                            }
                        }
                    }
            }
        }

        return dirs.joinToString("\n")
    }

    @JvmStatic
    fun requestAudioPermission() = requestPermissions(true, true)

    /** Android can keep Koda silent whatever its own settings say. */
    @JvmStatic
    fun noticesAllowed(): Boolean =
        appContext?.let { androidx.core.app.NotificationManagerCompat.from(it).areNotificationsEnabled() } ?: true

    /** The phone's own page for Koda's notices: it works even after the question was refused for good. */
    @JvmStatic
    fun openNoticeSettings() {
        val activity = activityRef?.get() ?: return
        activity.runOnUiThread {
            runCatching {
                activity.startActivity(
                    Intent(android.provider.Settings.ACTION_APP_NOTIFICATION_SETTINGS)
                        .putExtra(android.provider.Settings.EXTRA_APP_PACKAGE, activity.packageName)
                )
            }
        }
    }

    /** The text size chosen in the phone's settings (1 is normal). */
    @JvmStatic
    fun textScale(): Float = (activityRef?.get() ?: appContext)?.resources?.configuration?.fontScale ?: 1f

    @JvmStatic
    fun requestPermissions(music: Boolean, notices: Boolean) {
        val activity = activityRef?.get() ?: return
        activity.runOnUiThread {
            activity.requestMediaAndNotificationPermissions(music, notices)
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

    /** The system's own picture chooser: Koda only gets the picture chosen, with no permission. */
    @JvmStatic
    fun pickPicture(): Boolean {
        val activity = activityRef?.get() ?: return false
        activity.runOnUiThread { activity.pickPicture() }
        return true
    }

    /** With Koda on screen its own bell is enough. */
    fun inView() = activityRef?.get()?.onScreen == true

    @JvmStatic
    fun postNotice(json: String) {
        val ctx = appContext ?: return
        if (inView()) return
        runCatching {
            val notice = org.json.JSONObject(json)
            Notices.show(ctx, notice.getString("id"), notice.getString("kind"), notice.getString("title"), notice.getString("text"), notice.getString("place"))
        }
    }

    @JvmStatic
    fun noticeSettings(json: String) {
        val ctx = appContext ?: return
        runCatching { Notices.settings(ctx, org.json.JSONObject(json)) }
    }

    @JvmStatic
    fun askPhone(key: String) {
        Push.ask(appContext ?: return, key)
    }

    fun safeOnPhone(address: String) {
        if (nativeLoaded) runCatching { nativeOnPhone(address) }
    }

    /** The notices to show, as JSON; "?" if it could not look. Blocks a few seconds. */
    fun safeWoken(ctx: Context): String {
        ensureNativeLoaded()
        return runCatching { nativeWoken(ctx.filesDir.absolutePath, ctx.cacheDir.absolutePath) }.getOrDefault("?")
    }

    @JvmStatic
    external fun nativeOnPhone(address: String)

    @JvmStatic
    external fun nativeWoken(files: String, cache: String): String

    /** Koda's QR reader, for invitations. */
    @JvmStatic
    fun scanQr(): Boolean {
        val activity = activityRef?.get() ?: return false
        activity.runOnUiThread { activity.scanQr() }
        return true
    }

    fun safeOnPicture(path: String) {
        ensureNativeLoaded()
        runCatching { nativeOnPicture(path) }
    }

    /** The system's own "share with" sheet: WhatsApp, Telegram, mail… */
    @JvmStatic
    fun shareText(text: String): Boolean {
        val ctx = appContext ?: return false
        return runCatching {
            val send = android.content.Intent(android.content.Intent.ACTION_SEND)
                .setType("text/plain")
                .putExtra(android.content.Intent.EXTRA_TEXT, text)
            ctx.startActivity(android.content.Intent.createChooser(send, null).addFlags(android.content.Intent.FLAG_ACTIVITY_NEW_TASK))
            true
        }.getOrDefault(false)
    }

    /** The same sheet with a picture. The app the user picks may read only that file. */
    @JvmStatic
    fun sharePicture(path: String, text: String): Boolean {
        val ctx = appContext ?: return false
        return runCatching {
            val uri = FileProvider.getUriForFile(ctx, "${ctx.packageName}.fileprovider", File(path))
            val send = Intent(Intent.ACTION_SEND)
                .setType("image/png")
                .putExtra(Intent.EXTRA_STREAM, uri)
                .putExtra(Intent.EXTRA_TEXT, text)
                .addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
            send.clipData = android.content.ClipData.newRawUri(null, uri)
            ctx.startActivity(Intent.createChooser(send, null).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_GRANT_READ_URI_PERMISSION))
            true
        }.getOrDefault(false)
    }

    /** Copies a PNG into the gallery (Pictures/Koda). Returns "OK" or what went wrong. */
    @JvmStatic
    fun savePicture(stagedPath: String, displayName: String): String {
        val ctx = appContext ?: return "Contexto Android no disponible"
        val source = File(stagedPath)
        return runCatching {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                val resolver = ctx.contentResolver
                val values = ContentValues().apply {
                    put(MediaStore.Images.Media.DISPLAY_NAME, displayName)
                    put(MediaStore.Images.Media.MIME_TYPE, "image/png")
                    put(MediaStore.Images.Media.RELATIVE_PATH, "${Environment.DIRECTORY_PICTURES}/Koda/")
                }
                val uri = resolver.insert(MediaStore.Images.Media.EXTERNAL_CONTENT_URI, values)
                    ?: return "El sistema no permitió crear la imagen"
                try {
                    resolver.openOutputStream(uri)!!.use { out -> source.inputStream().use { it.copyTo(out) } }
                } catch (t: Throwable) {
                    runCatching { resolver.delete(uri, null, null) }
                    throw t
                }
            } else {
                val dir = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_PICTURES), "Koda")
                dir.mkdirs()
                val target = File(dir, displayName)
                source.copyTo(target, overwrite = true)
                MediaScannerConnection.scanFile(ctx, arrayOf(target.absolutePath), arrayOf("image/png"), null)
            }
            "OK"
        }.getOrElse { e -> e.message ?: "No se pudo guardar la imagen" }
    }

    @JvmStatic
    fun saveToMusicLibrary(stagedPath: String, displayName: String, mimeType: String): String {
        val ctx = appContext ?: return "ERR:Contexto Android no disponible"
        val source = File(stagedPath)
        if (!source.isFile) {
            return "ERR:Archivo temporal no encontrado"
        }

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            val resolver = ctx.contentResolver
            val collection = MediaStore.Audio.Media.EXTERNAL_CONTENT_URI
            val relativePath = "${Environment.DIRECTORY_MUSIC}/Koda/"

            // Reuse existing completed file if already present in Music/Koda, or clear stale pending row.
            runCatching {
                resolver.query(
                    collection,
                    arrayOf(MediaStore.Audio.Media._ID, MediaStore.Audio.Media.DATA, MediaStore.Audio.Media.IS_PENDING),
                    "${MediaStore.Audio.Media.DISPLAY_NAME} = ? AND ${MediaStore.Audio.Media.RELATIVE_PATH} LIKE ?",
                    arrayOf(displayName, "${Environment.DIRECTORY_MUSIC}/Koda%"),
                    null,
                )?.use { cursor ->
                    while (cursor.moveToNext()) {
                        val rowId = cursor.getLong(0)
                        val existing = cursor.getString(1)
                        val pending = cursor.getInt(2)
                        if (pending == 0 && !existing.isNullOrBlank() && File(existing).isFile) {
                            return "OK:$existing"
                        }
                        if (pending != 0) {
                            val staleUri = Uri.withAppendedPath(collection, rowId.toString())
                            runCatching { resolver.delete(staleUri, null, null) }
                        }
                    }
                }
            }

            val values = ContentValues().apply {
                put(MediaStore.Audio.Media.DISPLAY_NAME, displayName)
                put(MediaStore.Audio.Media.MIME_TYPE, mimeType)
                put(MediaStore.Audio.Media.RELATIVE_PATH, relativePath)
                put(MediaStore.Audio.Media.IS_MUSIC, 1)
                put(MediaStore.Audio.Media.IS_PENDING, 1)
            }

            val uri = runCatching { resolver.insert(collection, values) }.getOrElse { e ->
                return "ERR:MediaStore insert falló: ${e.message ?: e.javaClass.simpleName}"
            } ?: return "ERR:MediaStore no permitió crear el archivo"

            return try {
                resolver.openOutputStream(uri)?.use { out ->
                    source.inputStream().use { input -> input.copyTo(out) }
                } ?: throw IllegalStateException("No se pudo abrir flujo de escritura")

                val done = ContentValues().apply { put(MediaStore.Audio.Media.IS_PENDING, 0) }
                resolver.update(uri, done, null, null)

                var realPath: String? = null
                runCatching {
                    resolver.query(uri, arrayOf(MediaStore.Audio.Media.DATA), null, null, null)?.use { c ->
                        if (c.moveToFirst()) {
                            realPath = c.getString(0)
                        }
                    }
                }
                val fallback = File(
                    File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC), "Koda"),
                    displayName,
                ).absolutePath
                "OK:${realPath?.takeIf { it.isNotBlank() } ?: fallback}"
            } catch (t: Throwable) {
                runCatching { resolver.delete(uri, null, null) }
                "ERR:${t.message ?: "Error guardando en Música/Koda"}"
            }
        }

        return runCatching {
            val dir = File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC), "Koda")
            dir.mkdirs()
            val target = File(dir, displayName)
            if (!target.exists()) {
                source.copyTo(target, overwrite = false)
            }
            MediaScannerConnection.scanFile(ctx, arrayOf(target.absolutePath), arrayOf(mimeType), null)
            "OK:${target.absolutePath}"
        }.getOrElse { e ->
            "ERR:${e.message ?: "No se pudo guardar en Música/Koda"}"
        }
    }

    @JvmStatic
    fun visualizerStart(): String {
        val ctx = appContext ?: return "ERR:Contexto Android no disponible"
        val result = KodaVisualizer.start(ctx)
        if (result == "PERMISSION") {
            activityRef?.get()?.let { activity -> activity.runOnUiThread { activity.requestRecordAudio() } }
        }
        return result
    }

    @JvmStatic
    fun visualizerStop() = KodaVisualizer.stop()

    @JvmStatic
    fun visualizerWaveform(): ByteArray? = KodaVisualizer.waveform()

    /** "OK", "PERMISSION" (and it asks for it) or why the microphone can't be used. */
    @JvmStatic
    fun micStart(): String {
        val ctx = appContext ?: return "Contexto Android no disponible"
        val result = KodaMic.start(ctx)
        if (result == "PERMISSION") {
            activityRef?.get()?.let { activity -> activity.runOnUiThread { activity.requestRecordAudio() } }
        }
        return result
    }

    @JvmStatic
    fun micRead(): ByteArray? = KodaMic.read()

    @JvmStatic
    fun micStop() = KodaMic.stop()

    fun safeOnVisualizerPermission() {
        ensureNativeLoaded()
        runCatching { nativeOnVisualizerPermission() }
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
        insetTop = top
        insetBottom = bottom
        insetLeft = left
        insetRight = right
        ensureNativeLoaded()
        runCatching { nativeSetInsets(top, bottom, left, right) }
    }

    fun safeMediaAction(code: Int) {
        ensureNativeLoaded()
        runCatching { nativeMediaAction(code) }
    }

    fun safeMediaSeek(positionMs: Long) {
        ensureNativeLoaded()
        runCatching { nativeMediaSeek(positionMs) }
    }

    fun safeOpenLink(link: String) {
        ensureNativeLoaded()
        runCatching { nativeOpenLink(link) }
    }

    fun safeOnBackPressed(): Boolean {
        ensureNativeLoaded()
        return runCatching { nativeOnBackPressed() }.getOrDefault(false)
    }

    fun safeOnLibraryPermissionGranted() {
        ensureNativeLoaded()
        runCatching { nativeOnLibraryPermissionGranted() }
    }

    fun safeOnRemoteVolumeStep(deltaPct: Int) {
        ensureNativeLoaded()
        runCatching { nativeOnRemoteVolumeStep(deltaPct) }
    }

    fun safeOnRemoteVolumeSet(volumePct: Int) {
        ensureNativeLoaded()
        runCatching { nativeOnRemoteVolumeSet(volumePct) }
    }

    fun safeOnTrimMemory(level: Int) {
        ensureNativeLoaded()
        runCatching { nativeOnTrimMemory(level) }
    }

    fun safeOnResume() {
        ensureNativeLoaded()
        runCatching { nativeOnResume() }
    }

    @JvmStatic
    external fun nativeSetInsets(top: Float, bottom: Float, left: Float, right: Float)

    @JvmStatic
    external fun nativeMediaAction(code: Int)

    @JvmStatic
    external fun nativeMediaSeek(positionMs: Long)

    @JvmStatic
    external fun nativeOpenLink(link: String)

    @JvmStatic
    external fun nativeOnPicture(path: String)

    @JvmStatic
    external fun nativeOnBackPressed(): Boolean

    @JvmStatic
    external fun nativeOnLibraryPermissionGranted()

    @JvmStatic
    external fun nativeOnVisualizerPermission()

    @JvmStatic
    external fun nativeOnRemoteVolumeStep(deltaPct: Int)

    @JvmStatic
    external fun nativeOnRemoteVolumeSet(volumePct: Int)

    @JvmStatic
    external fun nativeOnTrimMemory(level: Int)

    @JvmStatic
    external fun nativeOnResume()
}
