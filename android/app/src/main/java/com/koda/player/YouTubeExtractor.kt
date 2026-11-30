package com.koda.player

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
import java.util.concurrent.TimeUnit

object YouTubeExtractor {
    private const val USER_AGENT =
        "Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:140.0) Gecko/20100101 Firefox/140.0"

    @Volatile
    private var initialized = false

    private val client = OkHttpClient.Builder()
        .connectTimeout(20, TimeUnit.SECONDS)
        .readTimeout(30, TimeUnit.SECONDS)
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
                    builder.header("User-Agent", USER_AGENT)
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

    fun resolveAudioUrl(videoId: String, preferOpus: Boolean): String {
        return runCatching {
            ensureInit()
            val url = "https://www.youtube.com/watch?v=$videoId"
            val info = StreamInfo.getInfo(ServiceList.YouTube, url)
            val streams = info.audioStreams
                .filter { !it.content.isNullOrBlank() && it.isUrl }
            if (streams.isEmpty()) {
                return "ERR:No se encontró audio disponible para esta canción"
            }
            val preferred: AudioStream = if (preferOpus) {
                streams.filter { it.format == MediaFormat.WEBMA_OPUS || it.codec?.contains("opus", ignoreCase = true) == true }
                    .maxByOrNull { it.averageBitrate }
                    ?: streams.maxByOrNull { it.averageBitrate }!!
            } else {
                streams.filter { it.format == MediaFormat.M4A || it.codec?.contains("mp4a", ignoreCase = true) == true }
                    .maxByOrNull { it.averageBitrate }
                    ?: streams.maxByOrNull { it.averageBitrate }!!
            }
            "OK:${preferred.content}"
        }.getOrElse { e ->
            val msg = e.message.orEmpty()
            val friendly = when {
                msg.contains("reloaded", ignoreCase = true) -> "YouTube rechazó la solicitud; intenta de nuevo"
                msg.contains("Sign in", ignoreCase = true) || msg.contains("bot", ignoreCase = true) ->
                    "YouTube limitó temporalmente esta conexión"
                msg.isNotBlank() -> msg
                else -> "No se pudo obtener el audio de YouTube"
            }
            "ERR:$friendly"
        }
    }
}
