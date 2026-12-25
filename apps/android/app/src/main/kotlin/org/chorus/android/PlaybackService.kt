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
import android.graphics.drawable.Icon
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
import android.view.KeyEvent
import androidx.core.app.PendingIntentCompat
import androidx.core.content.ContextCompat
import androidx.core.content.IntentCompat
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
        override fun onPlay() = begin { core.resumePlaying() }
        override fun onPlayFromMediaId(mediaId: String, extras: Bundle?) = begin { if (mediaId == LAST) core.resumePlaying() else core.carPlay(mediaId) }
        override fun onPlayFromSearch(query: String?, extras: Bundle?) = begin { core.playWords(query.orEmpty()) }
        override fun onPause() = quiet()
        override fun onSkipToNext() = core.next()
        override fun onSkipToPrevious() = core.previous()
        override fun onSeekTo(pos: Long) = core.seek(pos.coerceAtLeast(0).toULong())
        override fun onStop() = quiet()

        /**
         * Headphones ask for a pause by themselves: when they are taken off, or turn to another device. That is
         * for this phone's sound, never for another device's. The buttons of the lock screen don't come this way.
         */
        override fun onMediaButtonEvent(mediaButtonIntent: Intent): Boolean {
          val key = IntentCompat.getParcelableExtra(mediaButtonIntent, Intent.EXTRA_KEY_EVENT, KeyEvent::class.java)
          if (key == null || latest.on == null || key.keyCode !in PAUSES) return super.onMediaButtonEvent(mediaButtonIntent)
          if (key.action == KeyEvent.ACTION_DOWN) note("a headset asked to pause; ${latest.on} plays on")
          return true
        }
      })
      setSessionActivity(open())
      if (Build.VERSION.SDK_INT >= 31) setMediaButtonBroadcastReceiver(ComponentName(this@PlaybackService, ButtonReceiver::class.java))
      else buttonsBefore31(this)
    }
    sessionToken = session.sessionToken
    token.value = session.sessionToken
    awake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "chorus:playback")
    awake.setReferenceCounted(false) // Each song takes it anew, and its time starts again.
    @Suppress("DEPRECATION") // Its successor does nothing while the screen is off, and Android 14 puts that in its place by itself.
    val mode = WifiManager.WIFI_MODE_FULL_HIGH_PERF
    wifi = applicationContext.getSystemService(WifiManager::class.java).createWifiLock(mode, "chorus:playback")
    ContextCompat.registerReceiver(this, noisy, IntentFilter(AudioManager.ACTION_AUDIO_BECOMING_NOISY), ContextCompat.RECEIVER_NOT_EXPORTED)
    running = this
    show(latest)
  }

  /** Who hears a headset's button once the service has gone, before Android 12. The system writes the key into it. */
  @Suppress("DEPRECATION")
  private fun buttonsBefore31(session: MediaSession) {
    val pressed = Intent(Intent.ACTION_MEDIA_BUTTON).setClass(this, ButtonReceiver::class.java)
    session.setMediaButtonReceiver(PendingIntentCompat.getBroadcast(this, 3, pressed, 0, true))
  }

  /** Paused by the person: a call's end doesn't start it again. */
  private fun quiet() {
    focus.stays()
    core.pause()
  }

  /**
   * Play was pressed, maybe on the lock screen after a restart. Android lets the service come to the foreground only
   * for some seconds after the press: that doesn't wait for the login and the song.
   */
  private fun begin(work: suspend () -> Unit) {
    if (!held) start(this, null)
    ready(work)
  }

  /** What was asked for and still waits for the login. */
  private var asking = 0

  /** Do this once the stored login runs: a car or a headset may be what started the app. */
  private fun ready(work: suspend () -> Unit) {
    asking++
    scope.launch {
      try {
        ChorusApp.model.ready()
        work()
      } catch (e: Trouble) {
        note("asked from outside: ${e.said()}")
        ChorusApp.model.said.value = e.said()
      } finally {
        asking--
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
      if (latest.on == null) quiet()
      letGo()
      return START_NOT_STICKY
    }
    hold()
    show(latest)
    when (intent?.action) {
      TOGGLE -> if (latest.state == State.PLAYING) quiet() else asked { core.resumePlaying() }
      NEXT -> asked { core.next() }
      PREVIOUS -> asked { core.previous() }
      CARRY_ON -> asked { core.resumePlaying() }
      null -> if (latest.state != State.PLAYING) leaveLater(latest.state)
    }
    return START_NOT_STICKY
  }

  /** From outside, maybe with the app gone. */
  private fun asked(work: suspend () -> Unit) {
    ready(work)
    // Should nothing come of it. A paused song keeps its notification as long as after any pause.
    if (latest.state != State.PLAYING) leaveLater(latest.state)
  }

  // ---- the sound is asked for, and given back ----

  private val request: AudioFocusRequest by lazy {
    AudioFocusRequest.Builder(AudioManager.AUDIOFOCUS_GAIN)
      .setAudioAttributes(MUSIC)
      .setOnAudioFocusChangeListener({ change ->
        when (change) {
          // Android itself turns the music down under a spoken direction.
          AudioManager.AUDIOFOCUS_LOSS_TRANSIENT -> focus.takenForNow()
          AudioManager.AUDIOFOCUS_LOSS -> focus.taken()
          AudioManager.AUDIOFOCUS_GAIN -> focus.back()
        }
      }, main)
      .build()
  }
  private val focus: Focus = Focus(
    ask = { audio.requestAudioFocus(request) == AudioManager.AUDIOFOCUS_REQUEST_GRANTED },
    giveBack = { audio.abandonAudioFocusRequest(request) },
    pause = { core.interrupt() },
    resume = { core.goOn() },
  )

  /** The headphones went: nobody wants it on the loudspeaker. */
  private val noisy = object : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
      focus.stays()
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
    Pictures.small(now.cover)?.let { metadata.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, it) }
    session.setMetadata(metadata.build())
    val playing = now.state == State.PLAYING
    val state = when (now.state) {
      State.PLAYING -> if (now.waiting) PlaybackState.STATE_BUFFERING else PlaybackState.STATE_PLAYING
      State.PAUSED -> PlaybackState.STATE_PAUSED
      State.STOPPED -> PlaybackState.STATE_STOPPED
    }
    session.setPlaybackState(
      PlaybackState.Builder()
        .setActions(ACTIONS)
        .setState(state, now.positionMs.toLong(), if (playing && !now.waiting) now.speed.toFloat() / 100 else 0f, SystemClock.elapsedRealtime())
        .build(),
    )
    if (held) getSystemService(NotificationManager::class.java).notify(NOTIFICATION, notification(now))
    // The locks and the sound only while it plays here: a paused phone, or a remote control, sleeps.
    if (playsHere()) {
      awake.acquire(HOLD_AT_MOST_MS)
      if (!wifi.isHeld) wifi.acquire()
      if (!focus.heard(true)) ChorusApp.model.said.value = "Another app has the sound now, such as a call."
    } else {
      if (awake.isHeld) awake.release()
      if (wifi.isHeld) wifi.release()
      focus.heard(false)
      if (now.on != null) focus.stays()
    }
    // Forgotten on pause, the notification goes after a while; at the end of the queue, soon.
    if (shown?.state != now.state) {
      if (playing) main.removeCallbacks(leave) else leaveLater(now.state)
    }
    shown = now
  }

  /** The time until it leaves starts now. */
  private fun leaveLater(state: State) {
    main.removeCallbacks(leave)
    main.postDelayed(leave, if (state == State.STOPPED) ENDED_AFTER_MS else LEAVE_AFTER_MS)
  }

  private val leave = object : Runnable {
    override fun run() {
      // A long call: without the service nobody would hear that it is over.
      when {
        focus.waits -> main.postDelayed(this, LEAVE_AFTER_MS)
        asking > 0 -> main.postDelayed(this, ENDED_AFTER_MS)
        else -> letGo()
      }
    }
  }

  override fun onTaskRemoved(rootIntent: Intent?) {
    // Swiped away while paused: nothing left to hold the process for, unless a call's end brings the music back.
    if (latest.state != State.PLAYING && !focus.waits) letGo()
  }

  override fun onDestroy() {
    running = null
    token.value = null
    scope.cancel()
    main.removeCallbacksAndMessages(null)
    unregisterReceiver(noisy)
    focus.release()
    session.release()
    if (awake.isHeld) awake.release()
    if (wifi.isHeld) wifi.release()
    super.onDestroy()
  }

  private fun open(): PendingIntent =
    PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)

  private fun notification(now: Now): Notification {
    val stop = PendingIntent.getService(this, 1, Intent(this, PlaybackService::class.java).setAction(STOP), PendingIntent.FLAG_IMMUTABLE)
    val playing = now.state == State.PLAYING
    return Notification.Builder(this, CHANNEL)
      .setSmallIcon(R.drawable.ic_stat_chorus)
      .setContentTitle(now.title)
      .setContentText(now.artist)
      .setSubText(now.on)
      .setLargeIcon(Pictures.small(now.cover))
      .setContentIntent(open())
      .setDeleteIntent(stop)
      .setOngoing(playing)
      // Android 13 draws the session's buttons itself; before it only these are there, on the lock screen too.
      .addAction(button(R.drawable.widget_previous, R.string.previous, PREVIOUS))
      .addAction(button(if (playing) R.drawable.widget_pause else R.drawable.widget_play, if (playing) R.string.pause else R.string.play, TOGGLE))
      .addAction(button(R.drawable.widget_next, R.string.next, NEXT))
      .setStyle(Notification.MediaStyle().setMediaSession(session.sessionToken).setShowActionsInCompactView(0, 1, 2))
      .build()
  }

  private fun button(icon: Int, says: Int, action: String): Notification.Action =
    Notification.Action.Builder(Icon.createWithResource(this, icon), getString(says), asks(this, action)).build()

  companion object {
    private const val CHANNEL = "playback"
    private const val NOTIFICATION = 1
    /** One press of a volume button, in percent. */
    private const val VOLUME_STEP = 5
    private const val STOP = "org.chorus.android.STOP"
    private const val CARRY_ON = "org.chorus.android.CARRY_ON"
    const val TOGGLE = "org.chorus.android.TOGGLE"
    const val NEXT = "org.chorus.android.NEXT"
    const val PREVIOUS = "org.chorus.android.PREVIOUS"
    /** What a media browser starts from; every other key is the core's. */
    private const val ROOT = "root"
    private const val LAST = "last"
    /** A wake lock is never held longer than this without news of what plays. */
    private const val HOLD_AT_MOST_MS = 4 * 60 * 60 * 1000L
    private const val LEAVE_AFTER_MS = 10 * 60 * 1000L
    /** Longer than the moment between two songs. */
    private const val ENDED_AFTER_MS = 15_000L
    /** What headphones send without a press; a press while music plays is mostly the one key for both. */
    private val PAUSES = setOf(KeyEvent.KEYCODE_MEDIA_PAUSE, KeyEvent.KEYCODE_MEDIA_STOP)
    private val MUSIC: AudioAttributes = AudioAttributes.Builder()
      .setUsage(AudioAttributes.USAGE_MEDIA)
      .setContentType(AudioAttributes.CONTENT_TYPE_MUSIC)
      .build()
    private const val ACTIONS = PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE or
      PlaybackState.ACTION_SKIP_TO_NEXT or PlaybackState.ACTION_SKIP_TO_PREVIOUS or PlaybackState.ACTION_SEEK_TO or PlaybackState.ACTION_STOP or
      PlaybackState.ACTION_PLAY_FROM_MEDIA_ID or PlaybackState.ACTION_PLAY_FROM_SEARCH

    private var running: PlaybackService? = null
    var latest = Now("Chorus", "", "", 0u, null, State.STOPPED, false, 0u, 100u, 100u, null)
      private set

    /** The session the app's own volume buttons act on. */
    val token = MutableStateFlow<MediaSession.Token?>(null)

    /** From the core, whenever what plays changes. The service starts the first time something plays. */
    fun hear(context: Context, now: Now) {
      ContextCompat.getMainExecutor(context).execute {
        latest = now
        val service = running
        service?.show(now)
        Widget.tell(context, now)
        catchUp(context)
      }
    }

    /** What plays has its service: also what began while Android refused one, once the app is looked at. Main thread only. */
    fun catchUp(context: Context) {
      if (running?.held != true && latest.state == State.PLAYING) start(context, null)
    }

    /** A press of a button outside the app, which starts it when it is gone. */
    fun asks(context: Context, action: String): PendingIntent =
      PendingIntent.getForegroundService(context, 2, Intent(context, PlaybackService::class.java).setAction(action), PendingIntent.FLAG_IMMUTABLE)

    /** The queue as it was left. */
    fun carryOn(context: Context) = start(context, CARRY_ON)

    /** The library has changed: a car that shows it reads it again. */
    fun changed(context: Context) = ContextCompat.getMainExecutor(context).execute {
      running?.let { service -> service.opened.forEach(service::notifyChildrenChanged) }
    }

    private fun start(context: Context, action: String?) {
      // Android refuses it to an app nobody looks at: the next news tries again, and so does opening the app.
      try {
        context.startForegroundService(Intent(context, PlaybackService::class.java).setAction(action))
      } catch (e: IllegalStateException) {
        note("no playback service now: $e")
      }
    }
  }
}
