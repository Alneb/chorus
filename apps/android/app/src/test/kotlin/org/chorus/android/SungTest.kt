package org.chorus.android

import org.chorus.android.ui.sooner
import org.chorus.android.ui.sung
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.chorus.Sung
import uniffi.chorus.Version
import uniffi.chorus.Words

class SungTest {
  private val lines = listOf(Sung("One", 1000u, 1200u), Sung("Two", 4000u, 4200u), Sung("Three", 8000u, 8200u))

  @Test fun theLastLineThatBeganIsTheOneSung() {
    assertEquals(listOf(-1, 0, 0, 1, 2), listOf(0L, 1000L, 3999L, 4000L, 60_000L).map { sung(lines, it) })
  }

  @Test fun wordsWithoutTimesFollowNothing() = assertEquals(-1, sung(listOf(Sung("One", null, null)), 5000))

  @Test fun twoPressesMoveTheLinesTwice() {
    val words = Words(false, lines, emptyList(), listOf(Version("a", "Original", 0, false), Version("b", "Translation", 500, false)))
    val moved = sooner(sooner(words, 1000), 1000)
    assertEquals(listOf<ULong?>(0u, 2000u, 6000u), moved.lines.map { it.fromMs })
    assertEquals(listOf<ULong?>(0u, 2200u, 6200u), moved.lines.map { it.seekMs })
    assertEquals(listOf(2000L, 500L), moved.versions.map { it.movedMs })
  }
}
