package com.koda.player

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
        "Mozilla/5.0 (Linux; Android 14; Pixel 8) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/126.0.0.0 Mobile Safari/537.36"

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
                request.headers().forEach { (key, values) ->
                    values.forEach { value -> builder.addHeader(key, value) }
                }
                if (!request.headers().containsKey("User-Agent")) {
                    builder.header("User-Agent", USER_AGENT)
                }

                val bodyBytes = request.dataToSend()
                val method = request.httpMethod()
                val reqBody = when {
                    bodyBytes != null -> bodyBytes.toRequestBody(null)
                    method.equals("POST", ignoreCase = true) || method.equals("PUT", ignoreCase = true) ->
                        ByteArray(0).toRequestBody(null)
                    else -> null
                }
                builder.method(method, reqBody)

                client.newCall(builder.build()).execute().use { resp ->
                    if (resp.code == 429) {
                        throw ReCaptchaException("Too Many Requests", request.url())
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
            val url = "https://music.youtube.com/watch?v=$videoId"
            val info = StreamInfo.getInfo(ServiceList.YouTube, url)
            val streams = info.audioStreams
                .filter { !it.content.isNullOrBlank() && it.isUrl }
            if (streams.isEmpty()) {
                return "ERR:No se encontró stream de audio para $videoId"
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
            "ERR:${e.message ?: e::class.java.simpleName}"
        }
    }
}
