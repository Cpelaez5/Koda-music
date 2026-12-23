package com.koda.player

import android.net.Uri
import okhttp3.MediaType.Companion.toMediaTypeOrNull
import okhttp3.OkHttpClient
import okhttp3.RequestBody.Companion.toRequestBody
import org.schabi.newpipe.extractor.MediaFormat
import org.schabi.newpipe.extractor.NewPipe
import org.schabi.newpipe.extractor.ServiceList
import org.schabi.newpipe.extractor.downloader.Downloader
import org.schabi.newpipe.extractor.downloader.Request
import org.schabi.newpipe.extractor.downloader.Response
import org.schabi.newpipe.extractor.exceptions.ReCaptchaException
import org.schabi.newpipe.extractor.stream.AudioStream
import org.schabi.newpipe.extractor.stream.StreamInfo
import java.io.File
import java.io.FileOutputStream
import java.util.concurrent.TimeUnit

object YouTubeExtractor {
    private const val WEB_USER_AGENT =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0"
    private const val ANDROID_VR_USER_AGENT =
        "com.google.android.apps.youtube.vr.oculus/1.60.19 (Linux; U; Android 12L; eureka-user Build/SQ3A.220605.009.A1) gzip"
    private const val IOS_USER_AGENT =
        "com.google.ios.youtube/20.10.4 (iPhone16,2; U; CPU iOS 18_3_2 like Mac OS X;)"
    private const val ANDROID_USER_AGENT =
        "com.google.android.youtube/20.10.38 (Linux; U; Android 14) gzip"

    private const val CHUNK_SIZE = 9L * 1024L * 1024L // 9 MiB unthrottled Range chunks

    @Volatile
    private var initialized = false

    private val client = OkHttpClient.Builder()
        .connectTimeout(20, TimeUnit.SECONDS)
        .readTimeout(45, TimeUnit.SECONDS)
        .followRedirects(true)
        .build()

    @Synchronized
    private fun ensureInit() {
        if (initialized) return
        NewPipe.init(object : Downloader() {
            override fun execute(request: Request): Response {
                val builder = okhttp3.Request.Builder().url(request.url())
                var hasUserAgent = false
                var contentType: String? = null

                request.headers().forEach { (key, values) ->
                    if (key.equals("User-Agent", ignoreCase = true)) {
                        hasUserAgent = true
                    }
                    if (key.equals("Content-Type", ignoreCase = true) && values.isNotEmpty()) {
                        contentType = values.first()
                    }
                    builder.removeHeader(key)
                    values.forEach { value -> builder.addHeader(key, value) }
                }
                if (!hasUserAgent) {
                    builder.header("User-Agent", WEB_USER_AGENT)
                }

                val bodyBytes = request.dataToSend()
                val method = request.httpMethod()
                val mediaType = contentType?.toMediaTypeOrNull()
                val reqBody = when {
                    bodyBytes != null -> bodyBytes.toRequestBody(mediaType)
                    method.equals("POST", ignoreCase = true) || method.equals("PUT", ignoreCase = true) ->
                        ByteArray(0).toRequestBody(mediaType)
                    else -> null
                }
                builder.method(method, reqBody)

                client.newCall(builder.build()).execute().use { resp ->
                    if (resp.code == 429) {
                        throw ReCaptchaException("Demasiadas solicitudes a YouTube", request.url())
                    }
                    val body = resp.body?.string().orEmpty()
                    val latestUrl = resp.request.url.toString()
                    return Response(resp.code, resp.message, resp.headers.toMultimap(), body, latestUrl)
                }
            }
        })
        initialized = true
    }

    private fun userAgentForStreamUrl(streamUrl: String): String {
        val c = runCatching { Uri.parse(streamUrl).getQueryParameter("c")?.uppercase() }.getOrNull().orEmpty()
        return when {
            c.contains("IOS") -> IOS_USER_AGENT
            c.contains("ANDROID_VR") -> ANDROID_VR_USER_AGENT
            c.startsWith("ANDROID") -> ANDROID_USER_AGENT
            else -> WEB_USER_AGENT
        }
    }

    private fun isM4a(stream: AudioStream): Boolean =
        stream.format == MediaFormat.M4A || stream.codec?.contains("mp4a", ignoreCase = true) == true

    private fun isOpus(stream: AudioStream): Boolean =
        stream.format == MediaFormat.WEBMA_OPUS ||
            stream.format == MediaFormat.WEBMA ||
            stream.codec?.contains("opus", ignoreCase = true) == true

    private fun orderedStreams(info: StreamInfo, preferOpus: Boolean): List<AudioStream> {
        val valid = info.audioStreams.filter { !it.content.isNullOrBlank() && it.isUrl }
        val (primary, secondary) = if (preferOpus) {
            valid.partition { isOpus(it) }
        } else {
            valid.partition { isM4a(it) }
        }
        return primary.sortedByDescending { it.averageBitrate } +
            secondary.sortedByDescending { it.averageBitrate }
    }

