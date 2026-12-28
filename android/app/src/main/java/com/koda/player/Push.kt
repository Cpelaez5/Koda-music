package com.koda.player

import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.Message
import android.os.Messenger
import android.os.Parcelable
import org.json.JSONArray

/**
 * Being told at once that a friend sent something, also with Koda closed. Android phones have one
 * connection for that, Google's, so its services are asked with plain messages: none of Google's code is
 * in Koda, and without its services everything else goes on working.
 *
 * What comes is empty. Koda itself looks in its mailbox and opens what it finds, here on the phone.
 */
object Push {
    private const val GOOGLE = "com.google.android.gms"
    private const val WHO = "koda"
    private const val SHOWN = "shown"

    /** The notice of something that could not be looked at. */
    const val UNKNOWN = "mail"

    /**
     * [key]: the relay's; nobody else can wake this phone with the address that comes back.
     *
     * It takes two steps: the broadcast is answered with a way to talk to Google's services directly, and
     * asking again through it brings the address. Answers to a broadcast alone do not always come.
     */
    fun ask(ctx: Context, key: String) {
        val request = Intent("com.google.iid.TOKEN_REQUEST")
            .setPackage(GOOGLE)
            .putExtra("scope", "GCM")
            .putExtra("sender", key)
            .putExtra("subscription", key)
            .putExtra("X-subscription", key)
            .putExtra("subtype", "wp:$WHO")
            .putExtra("X-subtype", "wp:$WHO")
            .putExtra("kid", "0:$WHO")
            // How it knows which app asks.
            .putExtra("app", PendingIntent.getBroadcast(ctx, 0, Intent().setPackage(ctx.packageName), PendingIntent.FLAG_IMMUTABLE))
            .putExtra("osv", Build.VERSION.SDK_INT.toString())
            // The version of the protocol. Without it there is no answer at all, not even an error.
            .putExtra("cliv", "fcm-24.0.0")
        runCatching {
            request.putExtra("app_ver", version(ctx, ctx.packageName)).putExtra("gmsv", version(ctx, GOOGLE))
            request.putExtra("google.messenger", Messenger(Answers(request)))
            ctx.sendBroadcast(request)
        }
    }

    @Suppress("DEPRECATION")
    private fun version(ctx: Context, name: String) = ctx.packageManager.getPackageInfo(name, 0).versionCode.toString()

    private class Answers(private val request: Intent) : Handler(Looper.getMainLooper()) {
        private var again = false

        override fun handleMessage(m: Message) {
            val answer = m.obj as? Intent ?: return
            @Suppress("DEPRECATION")
            val direct = answer.getParcelableExtra<Parcelable>("google.messenger") as? Messenger
            if (direct == null) {
                answer.getStringExtra("registration_id")?.let(::address)?.let(KodaBridge::safeOnPhone)
            } else if (!again) {
                again = true
                runCatching { direct.send(Message.obtain().apply { obj = request }) }
            }
        }
    }

    private val BEFORE = Regex("""^(\|ID\|[^|]*\|:?)?([01]?:?$WHO:)?""")

    /** "0:koda:<address>" or "|ID|1|:<address>". */
    fun address(answer: String): String? =
        answer.replaceFirst(BEFORE, "").takeIf { it.length in 20..1024 && it.all { c -> c.isLetterOrDigit() || c in ":_-" } }

    fun woken(ctx: Context) {
        val found = KodaBridge.safeWoken(ctx)
        if (found.isEmpty() || KodaBridge.inView() || Notices.quiet(ctx)) return
        if (found == "?") {
            return Notices.show(ctx, UNKNOWN, "friend", "Un amigo te ha mandado algo", "Abre Koda para verlo", UNKNOWN)
        }
        Notices.forget(ctx, UNKNOWN)
        val prefs = ctx.getSharedPreferences("push", Context.MODE_PRIVATE)
        val before = prefs.getString(SHOWN, "").orEmpty().lines()
        val now = mutableListOf<String>()
        val rows = JSONArray(found)
        for (i in 0 until rows.length()) {
            val row = rows.getJSONObject(i)
            val id = row.getString("id")
            // It stays in the mailbox until Koda is opened: each is shown once.
            val name = if (id.startsWith("friends:")) id.substringBeforeLast(':') else id
            now += name
            if (name !in before) Notices.show(ctx, id, row.getString("kind"), row.getString("title"), row.getString("text"), row.getString("place"))
        }
        prefs.edit().putString(SHOWN, now.joinToString("\n")).apply()
    }
}

/** Only Google's services can send here: see the permission in the manifest. */
class PushReceiver : BroadcastReceiver() {
    override fun onReceive(ctx: Context, intent: Intent) {
        when (intent.action) {
            "com.google.android.c2dm.intent.REGISTRATION" ->
                intent.getStringExtra("registration_id")?.let(Push::address)?.let(KodaBridge::safeOnPhone)
            "com.google.android.c2dm.intent.RECEIVE" -> {
                val working = goAsync()
                Thread {
                    runCatching { Push.woken(ctx.applicationContext) }
                    working.finish()
                }.start()
            }
        }
    }
}
