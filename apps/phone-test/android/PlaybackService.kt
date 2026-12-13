package org.chorus.phonetest

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.app.Service
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.ServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.IBinder
import android.os.PowerManager
import android.os.Process
import android.os.SystemClock
import java.io.File

/**
 * Holds the process while the core plays: Android may suspend the page, not this. It also notes
 * what the phone went through (screen, charger, deep sleep), to read beside the core's samples.
 */
class PlaybackService : Service() {
  private lateinit var awake: PowerManager.WakeLock
  private lateinit var wifi: WifiManager.WifiLock

  private val happenings = object : BroadcastReceiver() {
    override fun onReceive(context: Context, intent: Intent) {
      val idle = getSystemService(PowerManager::class.java).isDeviceIdleMode
      note((intent.action ?: "?").substringAfterLast('.') + if (idle) " (deep sleep)" else "")
    }
  }

  override fun onBind(intent: Intent?): IBinder? = null

  override fun onCreate() {
    super.onCreate()
    val channel = NotificationChannel("playback", "Playback", NotificationManager.IMPORTANCE_LOW)
    getSystemService(NotificationManager::class.java).createNotificationChannel(channel)
    if (Build.VERSION.SDK_INT >= 29) {
      startForeground(1, notification(), ServiceInfo.FOREGROUND_SERVICE_TYPE_MEDIA_PLAYBACK)
    } else {
      startForeground(1, notification())
    }
    awake = getSystemService(PowerManager::class.java)
      .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "chorus:playback").apply { acquire(3 * 60 * 60 * 1000L) }
    val mode = if (Build.VERSION.SDK_INT >= 29) WifiManager.WIFI_MODE_FULL_LOW_LATENCY else WifiManager.WIFI_MODE_FULL_HIGH_PERF
    wifi = applicationContext.getSystemService(WifiManager::class.java).createWifiLock(mode, "chorus:playback").apply { acquire() }
    val filter = IntentFilter().apply {
      addAction(Intent.ACTION_SCREEN_ON)
      addAction(Intent.ACTION_SCREEN_OFF)
      addAction(Intent.ACTION_POWER_CONNECTED)
      addAction(Intent.ACTION_POWER_DISCONNECTED)
      addAction(PowerManager.ACTION_DEVICE_IDLE_MODE_CHANGED)
      addAction(PowerManager.ACTION_POWER_SAVE_MODE_CHANGED)
    }
    registerReceiver(happenings, filter)
    note("service started, ${Build.MANUFACTURER} ${Build.MODEL}, Android ${Build.VERSION.RELEASE}")
  }

  override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
    if (intent?.action == STOP) {
      note("stopped from the notification")
      stopSelf()
    }
    return START_NOT_STICKY
  }

  override fun onTaskRemoved(rootIntent: Intent?) = note("app swiped away")

  override fun onDestroy() {
    note("service destroyed")
    unregisterReceiver(happenings)
    if (awake.isHeld) awake.release()
    if (wifi.isHeld) wifi.release()
    super.onDestroy()
    Process.killProcess(Process.myPid())
  }

  private fun notification(): Notification {
    val open = PendingIntent.getActivity(this, 0, Intent(this, MainActivity::class.java), PendingIntent.FLAG_IMMUTABLE)
    val stop = PendingIntent.getService(this, 1, Intent(this, PlaybackService::class.java).setAction(STOP), PendingIntent.FLAG_IMMUTABLE)
    return Notification.Builder(this, "playback")
      .setSmallIcon(android.R.drawable.ic_media_play)
      .setContentTitle("Chorus test")
      .setContentText("The core is playing")
      .setContentIntent(open)
      .setOngoing(true)
      .addAction(Notification.Action.Builder(null, "Stop", stop).build())
      .build()
  }

  private fun note(what: String) =
    File(filesDir, "events.log").appendText("${SystemClock.elapsedRealtime()} $what\n")

  companion object {
    private const val STOP = "org.chorus.phonetest.STOP"
  }
}
