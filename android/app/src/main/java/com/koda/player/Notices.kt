package com.koda.player

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import androidx.core.app.NotificationCompat
import org.json.JSONObject
import java.net.HttpURLConnection
import java.net.URL
import java.util.Calendar

/** The system's notices: one channel per kind, so they can also be turned off from the phone's settings. */
object Notices {
    const val EXTRA = "koda_notice"
    private const val JOB = 4301
    private const val TOLD = "told"

    private fun prefs(ctx: Context) = ctx.getSharedPreferences("notices", Context.MODE_PRIVATE)

    fun settings(ctx: Context, how: JSONObject) {
        prefs(ctx).edit()
            .putBoolean("sound", how.getBoolean("sound"))
            .putBoolean("hide", how.getBoolean("hide"))
            .putInt("from", how.getInt("from"))
            .putInt("to", how.getInt("to"))
            .apply()
        val jobs = ctx.getSystemService(JobScheduler::class.java)
        if (!how.getBoolean("watch")) return jobs.cancel(JOB)
        // Scheduling it again would start its day over.
        if (jobs.getPendingJob(JOB) != null) return
        jobs.schedule(
            JobInfo.Builder(JOB, ComponentName(ctx, VersionJob::class.java))
                .setPeriodic(24 * 60 * 60 * 1000L)
                .setRequiredNetworkType(JobInfo.NETWORK_TYPE_ANY)
                .setRequiresBatteryNotLow(true)
                .setPersisted(true)
                .build(),
        )
    }

    /** Between those hours nothing rings; it stays in Koda's own list. */
    fun quiet(ctx: Context): Boolean {
        val (from, to) = prefs(ctx).run { getInt("from", 0) to getInt("to", 0) }
        val hour = Calendar.getInstance().get(Calendar.HOUR_OF_DAY)
        return if (from <= to) hour in from until to else hour >= from || hour < to
    }

    /** What only said "open Koda" has nothing more to say once it is open, or once it is known what it was. */
    fun forget(ctx: Context, place: String) = ctx.getSystemService(NotificationManager::class.java).cancel(place, 1)

    /** A notice takes the place of the one that was in the same [place]. */
    fun show(ctx: Context, id: String, kind: String, title: String, text: String, place: String = kind) {
        val prefs = prefs(ctx)
        // The daily look and Koda itself find the same version: it is told once.
        if (kind == "update" && prefs.getString(TOLD, "") == id) return
        val sound = prefs.getBoolean("sound", true)
        val manager = ctx.getSystemService(NotificationManager::class.java)
        // A channel's sound cannot be changed once made: with and without are two.
        val channel = "koda_$kind" + if (sound) "" else "_silent"
        val name = when (kind) {
            "update" -> "Versiones nuevas de Koda"
            "album" -> "Discos nuevos"
            "room" -> "Invitaciones a escuchar juntos"
            else -> "Amigos y recomendaciones"
        }
        manager.createNotificationChannel(
            NotificationChannel(channel, if (sound) name else "$name (sin sonido)", if (sound) NotificationManager.IMPORTANCE_DEFAULT else NotificationManager.IMPORTANCE_LOW),
        )
        manager.deleteNotificationChannel("koda_$kind" + if (sound) "_silent" else "")
        val open = PendingIntent.getActivity(
            ctx,
            id.hashCode(),
            Intent(ctx, MainActivity::class.java).putExtra(EXTRA, id).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val hidden = prefs.getBoolean("hide", false)
        val notice = NotificationCompat.Builder(ctx, channel)
            .setSmallIcon(R.drawable.ic_notice)
            .setColor(0xFF2DD4BF.toInt())
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setContentIntent(open)
            .setAutoCancel(true)
            .setVisibility(if (hidden) Notification.VISIBILITY_PRIVATE else Notification.VISIBILITY_PUBLIC)
            .setPublicVersion(
                NotificationCompat.Builder(ctx, channel).setSmallIcon(R.drawable.ic_notice).setContentTitle("Koda").setContentText("Tienes un aviso").build(),
            )
            .build()
        manager.notify(place, 1, notice)
        if (kind == "update") prefs.edit().putString(TOLD, id).apply()
    }
}

/** Once a day, also with Koda closed: is there a newer version? Only its number is asked for. */
class VersionJob : JobService() {
    override fun onStartJob(params: JobParameters): Boolean {
        Thread {
            runCatching {
                val newest = newest()
                val own = packageManager.getPackageInfo(packageName, 0).versionName.orEmpty()
                if (newer(newest, own) && !Notices.quiet(this) && !KodaBridge.inView()) {
                    Notices.show(this, "update:$newest", "update", "Koda $newest ya está disponible", "Toca para ver lo nuevo y actualizar")
                }
            }
            jobFinished(params, false)
        }.start()
        return true
    }

    override fun onStopJob(params: JobParameters) = false

    private fun newest(): String {
        val connection = URL("https://github.com/Cpelaez5/Koda-music/releases/latest/download/latest.json").openConnection() as HttpURLConnection
        connection.connectTimeout = 15_000
        connection.readTimeout = 15_000
        try {
            val text = connection.inputStream.bufferedReader().use { reader ->
                val buffer = CharArray(64 * 1024)
                var length = 0
                while (length < buffer.size) {
                    val read = reader.read(buffer, length, buffer.size - length)
                    if (read < 0) break
                    length += read
                }
                String(buffer, 0, length)
            }
            return JSONObject(text).getString("version").removePrefix("v")
        } finally {
            connection.disconnect()
        }
    }

    private fun newer(newest: String, own: String): Boolean {
        fun parts(version: String) = version.substringBefore('-').split('.').map { it.toInt() }
        val (a, b) = parts(newest) to parts(own)
        for (i in 0 until maxOf(a.size, b.size)) {
            val (x, y) = (a.getOrElse(i) { 0 }) to (b.getOrElse(i) { 0 })
            if (x != y) return x > y
        }
        return false
    }
}
