package com.amorikfm.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.PowerManager
import android.support.v4.media.MediaMetadataCompat
import android.support.v4.media.session.MediaSessionCompat
import android.support.v4.media.session.PlaybackStateCompat
import androidx.core.app.NotificationCompat
import androidx.core.content.ContextCompat
import androidx.media.app.NotificationCompat.MediaStyle
import androidx.media.session.MediaButtonReceiver
import okhttp3.Request
import org.json.JSONObject
import kotlin.concurrent.thread

class PlaybackService : Service() {

    companion object {
        const val CHANNEL_ID = "amorikfm_playback"
        const val NOTIF_ID = 1001
        const val ACTION_PREV = "com.amorikfm.app.ACTION_PREV"
        const val ACTION_PLAY_PAUSE = "com.amorikfm.app.ACTION_PLAY_PAUSE"
        const val ACTION_NEXT = "com.amorikfm.app.ACTION_NEXT"
        const val ACTION_TOGGLE_LIKE = "com.amorikfm.app.ACTION_TOGGLE_LIKE"
        const val ACTION_TOGGLE_SHUFFLE = "com.amorikfm.app.ACTION_TOGGLE_SHUFFLE"
        const val ACTION_UPDATE = "com.amorikfm.app.ACTION_UPDATE"
        const val CUSTOM_ACTION_LIKE = "TOGGLE_LIKE"
        const val CUSTOM_ACTION_SHUFFLE = "TOGGLE_SHUFFLE"

        @Volatile
        var instance: PlaybackService? = null
            private set

        @Volatile
        var latestStateJson: String? = null
            private set

        @Volatile
        var commandHandler: ((String, Long) -> Unit)? = null

        private val mainHandler = Handler(Looper.getMainLooper())

        fun dispatchCommand(cmd: String, arg: Long = 0L) {
            mainHandler.post {
                commandHandler?.invoke(cmd, arg)
            }
        }

        fun updateFromBridge(context: Context, jsonStr: String) {
            latestStateJson = jsonStr
            val svc = instance
            if (svc != null) {
                mainHandler.post { svc.applyStateJson(jsonStr) }
            } else {
                val i = Intent(context, PlaybackService::class.java).apply { action = ACTION_UPDATE }
                runCatching {
                    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
                        context.startForegroundService(i)
                    } else {
                        context.startService(i)
                    }
                }
            }
        }
    }

    private lateinit var mediaSession: MediaSessionCompat
    private var wakeLock: PowerManager.WakeLock? = null
    private var wifiLock: WifiManager.WifiLock? = null
    private var audioManager: AudioManager? = null
    private var focusRequest: AudioFocusRequest? = null
    private var pausedByTransientFocus: Boolean = false

    private var curTitle: String = "AmorikFM"
    private var curArtist: String = "Готов к воспроизведению"
    private var curPlaying: Boolean = false
    private var curLiked: Boolean = false
    private var curShuffle: Boolean = false
    private var curPosMs: Long = 0L
    private var curDurMs: Long = 0L
    private var curCoverUrl: String = ""
    private var curCoverBitmap: Bitmap? = null
    private var lastMetadataKey: String = ""

    private val noisyReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent?.action == AudioManager.ACTION_AUDIO_BECOMING_NOISY && curPlaying) {
                dispatchCommand("pause", 0L)
            }
        }
    }

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        instance = this
        ensureChannel()
        val pm = getSystemService(Context.POWER_SERVICE) as PowerManager
        wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "amorikfm:playback").apply {
            setReferenceCounted(false)
        }
        val wm = applicationContext.getSystemService(Context.WIFI_SERVICE) as WifiManager
        wifiLock = @Suppress("DEPRECATION") wm.createWifiLock(WifiManager.WIFI_MODE_FULL_HIGH_PERF, "amorikfm:wifi").apply {
            setReferenceCounted(false)
        }
        audioManager = getSystemService(Context.AUDIO_SERVICE) as AudioManager
        focusRequest = AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
            .setAudioAttributes(
                AudioAttributes.Builder()
                    .setUsage(AudioAttributes.USAGE_MEDIA)
                    .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
                    .build()
            )
            .setOnAudioFocusChangeListener { change ->
                when (change) {
                    AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> {
                        if (curPlaying) {
                            pausedByTransientFocus = true
                            dispatchCommand("pause", 0L)
                        }
                    }
                    AudioManager.AUDIOFOCUS_GAIN -> {
                        if (pausedByTransientFocus && !curPlaying) {
                            pausedByTransientFocus = false
                            dispatchCommand("play", 0L)
                        }
                    }
                    AudioManager.AUDIOFOCUS_LOSS -> {
                        pausedByTransientFocus = false
                        if (curPlaying) dispatchCommand("pause", 0L)
                    }
                }
            }
            .build()

        mediaSession = MediaSessionCompat(this, "AmorikFM").apply {
            setCallback(object : MediaSessionCompat.Callback() {
                override fun onPlay() {
                    dispatchCommand("play", 0L)
                }

                override fun onPause() {
                    dispatchCommand("pause", 0L)
                }

                override fun onSkipToNext() {
                    dispatchCommand("next", 0L)
                }

                override fun onSkipToPrevious() {
                    dispatchCommand("prev", 0L)
                }

                override fun onSeekTo(pos: Long) {
                    curPosMs = pos.coerceAtLeast(0L)
                    publishPlaybackState()
                    dispatchCommand("seek", curPosMs)
                }

                override fun onStop() {
                    dispatchCommand("pause", 0L)
                }

                override fun onCustomAction(action: String?, extras: android.os.Bundle?) {
                    when (action) {
                        CUSTOM_ACTION_LIKE -> dispatchCommand("toggle_like", 0L)
                        CUSTOM_ACTION_SHUFFLE -> dispatchCommand("toggle_shuffle", 0L)
                    }
                }
            })
            isActive = true
        }

        ContextCompat.registerReceiver(
            this,
            noisyReceiver,
            IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY),
            ContextCompat.RECEIVER_EXPORTED
        )

        latestStateJson?.let { applyStateJson(it) } ?: run {
            startForeground(NOTIF_ID, buildNotification())
        }
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        if (intent != null) {
            MediaButtonReceiver.handleIntent(mediaSession, intent)
            when (intent.action) {
                ACTION_PREV -> dispatchCommand("prev", 0L)
                ACTION_PLAY_PAUSE -> dispatchCommand(if (curPlaying) "pause" else "play", 0L)
                ACTION_NEXT -> dispatchCommand("next", 0L)
                ACTION_TOGGLE_LIKE -> dispatchCommand("toggle_like", 0L)
                ACTION_TOGGLE_SHUFFLE -> dispatchCommand("toggle_shuffle", 0L)
                ACTION_UPDATE -> latestStateJson?.let { applyStateJson(it) }
                else -> startForeground(NOTIF_ID, buildNotification())
            }
        } else {
            startForeground(NOTIF_ID, buildNotification())
        }
        return START_STICKY
    }

    fun applyStateJson(jsonStr: String) {
        runCatching {
            val obj = JSONObject(jsonStr)
            val title = obj.optString("title", "AmorikFM").ifBlank { "AmorikFM" }
            val artist = obj.optString("artist", "AmorikFM").ifBlank { "AmorikFM" }
            val playing = obj.optBoolean("is_playing", false)
            val liked = obj.optBoolean("is_liked", false)
            val shuffle = obj.optBoolean("shuffle", false)
            val posMs = obj.optLong("position_ms", 0L).coerceAtLeast(0L)
            val durMs = obj.optLong("duration_ms", 0L).coerceAtLeast(0L)
            val covRaw = obj.optString("cover_url", "")
            val baseUrl = obj.optString("base_url", "")
            val fullCov = when {
                covRaw.isBlank() || covRaw == "null" -> ""
                covRaw.startsWith("http") -> covRaw
                baseUrl.startsWith("http") -> "$baseUrl${if (covRaw.startsWith("/")) covRaw else "/$covRaw"}"
                else -> ""
            }

            val wasPlaying = curPlaying
            curTitle = title
            curArtist = artist
            curPlaying = playing
            curLiked = liked
            curShuffle = shuffle
            curPosMs = posMs
            curDurMs = durMs

            if (playing) {
                runCatching { wakeLock?.let { if (!it.isHeld) it.acquire(6 * 60 * 60 * 1000L) } }
                runCatching { wifiLock?.let { if (!it.isHeld) it.acquire() } }
                if (!wasPlaying) {
                    runCatching { focusRequest?.let { req -> audioManager?.requestAudioFocus(req) } }
                    pausedByTransientFocus = false
                }
            } else if (wasPlaying) {
                runCatching { wakeLock?.let { if (it.isHeld) it.release() } }
                runCatching { wifiLock?.let { if (it.isHeld) it.release() } }
            }

            val metaKey = "$title|$artist|$durMs"
            val metaChanged = metaKey != lastMetadataKey
            if (metaChanged) {
                lastMetadataKey = metaKey
                if (fullCov != curCoverUrl) {
                    curCoverUrl = fullCov
                    curCoverBitmap = null
                    if (fullCov.isNotBlank()) loadCoverAsync(fullCov)
                }
                publishMetadata()
            } else if (fullCov != curCoverUrl && fullCov.isNotBlank()) {
                curCoverUrl = fullCov
                loadCoverAsync(fullCov)
            }

            publishPlaybackState()
            postNotification()
        }
    }

    private fun loadCoverAsync(url: String) {
        thread(isDaemon = true) {
            runCatching {
                val req = Request.Builder().url(url).build()
                OkHttpDownloader.getInstance().client.newCall(req).execute().use { resp ->
                    if (!resp.isSuccessful) return@use
                    val bytes = resp.body?.bytes() ?: return@use
                    val bmp = BitmapFactory.decodeByteArray(bytes, 0, bytes.size) ?: return@use
                    mainHandler.post {
                        if (url == curCoverUrl) {
                            curCoverBitmap = bmp
                            publishMetadata()
                            postNotification()
                        }
                    }
                }
            }
        }
    }

    private fun publishMetadata() {
        val b = MediaMetadataCompat.Builder()
            .putString(MediaMetadataCompat.METADATA_KEY_TITLE, curTitle)
            .putString(MediaMetadataCompat.METADATA_KEY_ARTIST, curArtist)
            .putString(MediaMetadataCompat.METADATA_KEY_ALBUM, "AmorikFM")
        if (curDurMs > 0L) {
            b.putLong(MediaMetadataCompat.METADATA_KEY_DURATION, curDurMs)
        }
        curCoverBitmap?.let {
            b.putBitmap(MediaMetadataCompat.METADATA_KEY_ALBUM_ART, it)
        }
        mediaSession.setMetadata(b.build())
    }

    private fun publishPlaybackState() {
        val stateCode = if (curPlaying) PlaybackStateCompat.STATE_PLAYING else PlaybackStateCompat.STATE_PAUSED
        val actions = PlaybackStateCompat.ACTION_PLAY or
            PlaybackStateCompat.ACTION_PAUSE or
            PlaybackStateCompat.ACTION_PLAY_PAUSE or
            PlaybackStateCompat.ACTION_SKIP_TO_PREVIOUS or
            PlaybackStateCompat.ACTION_SKIP_TO_NEXT or
            PlaybackStateCompat.ACTION_SEEK_TO or
            PlaybackStateCompat.ACTION_STOP
        val likeAction = PlaybackStateCompat.CustomAction.Builder(
            CUSTOM_ACTION_LIKE,
            if (curLiked) "Убрать из любимого" else "В любимое",
            if (curLiked) R.drawable.ic_action_like_filled else R.drawable.ic_action_like_outline
        ).build()
        val shuffleAction = PlaybackStateCompat.CustomAction.Builder(
            CUSTOM_ACTION_SHUFFLE,
            if (curShuffle) "Перемешивание вкл" else "Перемешать",
            if (curShuffle) R.drawable.ic_action_shuffle_on else R.drawable.ic_action_shuffle_off
        ).build()
        val state = PlaybackStateCompat.Builder()
            .setActions(actions)
            .addCustomAction(likeAction)
            .addCustomAction(shuffleAction)
            .setState(stateCode, curPosMs, if (curPlaying) 1.0f else 0f)
            .build()
        mediaSession.setPlaybackState(state)
    }

    private fun postNotification() {
        val notif = buildNotification()
        if (curPlaying) {
            startForeground(NOTIF_ID, notif)
        } else {
            val nm = getSystemService(NotificationManager::class.java)
            nm.notify(NOTIF_ID, notif)
        }
    }

    private fun buildNotification(): Notification {
        val openIntent = Intent(this, MainActivity::class.java).apply {
            flags = Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP
        }
        val piFlags = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
        val openPi = PendingIntent.getActivity(this, 0, openIntent, piFlags)

        val likePi = PendingIntent.getService(
            this, 4, Intent(this, PlaybackService::class.java).setAction(ACTION_TOGGLE_LIKE), piFlags
        )
        val prevPi = PendingIntent.getService(
            this, 1, Intent(this, PlaybackService::class.java).setAction(ACTION_PREV), piFlags
        )
        val playPausePi = PendingIntent.getService(
            this, 2, Intent(this, PlaybackService::class.java).setAction(ACTION_PLAY_PAUSE), piFlags
        )
        val nextPi = PendingIntent.getService(
            this, 3, Intent(this, PlaybackService::class.java).setAction(ACTION_NEXT), piFlags
        )
        val shufflePi = PendingIntent.getService(
            this, 5, Intent(this, PlaybackService::class.java).setAction(ACTION_TOGGLE_SHUFFLE), piFlags
        )

        val builder = NotificationCompat.Builder(this, CHANNEL_ID)
            .setSmallIcon(R.drawable.ic_stat_amorik)
            .setContentTitle(curTitle)
            .setContentText(curArtist)
            .setSubText("AmorikFM")
            .setContentIntent(openPi)
            .setVisibility(NotificationCompat.VISIBILITY_PUBLIC)
            .setOnlyAlertOnce(true)
            .setOngoing(curPlaying)
            .setPriority(NotificationCompat.PRIORITY_LOW)
            .addAction(
                if (curLiked) R.drawable.ic_action_like_filled else R.drawable.ic_action_like_outline,
                if (curLiked) "Убрать лайк" else "Нравится",
                likePi
            )
            .addAction(R.drawable.ic_action_prev, "Назад", prevPi)
            .addAction(
                if (curPlaying) R.drawable.ic_action_pause else R.drawable.ic_action_play,
                if (curPlaying) "Пауза" else "Играть",
                playPausePi
            )
            .addAction(R.drawable.ic_action_next, "Вперёд", nextPi)
            .addAction(
                if (curShuffle) R.drawable.ic_action_shuffle_on else R.drawable.ic_action_shuffle_off,
                "Перемешать",
                shufflePi
            )
            .setStyle(
                MediaStyle()
                    .setMediaSession(mediaSession.sessionToken)
                    .setShowActionsInCompactView(1, 2, 3)
            )

        curCoverBitmap?.let { builder.setLargeIcon(it) }
        return builder.build()
    }

    private fun ensureChannel() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
            val nm = getSystemService(NotificationManager::class.java)
            val ch = NotificationChannel(CHANNEL_ID, "AmorikFM Плеер", NotificationManager.IMPORTANCE_LOW).apply {
                setShowBadge(false)
                lockscreenVisibility = Notification.VISIBILITY_PUBLIC
            }
            nm.createNotificationChannel(ch)
        }
    }

    override fun onDestroy() {
        if (instance === this) instance = null
        runCatching { wakeLock?.let { if (it.isHeld) it.release() } }
        runCatching { wifiLock?.let { if (it.isHeld) it.release() } }
        runCatching { focusRequest?.let { req -> audioManager?.abandonAudioFocusRequest(req) } }
        runCatching { unregisterReceiver(noisyReceiver) }
        runCatching { mediaSession.release() }
        super.onDestroy()
    }
}
