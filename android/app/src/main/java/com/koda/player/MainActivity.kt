package com.koda.player

import android.Manifest
import android.app.NativeActivity
import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import com.google.zxing.client.android.Intents
import com.google.zxing.integration.android.IntentIntegrator
import android.os.Bundle
import android.view.KeyEvent
import android.view.WindowManager
import android.window.OnBackInvokedCallback
import android.window.OnBackInvokedDispatcher
import androidx.core.app.ActivityCompat
import androidx.core.content.ContextCompat
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat
import androidx.core.view.WindowInsetsControllerCompat

class MainActivity : NativeActivity() {
    companion object {
        const val REQ_MEDIA_PERMISSIONS = 1001
        const val REQ_RECORD_AUDIO = 1002
        const val REQ_PICTURE = 1003
    }

    private var backCallback: OnBackInvokedCallback? = null
    private var hadAudioPermission: Boolean = false

    @Volatile
    var onScreen = false
        private set

    override fun onCreate(savedInstanceState: Bundle?) {
        KodaBridge.attachActivity(this)
        hadAudioPermission = KodaBridge.hasAudioPermission()
        super.onCreate(savedInstanceState)
        // NativeActivity asks for STATE_UNSPECIFIED, whatever the manifest says: coming back from a
        // permission dialog, Android then opened the keyboard over the page.
        window.setSoftInputMode(
            WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN or
                WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE
        )

        WindowCompat.setDecorFitsSystemWindows(window, false)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            window.attributes = window.attributes.apply {
                layoutInDisplayCutoutMode = WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES
            }
        }
        WindowInsetsControllerCompat(window, window.decorView).apply {
            isAppearanceLightStatusBars = false
            isAppearanceLightNavigationBars = false
        }

