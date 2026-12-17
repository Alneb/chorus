package org.chorus.app

import android.content.Context
import android.content.Intent
import android.net.ConnectivityManager
import android.net.Network
import android.util.Log

/**
 * The bridge between the playback service and the Rust core (src/android.rs). The page plays no
 * part: Android may suspend it while the music goes on.
 */
object Native {
  /** Set by MainActivity: where the service is started from. */
  @Volatile var context: Context? = null

  private var listening = false

  /** The core hears of every change of network: it asks for the server at once instead of waiting for silence. */
  fun followNetwork(context: Context) {
    if (listening) return
    listening = true
    val networks = context.getSystemService(ConnectivityManager::class.java) ?: return
    networks.registerDefaultNetworkCallback(object : ConnectivityManager.NetworkCallback() {
      override fun onAvailable(network: Network) = control("network", 1)
      override fun onLost(network: Network) = control("network", 0)
    })
  }

  /** Once, at launch: Rust keeps this class to call `nowPlaying` on. */
  @JvmStatic external fun ready()

  /** A media button: play, pause, next, previous, seek (to `value` ms), stop, volume (to `value` percent); or `network`. */
  @JvmStatic external fun control(action: String, value: Long)

  /**
   * From Rust whenever what plays changes. Starts the service the first time something plays.
   * `cover`: a file of this app, when there is one. `state`: 0 nothing here, 1 paused, 2 playing.
   * `on`: the device that plays, when it is another one; `volume` is its volume then.
   */
  @JvmStatic
  fun nowPlaying(title: String, artist: String, album: String, cover: String?, state: Int, positionMs: Long, durationMs: Long, on: String?, volume: Int) {
    val playing = state == 2
    val news = PlaybackService.Showing(title, artist, album, cover, state != 0, playing, positionMs, durationMs, on, volume)
    PlaybackService.latest = news
    val service = PlaybackService.running
    if (service != null) {
      service.show(news)
    } else if (playing) {
      // Android refuses it to an app nobody looks at: the next news tries again.
      try {
        context?.let { it.startForegroundService(Intent(it, PlaybackService::class.java)) }
      } catch (e: IllegalStateException) {
        Log.i("chorus", "no playback service now: $e")
      }
    }
  }
}
