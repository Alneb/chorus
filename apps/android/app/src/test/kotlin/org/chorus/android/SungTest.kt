package org.chorus.android

import org.chorus.android.ui.sung
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.chorus.Sung

class SungTest {
  private val lines = listOf(Sung("One", 1000u, 1200u), Sung("Two", 4000u, 4200u), Sung("Three", 8000u, 8200u))

  @Test fun theLastLineThatBeganIsTheOneSung() {
    assertEquals(listOf(-1, 0, 0, 1, 2), listOf(0L, 1000L, 3999L, 4000L, 60_000L).map { sung(lines, it) })
  }

  @Test fun wordsWithoutTimesFollowNothing() = assertEquals(-1, sung(listOf(Sung("One", null, null)), 5000))
}
