package org.chorus.android

import org.chorus.android.ui.spokenTime
import org.chorus.android.ui.toldPlace
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class PositionTest {
  @Test fun timesAreSaidInWords() {
    assertEquals("0 seconds", spokenTime(900))
    assertEquals("1 minute 20 seconds", spokenTime(80_000))
    assertEquals("3 minutes", spokenTime(180_500))
    assertEquals("1 hour 1 second", spokenTime(3_601_000))
  }

  @Test fun thePlaceIsToldInSteps() {
    val length = 300_000L
    assertEquals(20_000L, toldPlace(24_900, length))
    assertEquals(30_000L, toldPlace(25_100, length))
    assertEquals(length, toldPlace(length, length))
    assertEquals(0L, toldPlace(5_000, 0))
  }

  @Test fun aStepForwardAlwaysMovesOn() {
    for (length in listOf(30_000L, 100_000L, 1_234_567L)) {
      var at = 0L
      repeat(20) {
        // A reader adds a twentieth to what it was told; the core may come out a little before it.
        val next = (toldPlace(at, length) + length / 20 - 3).coerceAtMost(length)
        assertTrue("$at of $length", toldPlace(next, length) > toldPlace(at, length) || next >= length - length / 20)
        at = next
      }
    }
  }
}
