package com.koda.player

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.media.AudioManager
import android.media.audiofx.AudioEffect
import android.media.audiofx.Visualizer
import androidx.core.content.ContextCompat

/**
 * The visualizer's ear on Android. VLC plays into an audio session of Koda's own
 * (`--audiotrack-session-id`, see [KodaBridge.ensureLibVlc]) and Android's [Visualizer] reads
 * that session's waveform: only Koda's sound, never the microphone or other apps. Android still
 * requires the RECORD_AUDIO permission for any Visualizer.
 */
object KodaVisualizer {
    /** Koda's audio session (0 until LibVLC is created). */
    @Volatile
    var sessionId: Int = 0
        private set

    private var visualizer: Visualizer? = null
    private var buffer = ByteArray(1024)

    fun newSession(ctx: Context): Int {
        if (sessionId == 0) {
            val am = ctx.getSystemService(Context.AUDIO_SERVICE) as AudioManager
            sessionId = runCatching { am.generateAudioSessionId() }.getOrDefault(0).coerceAtLeast(0)
            if (sessionId > 0) announce(ctx, sessionId)
        }
        return sessionId
    }

    /**
     * Tells Android this session plays music, as every music player does: the phone's own sound
     * effects (Dolby / MiSound / the system equalizer) then apply to Koda too.
     */
    private fun announce(ctx: Context, session: Int) {
        runCatching {
            ctx.sendBroadcast(
                Intent(AudioEffect.ACTION_OPEN_AUDIO_EFFECT_CONTROL_SESSION).apply {
                    putExtra(AudioEffect.EXTRA_AUDIO_SESSION, session)
                    putExtra(AudioEffect.EXTRA_PACKAGE_NAME, ctx.packageName)
                    putExtra(AudioEffect.EXTRA_CONTENT_TYPE, AudioEffect.CONTENT_TYPE_MUSIC)
                }
            )
        }
    }

    /** "OK:<sample rate Hz>,<capture size>", "PERMISSION" or "ERR:<why>". */
    @Synchronized
    fun start(ctx: Context): String {
        if (ContextCompat.checkSelfPermission(ctx, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            return "PERMISSION"
        }
        if (sessionId == 0) return "ERR:Koda no tiene sesión de audio propia"
        visualizer?.let { return "OK:${it.samplingRate / 1000},${it.captureSize}" }
        return runCatching {
            val v = Visualizer(sessionId)
            v.enabled = false
            val range = Visualizer.getCaptureSizeRange()
            v.captureSize = 1024.coerceIn(range[0], range[1])
            v.scalingMode = Visualizer.SCALING_MODE_AS_PLAYED
            v.enabled = true
            buffer = ByteArray(v.captureSize)
            visualizer = v
            "OK:${v.samplingRate / 1000},${v.captureSize}"
        }.getOrElse { "ERR:${it.message ?: "No se pudo abrir el visualizador"}" }
    }

    @Synchronized
    fun stop() {
        visualizer?.let { v ->
            runCatching { v.enabled = false }
            runCatching { v.release() }
        }
        visualizer = null
    }

    /** The newest [Visualizer.getWaveForm] capture (8-bit unsigned PCM), or null. */
    @Synchronized
    fun waveform(): ByteArray? {
        val v = visualizer ?: return null
        return if (runCatching { v.getWaveForm(buffer) }.getOrDefault(Visualizer.ERROR) == Visualizer.SUCCESS) buffer else null
    }
}
