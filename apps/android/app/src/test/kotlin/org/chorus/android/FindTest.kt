package org.chorus.android

import org.chorus.android.ui.hasWords
import org.chorus.android.ui.lasting
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.chorus.Own
import uniffi.chorus.Song

class FindTest {
  private val song = Song("1", "Canción de cuna", "Björk & Co", "Todo", null, null, null, null, 1000u, false, false, null, null, false, Own.NO, false, null, false, 0u, false, "", false, null, null)

  @Test fun everyWordCountsAndAccentsDont() {
    assertEquals(listOf(true, true, true, false), listOf("", "cancion bjork", "TODO cun", "cancion rock").map { hasWords(it, song) })
  }

  @Test fun howLongSongsLast() =
    assertEquals(listOf("under a minute", "4 min", "1 h", "1 h 20 min"), listOf(20_000L, 241_000L, 3_600_000L, 4_800_000L).map(::lasting))
}
