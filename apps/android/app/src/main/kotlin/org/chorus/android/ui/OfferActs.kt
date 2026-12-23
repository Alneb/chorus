package org.chorus.android.ui

import android.os.SystemClock
import kotlinx.coroutines.flow.update
import org.chorus.android.Model
import org.chorus.android.Offer
import org.chorus.android.said
import uniffi.chorus.Trouble

// What Discover offers.

/** Discover's shelves: they stay for a while, so that coming back finds them as they were. */
suspend fun Model.readOffer() {
  val had = offer.value
  val now = SystemClock.elapsedRealtime()
  if (had.shelves.isNotEmpty() && now - had.at < 30 * 60_000) return
  try {
    offer.value = Offer(core.discover(), read = true, at = now)
  } catch (e: Trouble) {
    offer.update { it.copy(problem = e.said()) }
  }
}

fun Model.dismiss(artist: String, on: Boolean) = attempt {
  core.dismiss(artist, on)
  offer.update { it.copy(gone = if (on) it.gone + artist else it.gone - artist) }
}
