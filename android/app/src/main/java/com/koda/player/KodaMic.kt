package com.koda.player

import android.Manifest
import android.annotation.SuppressLint
import android.content.Context
import android.content.pm.PackageManager
import android.media.AudioFormat
import android.media.AudioRecord
import android.media.MediaRecorder
import androidx.core.content.ContextCompat

/**
 * The microphone for «¿Qué está sonando?»: 16 kHz mono, only while its card is listening. The sound
 * stays in memory and is never written down.
 */
object KodaMic {
    private const val RATE = 16000
    private var recorder: AudioRecord? = null
    private val chunk = ByteArray(RATE * 2)

    @SuppressLint("MissingPermission")
    @Synchronized
    fun start(ctx: Context): String {
        if (ContextCompat.checkSelfPermission(ctx, Manifest.permission.RECORD_AUDIO) != PackageManager.PERMISSION_GRANTED) {
            return "PERMISSION"
        }
        stop()
        return runCatching {
            val least = AudioRecord.getMinBufferSize(RATE, AudioFormat.CHANNEL_IN_MONO, AudioFormat.ENCODING_PCM_16BIT)
            val mic = AudioRecord(
                MediaRecorder.AudioSource.MIC, RATE, AudioFormat.CHANNEL_IN_MONO,
                AudioFormat.ENCODING_PCM_16BIT, maxOf(least, RATE * 4),
            )
            if (mic.state != AudioRecord.STATE_INITIALIZED) {
                mic.release()
                return "El micrófono está ocupado."
            }
            mic.startRecording()
            recorder = mic
            "OK"
        }.getOrDefault("No puedo usar el micrófono.")
    }

    @Synchronized
    fun read(): ByteArray? {
        val got = recorder?.read(chunk, 0, chunk.size, AudioRecord.READ_NON_BLOCKING) ?: return null
        return if (got > 0) chunk.copyOf(got) else null
    }

    @Synchronized
    fun stop() {
        recorder?.let { runCatching { it.stop() }; it.release() }
        recorder = null
    }
}
