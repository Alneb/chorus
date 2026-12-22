package org.chorus.android

import android.annotation.SuppressLint
import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.BroadcastReceiver
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioAttributes
import android.media.AudioFocusRequest
import android.media.AudioManager
import android.media.MediaMetadata
import android.media.VolumeProvider
import android.media.browse.MediaBrowser.MediaItem
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import android.os.PowerManager
import android.os.SystemClock
import android.service.media.MediaBrowserService
import androidx.core.content.ContextCompat
import androidx.core.graphics.scale
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import uniffi.chorus.Now
import uniffi.chorus.State
import uniffi.chorus.Trouble

/**
 * Holds the process while the core plays, and is the phone's media session: the lock screen, the
 * notification, headset buttons and Bluetooth reach the core through it (docs/design/ANDROID.md).
 * The core plays and owns the queue; this only tells Android, and asks it for the sound.
 *
 * A car, or the lock screen after a restart, also binds to it to look through the library (Browsing.kt). It is
 * there without a notification then, and in the foreground only once something plays.
 */
class PlaybackService : MediaBrowserService() {
  private val main = Handler(Looper.getMainLooper())
  private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main)
  private val core get() = ChorusApp.model.core
  private lateinit var session: MediaSession
  private lateinit var awake: PowerManager.WakeLock
  private lateinit var wifi: WifiManager.WifiLock
  private lateinit var audio: AudioManager
  private var shown: Now? = null

  /** In the foreground, with its notification. */
  private var held = false

  override fun onCreate() {
    super.onCreate()
    val channel = NotificationChannel(CHANNEL, "Playback", NotificationManager.IMPORTANCE_LOW)
    getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    audio = getSystemService(AudioManager::class.java)
    session = MediaSession(this, "chorus").apply {
      setCallback(object : MediaSession.Callback() {
        override fun onPlay() = ready { core.resumePlaying() }
        override fun onPlayFromMediaId(mediaId: String, extras: Bundle?) = ready { if (mediaId == LAST) core.resumePlaying() else core.carPlay(mediaId) }
        override fun onPlayFromSearch(query: String?, extras: Bundle?) = ready { core.playWords(query.orEmpty()) }
        override fun onPause() = core.pause()
        override fun onSkipToNext() = core.next()
        override fun onSkipToPrevious() = core.previous()
        override fun onSeekTo(pos: Long) = core.seek(pos.coerceAtLeast(0).toULong())
        override fun onStop() = core.pause()
      })
      setSessionActivity(open())
      if (Build.VERSION.SDK_INT >= 31) setMediaButtonBroadcastReceiver(ComponentName(this@PlaybackService, ButtonReceiver::class.java))
    }
    sessionToken = session.sessionToken
    token.value = session.sessionToken
    awake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "chorus:playback")
    @Suppress("DEPRECATION") // Its successor isn't there before 29.
    val mode = if (Build.VERSION.SDK_INT >= 29) WifiManager.WIFI_MODE_FULL_LOW_LATENCY else WifiManager.WIFI_MODE_FULL_HIGH_PERF
    wifi = applicationContext.getSystemService(WifiManager::class.java).createWifiLock(mode, "chorus:playback")
    ContextCompat.registerReceiver(this, noisy, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY), ContextCompat.RECEIVER_NOT_EXPORTED)
    running = this
    show(latest)
  }

  /** Do this once the stored login runs: a car or a headset may be what started the app. */
  private fun ready(work: suspend () -> Unit) {
    scope.launch {
      try {
        ChorusApp.model.ready()
        work()
      } catch (e: Trouble) {
        note("asked from outside: ${e.said()}")
        ChorusApp.model.said.value = e.said()
      }
    }
  }

  private fun hold() {
    val notification = notification(latest)
    if (Build.VERSION.SDK_INT >= 29) {
      startForeground(NOTIFICATION, notification, ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
    } else {
      startForeground(NOTIFICATION, notification)
    }
    held = true
    session.isActive = true
  }

  /** Nothing to play any more. While a car still looks through the library, the service itself stays. */
  private fun letGo() {
    held = false
    session.isActive = false
    stopForeground(STOP_FOREGROUND_REMOVE)
    stopSelf()
  }

  // ---- looked through from outside ----

  override fun onGetRoot(clientPackageName: String, clientUid: Int, rootHints: Bundle?): BrowserRoot? {
    if (!mayBrowse(this, clientPackageName, clientUid)) return null
    readers += clientPackageName
    // The lock screen asks what it could go on with.
    val recent = rootHints?.getBoolean(BrowserRoot.EXTRA_RECENT) == true
    return if (recent) BrowserRoot(LAST, Bundle().apply { putBoolean(BrowserRoot.EXTRA_RECENT, true) }) else BrowserRoot(ROOT, null)
  }

  override fun onLoadChildren(parentId: String, result: MediaBrowserService.Result<List<MediaItem>>) {
    result.detach()
    scope.launch {
      val rows = withContext(Dispatchers.Default) {
        ChorusApp.model.ready()
        if (parentId == LAST) listOfNotNull(core.carLast()?.copy(key = LAST)) else core.carRows(parentId.takeIf { it != ROOT })
      }
      opened += parentId
      result.sendResult(rows.map { item(this@PlaybackService, it, readers) })
    }
  }

  /** The lists a car has open. */
  private val opened = mutableSetOf<String>()

  /** The packages let in. */
  private val readers = mutableSetOf<String>()

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (intent?.action == STOP) {
      // Dismissed here: another device plays on.
      if (latest.on == null) core.pause()
      letGo()
      return START_NOT_STICKY
    }
    hold()
    show(latest)
    if (intent?.action == CARRY_ON) {
      ready { core.resumePlaying() }
      // Nothing to go on with.
      if (latest.state != State.PLAYING) main.postDelayed(leave, ENDED_AFTER_MS)
    }
    return START_NOT_STICKY
  }

  // ---- the sound is asked for, and given back ----

  /** Paused by a call or another app that soon gives the sound back. */
  private var interrupted = false
  private var focused = false
  private val focus by lazy {
    AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
      .setAudioAttributes(MUSIC)
      .setOnAudioFocusChangeListener({ change ->
        when (change) {
          // Android itself turns the music down under a spoken direction.
          AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> if (playsHere()) { interrupted = true; core.pause() }
          AudioManager.AUDIOFOCUS_LOSS -> { focused = false; interrupted = false; if (playsHere()) core.pause() }
          AudioManager.AUDIOFOCUS_GAIN -> if (interrupted) { interrupted = false; core.resumePlaying() }
        }
      }, main)
      .build()
  }

  /** The headphones went: nobody wants it on the loudspeaker. */
  private val noisy = object : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
      if (playsHere()) core.pause()
    }
  }

  private fun playsHere(): Boolean = latest.state == State.PLAYING && latest.on == null

  // ---- the phone's volume buttons, while another device plays ----

  private class RemoteVolume(now: Int) : VolumeProvider(VOLUME_CONTROL_ABSOLUTE, 100, now) {
    override fun onSetVolumeTo(volume: Int) = set(volume)
    override fun onAdjustVolume(direction: Int) {
      if (direction != 0) set(currentVolume + direction * VOLUME_STEP)
    }

    private fun set(to: Int) {
      currentVolume = to.coerceIn(0, 100)
      ChorusApp.model.core.volume(currentVolume.toUByte())
    }
  }

  private var remote: RemoteVolume? = null

  private fun route(now: Now) {
    if (now.on == null) {
      if (remote != null) session.setPlaybackToLocal(MUSIC)
      remote = null
    } else {
      val there = remote ?: RemoteVolume(now.volume.toInt()).also { remote = it; session.setPlaybackToRemote(it) }
      if (there.currentVolume != now.volume.toInt()) there.currentVolume = now.volume.toInt()
    }
  }

  // ---- what plays ----

  @SuppressLint("NotificationPermission") // A media session's notification needs none.
  private fun show(now: Now) {
    route(now)
    val metadata = MediaMetadata.Builder()
      .putString(MediaMetadata.METADATA_KEY_TITLE, now.title)
      .putString(MediaMetadata.METADATA_KEY_ARTIST, now.artist)
      .putString(MediaMetadata.METADATA_KEY_ALBUM, now.album)
      .putLong(MediaMetadata.METADATA_KEY_DURATION, now.durationMs.toLong())
    picture(now.cover)?.let { metadata.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, it) }
    session.setMetadata(metadata.build())
    val playing = now.state == State.PLAYING
    val state = when (now.state) {
      State.PLAYING -> PlaybackState.STATE_PLAYING
      State.PAUSED -> PlaybackState.STATE_PAUSED
      State.STOPPED -> PlaybackState.STATE_STOPPED
    }
    session.setPlaybackState(
      PlaybackState.Builder()
        .setActions(ACTIONS)
        .setState(state, now.positionMs.toLong(), if (playing) now.speed.toFloat() / 100 else 0f, SystemClock.elapsedRealtime())
        .build(),
    )
    if (held) getSystemService(NotificationManager::class.java).notify(NOTIFICATION, notification(now))
    // The locks and the sound only while it plays here: a paused phone, or a remote control, sleeps.
    if (playsHere()) {
      if (!awake.isHeld) awake.acquire(HOLD_AT_MOST_MS)
      if (!wifi.isHeld) wifi.acquire()
      if (!focused) focused = audio.requestAudioFocus(focus) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED
    } else {
      if (awake.isHeld) awake.release()
      if (wifi.isHeld) wifi.release()
      if (focused && !interrupted) {
        audio.abandonAudioFocusRequest(focus)
        focused = false
      }
    }
    // Forgotten on pause, the notification goes after a while; at the end of the queue, soon.
    if (shown?.state != now.state) {
      main.removeCallbacks(leave)
      if (!playing) main.postDelayed(leave, if (now.state == State.STOPPED) ENDED_AFTER_MS else LEAVE_AFTER_MS)
    }
    shown = now
  }

  private val leave = Runnable { letGo() }

  override fun onTaskRemoved(rootIntent: Intent?) {
    // Swiped away while paused: nothing left to hold the process for.
    if (latest.state != State.PLAYING) letGo()
  }

  override fun onDestroy() {
    running = null
    token.value = null
    scope.cancel()
    main.removeCallbacksAndMessages(null)
    unregisterReceiver(noisy)
    if (focused) audio.abandonAudioFocusRequest(focus)
    session.release()
    if (awake.isHeld) awake.release()
    if (wifi.isHeld) wifi.release()
    super.onDestroy()
  }

  private var drawn: Pair<String, Bitmap>? = null

  /** The cover, small enough to hand to the system (it goes through a 1 MB parcel). */
  private fun picture(path: String?): Bitmap? {
    if (path == null) return null
    drawn?.let { if (it.first == path) return it.second }
    val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(path, size)
    val options = BitmapFactory.Options()
    options.inSampleSize = Integer.highestOneBit(maxOf(1, maxOf(size.outWidth, size.outHeight) / COVER_EDGE))
    val whole = BitmapFactory.decodeFile(path, options) ?: return null
    val edge = maxOf(whole.width, whole.height)
    val bitmap = if (edge <= COVER_EDGE) whole else
      whole.scale(maxOf(1, whole.width * COVER_EDGE / edge), maxOf(1, whole.height * COVER_EDGE / edge))
    drawn = path to bitmap
    return bitmap
  }

  private fun open(): PendingIntent =
    PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)

  private fun notification(now: Now): Notification {
    val stop = PendingIntent.getService(this, 1, Intent(this, PlaybackService::class.java).setAction(STOP), PendingIntent.FLAG_IMMUTABLE)
    return Notification.Builder(this, CHANNEL)
      .setSmallIcon(R.drawable.ic_stat_chorus)
      .setContentTitle(now.title)
      .setContentText(now.artist)
      .setSubText(now.on)
      .setLargeIcon(picture(now.cover))
      .setContentIntent(open())
      .setDeleteIntent(stop)
      .setOngoing(now.state == State.PLAYING)
      .setStyle(Notification.MediaStyle().setMediaSession(session.sessionToken))
      .build()
  }

  companion object {
    private const val CHANNEL = "playback"
    private const val NOTIFICATION = 1
    /** The longest side of the cover the system gets, in pixels. */
    private const val COVER_EDGE = 320
    /** One press of a volume button, in percent. */
    private const val VOLUME_STEP = 5
    private const val STOP = "org.chorus.android.STOP"
    private const val CARRY_ON = "org.chorus.android.CARRY_ON"
    /** What a media browser starts from; every other key is the core's. */
    private const val ROOT = "root"
    private const val LAST = "last"
    /** A wake lock is never held longer than this without being taken again. */
    private const val HOLD_AT_MOST_MS = 4 * 60 * 60 * 1000L
    private const val LEAVE_AFTER_MS = 10 * 60 * 1000L
    /** Longer than the moment between two songs. */
    private const val ENDED_AFTER_MS = 15_000L
    private val MUSIC: AudioAttributes = AudioAttributes.Builder()
      .setUsage(AudioAttributes.USAGE_MEDIA)
      .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
      .build()
    private const val ACTIONS = PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE or
      PlaybackState.ACTION_SKIP_TO_NEXT or PlaybackState.ACTION_SKIP_TO_PREVIOUS or PlaybackState.ACTION_SEEK_TO or PlaybackState.ACTION_STOP or
      PlaybackState.ACTION_PLAY_FROM_MEDIA_ID or PlaybackState.ACTION_PLAY_FROM_SEARCH

    private var running: PlaybackService? = null
    private var latest = Now("Chorus", "", "", 0u, null, State.STOPPED, 0u, 100u, 100u, null)

    /** The session the app's own volume buttons act on. */
    val token = MutableStateFlow<MediaSession.Token?>(null)

    /** From the core, whenever what plays changes. The service starts the first time something plays. */
    fun hear(context: Context, now: Now) {
      ContextCompat.getMainExecutor(context).execute {
        latest = now
        val service = running
        service?.show(now)
        if (service?.held != true && now.state == State.PLAYING) start(context, null)
      }
    }

    /** The queue as it was left. */
    fun carryOn(context: Context) = start(context, CARRY_ON)

    /** The library has changed: a car that shows it reads it again. */
    fun changed(context: Context) = ContextCompat.getMainExecutor(context).execute {
      running?.let { service -> service.opened.forEach(service::notifyChildrenChanged) }
    }

    private fun start(context: Context, action: String?) {
      // Android refuses it to an app nobody looks at: the next news tries again.
      try {
        context.startForegroundService(Intent(context, PlaybackService::class.java).setAction(action))
      } catch (e: IllegalStateException) {
        note("no playback service now: $e")
      }
    }
  }
}
