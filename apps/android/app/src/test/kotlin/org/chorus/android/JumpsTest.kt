package org.chorus.android

import org.chorus.android.ui.Jump
import org.chorus.android.ui.jumps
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
}
