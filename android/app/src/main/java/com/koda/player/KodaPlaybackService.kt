package com.koda.player

import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.os.Build
import android.os.IBinder
import android.support.v4.media.MediaMetadataCompat
import android.support.v4.media.session.MediaSessionCompat
import android.support.v4.media.session.PlaybackStateCompat
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.media.VolumeProviderCompat
import androidx.media.app.NotificationCompat.MediaStyle
import androidx.media.session.MediaButtonReceiver
import android.annotation.SuppressLint
import android.net.wifi.WifiManager
import android.os.PowerManager
import java.io.File
import java.net.URL
import java.util.concurrent.Executors

class KodaPlaybackService : Service() {
    companion object {
        private const val CHANNEL_ID = "koda_playback"
        private const val NOTIF_ID = 1001

        private const val EXTRA_TITLE = "title"
        private const val EXTRA_ARTIST = "artist"
        private const val EXTRA_ALBUM = "album"
        private const val EXTRA_DURATION = "duration"
        private const val EXTRA_POSITION = "position"
        private const val EXTRA_PLAYING = "playing"
        private const val EXTRA_ART = "art"

        private const val ACTION_PREV = "com.koda.player.ACTION_PREV"
        private const val ACTION_TOGGLE = "com.koda.player.ACTION_TOGGLE"
        private const val ACTION_NEXT = "com.koda.player.ACTION_NEXT"
        private const val ACTION_REMOTE_VOL = "com.koda.player.ACTION_REMOTE_VOL"
        /// Started with startForegroundService: Android closes the app if no notification follows.
        private const val EXTRA_PROMISED = "promised"
        private const val ACTION_HOST = "com.koda.player.ACTION_HOST"
        /// «Dejar de compartir», in the notification.
        private const val ACTION_HOST_STOP = "com.koda.player.ACTION_HOST_STOP"
        /// The paused notification was swiped away.
        private const val ACTION_DISMISS = "com.koda.player.ACTION_DISMISS"

        /// The user dismissed the paused notification: it stays gone until music plays again
        /// (Koda keeps sending position updates while paused).
        @Volatile private var dismissed = false
        private const val EXTRA_REMOTE_ACTIVE = "remote_active"
        private const val EXTRA_REMOTE_VOL = "remote_vol"

        fun update(
            ctx: Context,
            title: String,
            artist: String,
            album: String,
            durationMs: Long,
            positionMs: Long,
            playing: Boolean,
            art: String,
        ) {
            if (playing) {
                dismissed = false
            } else if (dismissed && !KodaBridge.isRemoteControlActive()) {
                return
            }
            val intent = Intent(ctx, KodaPlaybackService::class.java).apply {
                putExtra(EXTRA_TITLE, title)
                putExtra(EXTRA_ARTIST, artist)
                putExtra(EXTRA_ALBUM, album)
                putExtra(EXTRA_DURATION, durationMs)
                putExtra(EXTRA_POSITION, positionMs)
                putExtra(EXTRA_PLAYING, playing)
                putExtra(EXTRA_ART, art)
            }
            if (playing || KodaBridge.isRemoteControlActive()) {
                ContextCompat.startForegroundService(ctx, intent)
            } else {
                runCatching { ctx.startService(intent) }
            }
        }

        /// Starts or ends being controllable by another Koda (see `KodaBridge.isHosting`).
        fun updateHosting(ctx: Context, active: Boolean) {
            val intent = Intent(ctx, KodaPlaybackService::class.java).setAction(ACTION_HOST).putExtra(EXTRA_PROMISED, active)
            // From the background Android may refuse: then it starts the next time Koda is opened.
            runCatching { if (active) ContextCompat.startForegroundService(ctx, intent) else ctx.startService(intent) }
        }

        fun updateRemoteVolume(ctx: Context, active: Boolean, volumePct: Int) {
            val clamped = volumePct.coerceIn(0, 200)
            val intent = Intent(ctx, KodaPlaybackService::class.java).apply {
                action = ACTION_REMOTE_VOL
                putExtra(EXTRA_REMOTE_ACTIVE, active)
                putExtra(EXTRA_REMOTE_VOL, clamped)
            }
            if (active) {
                runCatching { ContextCompat.startForegroundService(ctx, intent) }
            } else {
                runCatching { ctx.startService(intent) }
            }
        }
    }