    private fun friendlyError(e: Throwable): String {
        val msg = e.message.orEmpty()
        return when {
            msg.contains("reloaded", ignoreCase = true) -> "YouTube rechazó la solicitud; intenta de nuevo"
            msg.contains("Sign in", ignoreCase = true) || msg.contains("bot", ignoreCase = true) ->
                "YouTube limitó temporalmente esta conexión"
            msg.isNotBlank() -> msg
            else -> "No se pudo obtener el audio de YouTube"
        }
    }

    fun resolveAudioUrl(videoId: String, preferOpus: Boolean): String {
        return runCatching {
            ensureInit()
            val url = "https://www.youtube.com/watch?v=$videoId"
            val info = StreamInfo.getInfo(ServiceList.YouTube, url)
            val candidates = orderedStreams(info, preferOpus)
            if (candidates.isEmpty()) {
                return "ERR:No se encontró audio disponible para esta canción"
            }
            // Every stream, best first: YouTube sometimes refuses one and serves the next.
            "OK:" + candidates.joinToString("\n") { "${userAgentForStreamUrl(it.content)}\t${it.content}" }
        }.getOrElse { e ->
            "ERR:${friendlyError(e)}"
        }
    }

    fun downloadAudioToFile(videoId: String, preferOpus: Boolean, destPath: String): String {
        return runCatching {
            ensureInit()
            val url = "https://www.youtube.com/watch?v=$videoId"
            val info = StreamInfo.getInfo(ServiceList.YouTube, url)
            val candidates = orderedStreams(info, preferOpus)
            if (candidates.isEmpty()) {
                return "ERR:No se encontró audio disponible para descargar"
            }

            val destFile = File(destPath)
            destFile.parentFile?.mkdirs()
            val tempFile = File(destFile.parentFile, "${destFile.name}.part")
            var lastErr = "Error descargando el flujo de audio"

            for (stream in candidates) {
                val streamUrl = stream.content
                val ua = userAgentForStreamUrl(streamUrl)
                val ext = if (isM4a(stream)) "m4a" else "webm"
                runCatching {
                    downloadStreamChunked(streamUrl, ua, tempFile)
                    if (tempFile.isFile && tempFile.length() > 1024L) {
                        val finalFile = File(destFile.parentFile, "${destFile.nameWithoutExtension}.$ext")
                        if (finalFile.exists()) finalFile.delete()
                        if (!tempFile.renameTo(finalFile)) {
                            tempFile.copyTo(finalFile, overwrite = true)
                            tempFile.delete()
                        }
                        return "OK:$ext\t${finalFile.absolutePath}"
                    }
                }.onFailure { err ->
                    tempFile.delete()
                    lastErr = err.message ?: lastErr
                }
            }
            "ERR:$lastErr"
        }.getOrElse { e ->
            "ERR:${friendlyError(e)}"
        }
    }

    private fun downloadStreamChunked(streamUrl: String, userAgent: String, target: File) {
        target.delete()
        var start = 0L
        var totalLength = -1L

        FileOutputStream(target).use { out ->
            while (totalLength < 0L || start < totalLength) {
                val end = if (totalLength > 0L) {
                    minOf(start + CHUNK_SIZE - 1L, totalLength - 1L)
                } else {
                    start + CHUNK_SIZE - 1L
                }
                val req = okhttp3.Request.Builder()
                    .url(streamUrl)
                    .header("User-Agent", userAgent)
                    .header("Range", "bytes=$start-$end")
                    .build()

                val keepGoing = client.newCall(req).execute().use { resp ->
                    if (!resp.isSuccessful && resp.code != 206) {
                        throw IllegalStateException("HTTP ${resp.code}")
                    }
                    val contentRange = resp.header("Content-Range")
                    if (contentRange != null && totalLength < 0L) {
                        // e.g. "bytes 0-9437183/3842910"
                        val slash = contentRange.lastIndexOf('/')
                        if (slash > 0) {
                            contentRange.substring(slash + 1).trim().toLongOrNull()?.let {
                                if (it > 0L) totalLength = it
                            }
                        }
                    }
                    val body = resp.body ?: throw IllegalStateException("Respuesta vacía")
                    val buf = ByteArray(64 * 1024)
                    var readThisChunk = 0L
                    body.byteStream().use { input ->
                        while (true) {
                            val n = input.read(buf)
                            if (n <= 0) break
                            out.write(buf, 0, n)
                            readThisChunk += n
                        }
                    }
                    start += readThisChunk
                    readThisChunk > 0L && resp.code != 200
                }
                if (!keepGoing) break
            }
        }
    }
}
