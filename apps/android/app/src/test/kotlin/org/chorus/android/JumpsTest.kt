package org.chorus.android

import org.chorus.android.ui.Jump
import org.chorus.android.ui.jumps
import org.chorus.android.ui.letterAt
import org.chorus.android.ui.letterTo
import org.junit.Assert.assertEquals
import org.junit.Test

class JumpsTest {
  @Test
  fun aLetterGoesToItsFirstRow() {
    val letters = List(10) { "A" } + List(5) { "B" } + List(10) { "S" } + "A"
    assertEquals(listOf(Jump("A", 0), Jump("B", 10), Jump("S", 15)), jumps(letters))
  }

  @Test
  fun aShortListOrOneNotSortedByNameHasNone() {
    assertEquals(emptyList<Jump>(), jumps(listOf("A", "B", "C")))
    assertEquals(emptyList<Jump>(), jumps(List(100) { "" }))
  }

  @Test
  fun theLetterIsTheOneTheListStandsAt() {
    val jumps = listOf(Jump("A", 2), Jump("B", 10), Jump("S", 15))
    assertEquals(listOf(0, 0, 0, 1, 1, 2), listOf(-1, 0, 9, 10, 14, 99).map { letterAt(jumps, it) })
  }

  @Test
  fun aScreenReaderGoesLetterByLetter() {
    assertEquals(4, letterTo(3, 4f, 9))
    assertEquals(2, letterTo(3, 2f, 9))
    // Of two letters it asks for a twentieth of the way.
    assertEquals(1, letterTo(0, 0.05f, 1))
    assertEquals(0, letterTo(1, 0.95f, 1))
    assertEquals(3, letterTo(3, 3f, 9))
    assertEquals(9, letterTo(9, 12f, 9))
  }
}