        ViewCompat.setOnApplyWindowInsetsListener(window.decorView) { _, insets ->
            val bars = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or
                    WindowInsetsCompat.Type.displayCutout() or
                    WindowInsetsCompat.Type.ime()
            )
            val density = resources.displayMetrics.density.coerceAtLeast(1f)
            KodaBridge.safeSetInsets(
                bars.top / density,
                bars.bottom / density,
                bars.left / density,
                bars.right / density,
            )
            insets
        }

        if (savedInstanceState == null) openLink(intent)

        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val cb = OnBackInvokedCallback { handleBackPress() }
            backCallback = cb
            onBackInvokedDispatcher.registerOnBackInvokedCallback(
                OnBackInvokedDispatcher.PRIORITY_DEFAULT,
                cb,
            )
        }
    }

    /** An invitation («koda://jam#…») opened from the web page or a QR code. Koda asks before going in. */
    private fun openLink(from: Intent?) {
        from?.getStringExtra(Notices.EXTRA)?.let { id ->
            from.removeExtra(Notices.EXTRA)
            if (from.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY == 0) KodaBridge.safeOpenLink("notice:$id")
            return
        }
        val link = from?.data ?: return
        val old = from.flags and Intent.FLAG_ACTIVITY_LAUNCHED_FROM_HISTORY != 0
        from.data = null
        val invitation = link.scheme == "koda" || link.host == "koda-player.pages.dev"
        if (!old && invitation) KodaBridge.safeOpenLink(link.toString())
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        openLink(intent)
    }

    override fun onResume() {
        super.onResume()
        onScreen = true
        KodaBridge.attachActivity(this)
        ViewCompat.requestApplyInsets(window.decorView)
        KodaBridge.safeOnResume()
        Notices.forget(this, Push.UNKNOWN)
        val nowHasPerm = KodaBridge.hasAudioPermission()
        if (nowHasPerm && !hadAudioPermission) {
            hadAudioPermission = true
            KodaBridge.safeOnLibraryPermissionGranted()
        }
    }

    override fun onStop() {
        super.onStop()
        onScreen = false
        // Release decoded UI cover textures & sleep spectrum/shaders when Koda goes to background.
        KodaBridge.safeOnTrimMemory(20)
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)
        KodaBridge.safeOnTrimMemory(level)
    }

    override fun onDestroy() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            backCallback?.let { onBackInvokedDispatcher.unregisterOnBackInvokedCallback(it) }
        }
        super.onDestroy()
    }

    @Suppress("DEPRECATION", "OVERRIDE_DEPRECATION")
    override fun onBackPressed() {
        handleBackPress()
    }

    override fun dispatchKeyEvent(event: KeyEvent): Boolean {
        if (event.keyCode == KeyEvent.KEYCODE_VOLUME_UP || event.keyCode == KeyEvent.KEYCODE_VOLUME_DOWN) {
            if (KodaBridge.isRemoteControlActive()) {
                if (event.action == KeyEvent.ACTION_DOWN) {
                    val step = if (event.keyCode == KeyEvent.KEYCODE_VOLUME_UP) 5 else -5
                    KodaBridge.safeOnRemoteVolumeStep(step)
                }
                return true
            }
            // The native activity takes every key, so Android would never see these: move the
            // music volume here, with the system's own volume panel.
            if (event.action == KeyEvent.ACTION_DOWN) {
                val audio = getSystemService(AUDIO_SERVICE) as android.media.AudioManager
                val direction = if (event.keyCode == KeyEvent.KEYCODE_VOLUME_UP) {
                    android.media.AudioManager.ADJUST_RAISE
                } else {
                    android.media.AudioManager.ADJUST_LOWER
                }
                audio.adjustStreamVolume(android.media.AudioManager.STREAM_MUSIC, direction, android.media.AudioManager.FLAG_SHOW_UI)
            }
            return true
        }
        if (event.keyCode == KeyEvent.KEYCODE_BACK && event.action == KeyEvent.ACTION_UP) {
            handleBackPress()
            return true
        }
        return super.dispatchKeyEvent(event)
    }

    private fun handleBackPress() {
        val handled = KodaBridge.safeOnBackPressed()
        if (!handled) {
            moveTaskToBack(true)
        }
    }

    fun requestMediaAndNotificationPermissions(music: Boolean, notices: Boolean) {
        val missing = mutableListOf<String>()
        val audioPerm = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            Manifest.permission.READ_MEDIA_AUDIO
        } else {
            Manifest.permission.READ_EXTERNAL_STORAGE
        }
        if (music && ContextCompat.checkSelfPermission(this, audioPerm) != PackageManager.PERMISSION_GRANTED) {
            missing += audioPerm
        }
        if (notices && Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            if (ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                missing += Manifest.permission.POST_NOTIFICATIONS
            }
        }
        if (missing.isNotEmpty()) {
            ActivityCompat.requestPermissions(this, missing.toTypedArray(), REQ_MEDIA_PERMISSIONS)
        } else if (music) {
            KodaBridge.safeOnLibraryPermissionGranted()
        }
    }

    fun pickPicture() {
        val pick = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            Intent(android.provider.MediaStore.ACTION_PICK_IMAGES).setType("image/*")
        } else {
            Intent(Intent.ACTION_GET_CONTENT).setType("image/*").addCategory(Intent.CATEGORY_OPENABLE)
        }
        @Suppress("DEPRECATION")
        runCatching { startActivityForResult(pick, REQ_PICTURE) }.onFailure { KodaBridge.safeOnPicture("") }
    }

    fun scanQr() {
        runCatching {
            IntentIntegrator(this)
                .setCaptureActivity(ScanActivity::class.java)
                .setDesiredBarcodeFormats(IntentIntegrator.QR_CODE)
                .addExtra(Intents.Scan.SHOW_MISSING_CAMERA_PERMISSION_DIALOG, true)
                .addExtra(Intents.Scan.MISSING_CAMERA_PERMISSION_DIALOG_MESSAGE, "Koda necesita la cámara para leer el código. Puedes permitirla en los ajustes del teléfono, o pegar la invitación.")
                .setBeepEnabled(false)
                .initiateScan()
        }
    }

    @Deprecated("NativeActivity has no newer way")
    override fun onActivityResult(requestCode: Int, resultCode: Int, data: Intent?) {
        @Suppress("DEPRECATION")
        super.onActivityResult(requestCode, resultCode, data)
        if (requestCode == IntentIntegrator.REQUEST_CODE) {
            IntentIntegrator.parseActivityResult(requestCode, resultCode, data)?.contents?.let { KodaBridge.safeOpenLink("scan:$it") }
            return
        }
        val uri = data?.data
        if (requestCode != REQ_PICTURE || resultCode != RESULT_OK || uri == null) return
        Thread { KodaBridge.safeOnPicture(runCatching { copyPicture(uri) }.getOrDefault("")) }.start()
    }

    /** Upright and at most ~1024 px, whatever its format (HEIC too): the rest of the work is Koda's. */
    private fun copyPicture(uri: android.net.Uri): String {
        val file = java.io.File(cacheDir, "picked-picture")
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
            val source = android.graphics.ImageDecoder.createSource(contentResolver, uri)
            val picture = android.graphics.ImageDecoder.decodeBitmap(source) { decoder, info, _ ->
                decoder.allocator = android.graphics.ImageDecoder.ALLOCATOR_SOFTWARE
                val shrink = minOf(info.size.width, info.size.height) / 1024
                if (shrink > 1) decoder.setTargetSampleSize(shrink)
            }
            file.outputStream().use { picture.compress(android.graphics.Bitmap.CompressFormat.PNG, 100, it) }
        } else {
            contentResolver.openInputStream(uri)!!.use { from -> file.outputStream().use { from.copyTo(it) } }
        }
        return file.path
    }

    /** Asked only when a visualizer opens: Android needs it for any `Visualizer`. */
    fun requestRecordAudio() {
        if (ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            ActivityCompat.requestPermissions(this, arrayOf(Manifest.permission.RECORD_AUDIO), REQ_RECORD_AUDIO)
        }
    }

    override fun onRequestPermissionsResult(
        requestCode: Int,
        permissions: Array<out String>,
        grantResults: IntArray,
    ) {
        super.onRequestPermissionsResult(requestCode, permissions, grantResults)
        if (requestCode == REQ_RECORD_AUDIO &&
            ContextCompat.checkSelfPermission(this, Manifest.permission.RECORD_AUDIO) == PackageManager.PERMISSION_GRANTED
        ) {
            KodaBridge.safeOnVisualizerPermission()
        }
        if (requestCode == REQ_MEDIA_PERMISSIONS) {
            val audioPerm = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
                Manifest.permission.READ_MEDIA_AUDIO
            } else {
                Manifest.permission.READ_EXTERNAL_STORAGE
            }
            if (ContextCompat.checkSelfPermission(this, audioPerm) == PackageManager.PERMISSION_GRANTED) {
                KodaBridge.safeOnLibraryPermissionGranted()
            }
        }
    }
}
