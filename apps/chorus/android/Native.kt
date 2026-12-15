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

  /**
   * From Rust whenever what plays changes. Starts the service the first time something plays.
   * `cover`: a file of this app, when there is one. `state`: 0 nothing here, 1 paused, 2 playing.
   */
  @JvmStatic
  fun nowPlaying(title: String, artist: String, album: String, cover: String?, state: Int, positionMs: Long, durationMs: Long) {
    val playing = state == 2
    val news = PlaybackService.Showing(title, artist, album, cover, state != 0, playing, positionMs, durationMs)
    PlaybackService.latest = news
    val service = PlaybackService.running
    if (service != null) {
      service.show(news)
    } else if (playing) {
      context?.let { it.startForegroundService(Intent(it, PlaybackService::class.java)) }
    }
  }
}
