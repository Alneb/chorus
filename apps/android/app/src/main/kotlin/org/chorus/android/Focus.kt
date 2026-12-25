package org.chorus.android

/**
 * Who has the phone's sound: asked for while music plays here, given back when it stops, and what happens when a
 * call or another app takes it. Android's part is handed in, so this is tried without a phone. Main thread only.
 *
 * What plays is heard a moment after it was asked for: a pause isn't taken for done until the core says so.
 */
class Focus(
  private val ask: () -> Boolean,
  private val giveBack: () -> Unit,
  private val pause: () -> Unit,
  private val resume: () -> Unit,
) {
  /** Android gave it, and tells of changes. */
  private var held = false

  /** Paused by a call or another app that soon gives the sound back. */
  private var interrupted = false

  /** Asked to pause, and not yet heard that it did. */
  private var pausing = false
  private var playing = false

  /** The music goes on by itself once the sound is given back. */
  val waits get() = interrupted

  /** What plays now, on this phone. `false`: the sound was refused, and the music was paused again. */
  fun heard(plays: Boolean): Boolean {
    if (!plays) {
      playing = false
      pausing = false
      if (!interrupted) release()
      return true
    }
    // Old news: asking again now would take the sound from whom it was just given to.
    if (pausing) return true
    if (!playing && interrupted) {
      // Started by hand during the interruption: the sound has to be won again, and its end changes nothing.
      interrupted = false
      held = false
    }
    playing = true
    if (!held) held = ask()
    if (!held) stop()
    return held
  }

  /** Taken for a moment. */
  fun takenForNow() {
    if (!playing || pausing) return
    interrupted = true
    stop()
  }

  /** Taken for good. */
  fun taken() {
    held = false
    interrupted = false
    if (playing) stop()
  }

  /** It is back. */
  fun back() {
    if (!interrupted) return
    interrupted = false
    pausing = false
    resume()
  }

  /** The person paused, the headphones went, or another device plays on: nothing starts by itself any more. */
  fun stays() {
    interrupted = false
    if (!playing) release()
  }

  fun release() {
    if (held) giveBack()
    held = false
  }

  private fun stop() {
    pausing = true
    pause()
  }
}
