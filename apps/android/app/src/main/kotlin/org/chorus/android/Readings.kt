package org.chorus.android

import androidx.compose.runtime.mutableStateMapOf
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import uniffi.chorus.Trouble

/** Names of other scripts in Latin letters. Asked once for each, everything a screen needs in one request. */
class Readings(private val ask: suspend (List<String>) -> List<String?>) {
  private val known = mutableStateMapOf<String, String>()
  private val asked = HashSet<String>()
  private val waiting = ArrayList<String>()

  /** `null` until it is known, and for a name in Latin letters. */
  fun of(text: String, scope: CoroutineScope): String? {
    // Most names: nothing to look up at all.
    if (text.all { it < LATIN }) return null
    known[text]?.let { return it }
    synchronized(this) {
      if (!asked.add(text)) return null
      waiting += text
      if (waiting.size > 1) return null
    }
    scope.launch {
      delay(TOGETHER_MS)
      val all = synchronized(this@Readings) { waiting.toList().also { waiting.clear() } }
      try {
        all.zip(ask(all)).forEach { (name, latin) -> if (latin != null) known[name] = latin }
      } catch (e: Trouble) {
        // Offline: asked again the next time the name is shown.
        synchronized(this@Readings) { asked -= all.toSet() }
        note("no readings: ${e.said()}")
      }
    }
    return null
  }

  /** Another person's server may read them another way. */
  fun clear() {
    synchronized(this) { asked.clear() }
    known.clear()
  }

  private companion object {
    /** The end of Latin Extended-B: letters after it may be of another script; the core knows which. */
    const val LATIN = '\u0250'
    const val TOGETHER_MS = 40L
  }
}
