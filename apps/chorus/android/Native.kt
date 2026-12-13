package org.chorus.app

import android.content.Context
import android.content.Intent

/**
 * The bridge between the playback service and the Rust core (src/android.rs). The page plays no
 * part: Android may suspend it while the music goes on.
 */
object Native {
  /** Set by MainActivity: where the service is started from. */
  @Volatile var context: Context? = null

  /** Once, at launch: Rust keeps this class to call `nowPlaying` on. */
  @JvmStatic external fun ready()

  /** A media button: play, pause, next, previous, seek (to `value` ms), stop. */
  @JvmStatic external fun control(action: String, value: Long)

  /** From Rust whenever what plays changes. Starts the service the first time something plays. */
  @JvmStatic
  fun nowPlaying(title: String, artist: String, playing: Boolean, positionMs: Long, durationMs: Long) {
    val news = PlaybackService.Showing(title, artist, playing, positionMs, durationMs)
    PlaybackService.latest = news
    val service = PlaybackService.running
    if (service != null) {
      service.show(news)
    } else if (playing) {
      context?.let { it.startForegroundService(Intent(it, PlaybackService::class.java)) }
    }
  }
}
