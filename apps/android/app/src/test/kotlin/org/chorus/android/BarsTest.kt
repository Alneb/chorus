package org.chorus.android

import org.chorus.android.ui.Stave
import org.chorus.android.ui.marked
import org.junit.Assert.assertEquals
import org.junit.Test

class BarsTest {
  private fun bars(n: Int, words: (Int) -> Boolean) = List(n) { Stave(if (words(it)) "word" else "", "", 1) }

  @Test fun everyWeekOfAMonthIsNamed() = assertEquals(listOf(1, 8, 15, 22), marked(bars(30) { it % 7 == 1 && it < 28 }))

  @Test fun aWordAtTheEdgeIsLeftOut() = assertEquals(listOf(0, 7, 14, 21), marked(bars(30) { it % 7 == 0 }))

  @Test fun ofManyYearsOnlySomeAreNamed() = assertEquals(listOf(0, 36, 72, 108, 144, 180), marked(bars(240) { it % 12 == 0 }))
}