    private var remoteVolumeProvider: VolumeProviderCompat? = null

    private var promised = false

    /// Only while hosting: with the screen off the phone would sleep and stop answering.
    private var cpuLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null
    /// Many phones ignore the "who is there?" messages of a wifi without it.
    private var foundLock: WifiManager.MulticastLock? = null

    @SuppressLint("WakelockTimeout") // Koda lets go after a while without use (see host_keep in Rust).
    private fun holdAwake(on: Boolean) {
        if (on == (cpuLock != null)) return
        if (on) {
            val power = getSystemService(Context.POWER_SERVICE) as PowerManager
            val wifi = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
            cpuLock = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "koda:host").apply { setReferenceCounted(false); acquire() }
            @Suppress("DEPRECATION")
            wifiLock = wifi.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "koda:host").apply { setReferenceCounted(false); runCatching { acquire() } }
            foundLock = wifi.createMulticastLock("koda:host").apply { setReferenceCounted(false); runCatching { acquire() } }
        } else {
            cpuLock?.let { runCatching { it.release() } }
            wifiLock?.let { runCatching { it.release() } }
            foundLock?.let { runCatching { it.release() } }
            cpuLock = null
            wifiLock = null
            foundLock = null
        }
    }

    private lateinit var session: MediaSessionCompat
    private lateinit var audioManager: AudioManager
    private var focusRequest: AudioFocusRequest? = null
    private var hasAudioFocus = false
    private val artExecutor = Executors.newSingleThreadExecutor()

    private val focusListener = AudioManager.OnAudioFocusChangeListener { change ->
        when (change) {
            AudioManager.AUDIOFOCUS_GAIN -> {
                hasAudioFocus = true
            }
            AudioManager.AUDIOFOCUS_LOSS,
            AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                hasAudioFocus = false
                if (!KodaBridge.isRemoteControlActive()) {
                    KodaBridge.safeMediaAction(2) // pause local audio when another phone app takes focus
                }
            }
        }
    }

    private var currentTitle = "Koda"
    private var currentArtist = ""
    private var currentAlbum = ""
    private var currentDuration = 0L
    private var currentPosition = 0L
    private var currentPlaying = false
    private var currentArtKey = ""
    private var currentArtBitmap: Bitmap? = null

    private val noisyReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent?.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY && !KodaBridge.isRemoteControlActive()) {
                KodaBridge.safeMediaAction(2) // pause local playback on headphone unplug
            }
        }
    }

    override fun onCreate() {
        super.onCreate()
        createChannel()
        audioManager = getSystemService(Context.AUDIO_SERVICE) as AudioManager
        val attrs = AudioAttributes.Builder()
            .setUsage(AudioAttributes.USAGE_MEDIA)
            .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
            .build()
        focusRequest = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(attrs)
            .setOnAudioFocusChangeListener(focusListener)
            .build()

        session = MediaSessionCompat(this, "KodaSession").apply {
            setCallback(object : MediaSessionCompat.Callback() {
                override fun onPlay() = KodaBridge.safeMediaAction(1)
                override fun onPause() = KodaBridge.safeMediaAction(2)
                override fun onSkipToNext() = KodaBridge.safeMediaAction(3)
                override fun onSkipToPrevious() = KodaBridge.safeMediaAction(4)
                override fun onStop() = KodaBridge.safeMediaAction(5)
                override fun onSeekTo(pos: Long) = KodaBridge.safeMediaSeek(pos)
            })
            isActive = true
        }

        val filter = IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            registerReceiver(noisyReceiver, filter, RECEIVER_NOT_EXPORTED)
        } else {
            @Suppress("UnspecifiedRegisterReceiverFlag")
            registerReceiver(noisyReceiver, filter)
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        MediaButtonReceiver.handleIntent(session, intent)
        when (intent?.action) {
            ACTION_PREV -> KodaBridge.safeMediaAction(4)
            ACTION_TOGGLE -> KodaBridge.safeMediaAction(0)
            ACTION_NEXT -> KodaBridge.safeMediaAction(3)
            ACTION_HOST -> {
                holdAwake(KodaBridge.isHosting())
                if (!KodaBridge.isHosting() && intent.getBooleanExtra(EXTRA_PROMISED, false)) {
                    // Turned on and off at once: keep the promise, then put it away below.
                    promised = true
                    updateSessionAndNotification()
                    promised = false
                }
                if (!KodaBridge.isHosting() && !currentPlaying && !KodaBridge.isRemoteControlActive() && currentArtist.isBlank()) {
                    // Nothing ever played: there is no notification to leave behind.
                    clearNotification()
                    stopSelf()
                } else {
                    updateSessionAndNotification()
                }
            }
            ACTION_HOST_STOP -> KodaBridge.safeMediaAction(6)
            ACTION_DISMISS -> {
                dismissed = true
                stopForegroundCompat(remove = true)
                stopSelf()
            }
            ACTION_REMOTE_VOL -> {
                val active = intent.getBooleanExtra(EXTRA_REMOTE_ACTIVE, false)
                val vol = intent.getIntExtra(EXTRA_REMOTE_VOL, 100).coerceIn(0, 200)
                applyRemoteVolumeRouting(active, vol)
                if (active) {
                    updateSessionAndNotification()
                }
            }
            else -> if (intent != null && intent.hasExtra(EXTRA_TITLE)) {
                currentTitle = intent.getStringExtra(EXTRA_TITLE).orEmpty().ifBlank { "Koda" }
                currentArtist = intent.getStringExtra(EXTRA_ARTIST).orEmpty()
                currentAlbum = intent.getStringExtra(EXTRA_ALBUM).orEmpty()
                currentDuration = intent.getLongExtra(EXTRA_DURATION, 0L)
                currentPosition = intent.getLongExtra(EXTRA_POSITION, 0L)
                currentPlaying = intent.getBooleanExtra(EXTRA_PLAYING, false)
                val art = intent.getStringExtra(EXTRA_ART).orEmpty()

                if (currentPlaying && !KodaBridge.isRemoteControlActive()) requestAudioFocus()
                updateSessionAndNotification()

                if (art != currentArtKey) {
                    currentArtKey = art
                    if (art.isBlank()) {
                        currentArtBitmap = null
                    } else {
                        loadArtAsync(art)
                    }
                }
            }
        }
        return START_NOT_STICKY
    }

    /// Koda swiped away from the recent apps while paused: nothing to keep alive, so the service and
    /// its notification go. (While playing, music goes on in the background as before.)
    /// Koda swiped away from the recent apps. Its interface goes with the task, and the player
    /// and the remote control live in it, so the music stops: the notification goes too, rather
    /// than staying with buttons that no longer reach anything.
    override fun onTaskRemoved(rootIntent: Intent?) {
        clearNotification()
        stopSelf()
        super.onTaskRemoved(rootIntent)
    }

    private fun clearNotification() {
        stopForegroundCompat(remove = true)
        // Paused, the notification is not the service's own: remove it explicitly too.
        (getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager).cancel(NOTIF_ID)
    }

    private fun stopForegroundCompat(remove: Boolean) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.N) {
            stopForeground(if (remove) STOP_FOREGROUND_REMOVE else STOP_FOREGROUND_DETACH)
        } else {
            @Suppress("DEPRECATION")
            stopForeground(remove)
        }
    }

    override fun onDestroy() {
        holdAwake(false)
        clearNotification()
        runCatching { unregisterReceiver(noisyReceiver) }
        abandonAudioFocus()
        artExecutor.shutdownNow()
        session.release()
        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder? = null

    private fun requestAudioFocus() {
        if (hasAudioFocus) return
        val req = focusRequest ?: return
        val res = audioManager.requestAudioFocus(req)
        hasAudioFocus = (res == AudioManager.AUDIOFOCUS_REQUEST_GRANTED)
    }

    private fun applyRemoteVolumeRouting(active: Boolean, volumePct: Int) {
        if (!::session.isInitialized) return
        if (active) {
            val existing = remoteVolumeProvider
            if (existing != null) {
                existing.currentVolume = volumePct
            } else {
                val provider = object : VolumeProviderCompat(VOLUME_CONTROL_ABSOLUTE, 200, volumePct) {
                    override fun onAdjustVolume(direction: Int) {
                        if (direction != 0) {
                            val next = (currentVolume + direction * 5).coerceIn(0, 200)
                            currentVolume = next
                            KodaBridge.safeOnRemoteVolumeStep(direction * 5)
                        }
                    }

                    override fun onSetVolumeTo(volume: Int) {
                        val clamped = volume.coerceIn(0, 200)
                        currentVolume = clamped
                        KodaBridge.safeOnRemoteVolumeSet(clamped)
                    }
                }
                remoteVolumeProvider = provider
                session.setPlaybackToRemote(provider)
            }
            session.isActive = true
        } else if (remoteVolumeProvider != null) {
            remoteVolumeProvider = null
            session.setPlaybackToLocal(AudioManager.STREAM_MUSIC)
        }
    }

    private fun abandonAudioFocus() {
        focusRequest?.let { audioManager.abandonAudioFocusRequest(it) }
        hasAudioFocus = false
    }

    private fun loadArtAsync(art: String) {
        artExecutor.execute {
            val bmp = runCatching {
                if (art.startsWith("http://") || art.startsWith("https://")) {
                    URL(art).openStream().use { BitmapFactory.decodeStream(it) }
                } else {
                    val file = File(art.removePrefix("file://"))
                    if (file.isFile) BitmapFactory.decodeFile(file.absolutePath) else null
                }
            }.getOrNull()
            if (art == currentArtKey) {
                currentArtBitmap = bmp
                updateSessionAndNotification()
            }
        }
    }

    private fun updateSessionAndNotification() {
        val state = if (currentPlaying) PlaybackStateCompat.STATE_PLAYING else PlaybackStateCompat.STATE_PAUSED
        val actions = PlaybackStateCompat.ACTION_PLAY or
            PlaybackStateCompat.ACTION_PAUSE or
            PlaybackStateCompat.ACTION_PLAY_PAUSE or
            PlaybackStateCompat.ACTION_SKIP_TO_NEXT or
            PlaybackStateCompat.ACTION_SKIP_TO_PREVIOUS or
            PlaybackStateCompat.ACTION_SEEK_TO or
            PlaybackStateCompat.ACTION_STOP

        // Android 13+ marks the media notification of an *active* session as not dismissable (its
        // controls live in Quick Settings). Paused, the session goes inactive so the notification
        // can be swiped away; playing again (from the notification, the app or headphones)
        // activates it.
        val keepAlive = currentPlaying || KodaBridge.isRemoteControlActive()
        if (session.isActive != keepAlive) session.isActive = keepAlive
        session.setPlaybackState(
            PlaybackStateCompat.Builder()
                .setActions(actions)
                .setState(state, currentPosition.coerceAtLeast(0L), if (currentPlaying) 1.0f else 0.0f)
                .build()
        )

        val metaBuilder = MediaMetadataCompat.Builder()
            .putString(MediaMetadataCompat.METADATA_KEY_TITLE, currentTitle)
            .putString(MediaMetadataCompat.METADATA_KEY_ARTIST, currentArtist)
            .putString(MediaMetadataCompat.METADATA_KEY_ALBUM, currentAlbum)
            .putLong(MediaMetadataCompat.METADATA_KEY_DURATION, currentDuration.coerceAtLeast(0L))
        currentArtBitmap?.let { bmp ->
            metaBuilder.putBitmap(MediaMetadataCompat.METADATA_KEY_ALBUM_ART, bmp)
        }
        session.setMetadata(metaBuilder.build())

        val openIntent = PendingIntent.getActivity(
            this,
            0,
            Intent(this, MainActivity::class.java),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        val prevPi = actionPendingIntent(ACTION_PREV, 1)
        val togglePi = actionPendingIntent(ACTION_TOGGLE, 2)
        val nextPi = actionPendingIntent(ACTION_NEXT, 3)

        // Waiting to be controlled, with nothing playing: say so, with the way out.
        val waiting = (KodaBridge.isHosting() || promised) && !currentPlaying && !KodaBridge.isRemoteControlActive()
        val notif = if (waiting) NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.mipmap.ic_launcher)
            .setContentTitle("Otro equipo puede controlar Koda")
            .setContentText(if (currentArtist.isBlank()) "Nada en reproducción" else "En pausa: $currentTitle")
            .setContentIntent(openIntent)
            .setOnlyAlertOnce(true)
            .setOngoing(true)
            .addAction(android.R.drawable.ic_media_play, "Reproducir", togglePi)
            .addAction(android.R.drawable.ic_menu_close_clear_cancel, "Dejar de compartir", actionPendingIntent(ACTION_HOST_STOP, 5))
            .build()
        else NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.mipmap.ic_launcher)
            .setContentTitle(currentTitle)
            .setContentText(currentArtist.ifBlank { "Koda" })
            .setSubText(currentAlbum.ifBlank { null })
            .setLargeIcon(currentArtBitmap)
            .setContentIntent(openIntent)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setOnlyAlertOnce(true)
            .setOngoing(currentPlaying || KodaBridge.isRemoteControlActive())
            .setDeleteIntent(actionPendingIntent(ACTION_DISMISS, 4))
            .addAction(android.R.drawable.ic_media_previous, "Anterior", prevPi)
            .addAction(
                if (currentPlaying) android.R.drawable.ic_media_pause else android.R.drawable.ic_media_play,
                if (currentPlaying) "Pausa" else "Reproducir",
                togglePi,
            )
            .addAction(android.R.drawable.ic_media_next, "Siguiente", nextPi)
            .setStyle(
                MediaStyle()
                    .setMediaSession(session.sessionToken)
                    .setShowActionsInCompactView(0, 1, 2)
            )
            .build()

        // Playing (or remote control on): a foreground service, so Android does not stop the music,
        // and its notification cannot be dismissed. Paused: no longer foreground, and the
        // notification can be swiped away like any other (that stops the service).
        if (currentPlaying || waiting || KodaBridge.isRemoteControlActive()) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(NOTIF_ID, notif, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
            } else {
                startForeground(NOTIF_ID, notif)
            }
        } else {
            stopForegroundCompat(remove = false)
            (getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager).notify(NOTIF_ID, notif)
        }
    }

    private fun actionPendingIntent(action: String, reqCode: Int): PendingIntent =
        PendingIntent.getService(
            this,
            reqCode,
            Intent(this, KodaPlaybackService::class.java).setAction(action),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )

    private fun createChannel() {
        val nm = getSystemService(Context.NOTIFICATION_SERVICE) as NotificationManager
        val channel = NotificationChannel(
            CHANNEL_ID,
            "Reproducción de Koda",
            NotificationManager.IMPORTANCE_LOW,
        ).apply {
            setShowBadge(false)
        }
        nm.createNotificationChannel(channel)
    }
}
