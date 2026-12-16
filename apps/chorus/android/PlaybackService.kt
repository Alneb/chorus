package org.chorus.app

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.Intent
import android.content.pm.ServiceInfo
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.media.AudioAttributes
import android.media.MediaMetadata
import android.media.VolumeProvider
import android.media.session.MediaSession
import android.media.session.PlaybackState
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.os.Process
import android.os.SystemClock

/**
 * Holds the process while the core plays (Android may suspend the page, not this), and is the
 * phone's media session: the lock screen, the notification, headset buttons and Bluetooth
 * controls all reach the core through [Native.control].
 */
class PlaybackService : Service() {
  data class Showing(
    val title: String,
    val artist: String,
    val album: String,
    /** A picture file of this app. */
    val cover: String?,
    /** A song is on the player here, playing or paused. */
    val loaded: Boolean,
    val playing: Boolean,
    val positionMs: Long,
    val durationMs: Long,
    /** The device that plays, when it is another one. */
    val on: String?,
    /** That device's volume, 0 to 100. */
    val volume: Int,
  )

  /** The phone's volume buttons while another device plays: they are that device's. */
  private class RemoteVolume(now: Int) : VolumeProvider(VOLUME_CONTROL_ABSOLUTE, 100, now) {
    override fun onSetVolumeTo(volume: Int) = set(volume)
    override fun onAdjustVolume(direction: Int) {
      if (direction != 0) set(currentVolume + direction * VOLUME_STEP)
    }

    private fun set(to: Int) {
      currentVolume = to.coerceIn(0, 100)
      Native.control("volume", currentVolume.toLong())
    }
  }

  private var remote: RemoteVolume? = null

  private fun route(s: Showing) {
    if (s.on == null) {
      if (remote != null) session.setPlaybackToLocal(AudioAttributes.Builder().setUsage(AudioAttributes.USAGE_MEDIA).build())
      remote = null
    } else {
      val there = remote ?: RemoteVolume(s.volume).also { remote = it; session.setPlaybackToRemote(it) }
      if (there.currentVolume != s.volume) there.currentVolume = s.volume
    }
  }

  private lateinit var session: MediaSession
  private lateinit var awake: PowerManager.WakeLock
  private lateinit var wifi: WifiManager.WifiLock

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    super.onCreate()
    val channel = NotificationChannel(CHANNEL, "Playback", NotificationManager.IMPORTANCE_LOW)
    getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    session = MediaSession(this, "chorus").apply {
      setCallback(object : MediaSession.Callback() {
        override fun onPlay() = Native.control("play", 0)
        override fun onPause() = Native.control("pause", 0)
        override fun onSkipToNext() = Native.control("next", 0)
        override fun onSkipToPrevious() = Native.control("previous", 0)
        override fun onSeekTo(pos: Long) = Native.control("seek", pos)
        override fun onStop() = Native.control("stop", 0)
      })
      isActive = true
    }
    val first = latest ?: Showing("Chorus", "", "", null, true, true, 0, 0, null, 0)
    if (Build.VERSION.SDK_INT >= 29) {
      startForeground(NOTIFICATION, notification(first), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
    } else {
      startForeground(NOTIFICATION, notification(first))
    }
    awake = getSystemService(PowerManager::class.java).newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "chorus:playback")
    val mode = if (Build.VERSION.SDK_INT >= 29) WifiManager.WIFI_MODE_FULL_LOW_LATENCY else WifiManager.WIFI_MODE_FULL_HIGH_PERF
    wifi = applicationContext.getSystemService(WifiManager::class.java).createWifiLock(mode, "chorus:playback")
    running = this
    show(first)
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (intent?.action == STOP) {
      // Dismissed here: another device plays on.
      if (latest?.on == null) Native.control("pause", 0)
      stopSelf()
    }
    return START_NOT_STICKY
  }

  /** What the core says plays: the session, the notification and the locks follow it. */
  @Synchronized
  fun show(s: Showing) {
    route(s)
    val metadata = MediaMetadata.Builder()
      .putString(MediaMetadata.METADATA_KEY_TITLE, s.title)
      .putString(MediaMetadata.METADATA_KEY_ARTIST, s.artist)
      .putString(MediaMetadata.METADATA_KEY_ALBUM, s.album)
      .putLong(MediaMetadata.METADATA_KEY_DURATION, s.durationMs)
    picture(s.cover)?.let { metadata.putBitmap(MediaMetadata.METADATA_KEY_ALBUM_ART, it) }
    session.setMetadata(metadata.build())
    val state = when {
      s.playing -> PlaybackState.STATE_PLAYING
      s.loaded -> PlaybackState.STATE_PAUSED
      else -> PlaybackState.STATE_STOPPED
    }
    session.setPlaybackState(
      PlaybackState.Builder()
        .setActions(
          PlaybackState.ACTION_PLAY or PlaybackState.ACTION_PAUSE or PlaybackState.ACTION_PLAY_PAUSE or
            PlaybackState.ACTION_SKIP_TO_NEXT or PlaybackState.ACTION_SKIP_TO_PREVIOUS or
            PlaybackState.ACTION_SEEK_TO or PlaybackState.ACTION_STOP,
        )
        .setState(state, s.positionMs, if (s.playing) 1f else 0f, SystemClock.elapsedRealtime())
        .build(),
    )
    getSystemService(NotificationManager::class.java).notify(NOTIFICATION, notification(s))
    // Locks only while playing here, so a paused phone, or a remote control, sleeps.
    if (s.playing && s.on == null) {
      if (!awake.isHeld) awake.acquire(HOLD_AT_MOST_MS)
      if (!wifi.isHeld) wifi.acquire()
    } else {
      if (awake.isHeld) awake.release()
      if (wifi.isHeld) wifi.release()
    }
  }

  override fun onTaskRemoved(rootIntent: Intent?) {
    // Swiped away while paused: nothing left to hold the process for.
    if (latest?.playing != true) stopSelf()
  }

  override fun onDestroy() {
    running = null
    session.release()
    if (awake.isHeld) awake.release()
    if (wifi.isHeld) wifi.release()
    super.onDestroy()
    Process.killProcess(Process.myPid())
  }

  private var drawn: Pair<String, Bitmap>? = null

  /** The cover, small enough to hand to the system (it goes through a 1 MB parcel). */
  private fun picture(path: String?): Bitmap? {
    if (path == null) return null
    drawn?.let { if (it.first == path) return it.second }
    val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeFile(path, size)
    val options = BitmapFactory.Options()
    options.inSampleSize = maxOf(1, Integer.highestOneBit(maxOf(1, maxOf(size.outWidth, size.outHeight) / COVER_EDGE)))
    val whole = BitmapFactory.decodeFile(path, options) ?: return null
    val edge = maxOf(whole.width, whole.height)
    val bitmap = if (edge <= COVER_EDGE) whole else
      Bitmap.createScaledBitmap(whole, maxOf(1, whole.width * COVER_EDGE / edge), maxOf(1, whole.height * COVER_EDGE / edge), true)
    drawn = path to bitmap
    return bitmap
  }

  private fun notification(s: Showing): Notification {
    val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
    val stop = PendingIntent.getService(this, 1, Intent(this, PlaybackService::class.java).setAction(STOP), PendingIntent.FLAG_IMMUTABLE)
    return Notification.Builder(this, CHANNEL)
      .setSmallIcon(R.drawable.ic_stat_chorus)
      .setContentTitle(s.title)
      .setContentText(s.artist)
      .setSubText(s.on)
      .setLargeIcon(picture(s.cover))
      .setContentIntent(open)
      .setDeleteIntent(stop)
      .setOngoing(s.playing)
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
    private const val STOP = "org.chorus.app.STOP"
    /** A wake lock is never held longer than this without being taken again. */
    private const val HOLD_AT_MOST_MS = 4 * 60 * 60 * 1000L

    @Volatile var running: PlaybackService? = null
    @Volatile var latest: Showing? = null
  }
}
