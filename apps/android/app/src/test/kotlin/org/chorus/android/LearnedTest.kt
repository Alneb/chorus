package org.chorus.android

import kotlin.math.hypot
import org.chorus.android.ui.Leaning
import org.chorus.android.ui.along
import org.chorus.android.ui.leaningField
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

class LearnedTest {
  @Test fun nobodyStandsOnAnotherAndWhoIsLikedMoreStandsHigher() {
    val all = List(144) { Leaning(if (it < 60) -1f else if (it < 130) 0.5f else 2f, if (it % 40 == 0) 46 else 1) }
    val (spots, high) = leaningField(all, 360f, 400f)
    assertEquals(144, spots.size)
    spots.forEachIndexed { i, a ->
      assertTrue("in the field", a.x >= a.r - 1 && a.x <= 361 - a.r && a.y >= a.r - 1 && a.y <= high - a.r + 1)
      for (b in spots.drop(i + 1)) assertTrue(hypot(a.x - b.x, a.y - b.y) >= a.r + b.r)
    }
    val (less, some, more) = listOf(0..59, 60..129, 130..143).map { r -> spots.slice(r).map { it.y }.average() }
    assertTrue("$more $some $less", more < some && some < less)
  }

  @Test fun theMiddleIsNeitherMoreNorLess() = assertEquals(listOf(0f, 0.5f, 1f), listOf(-3f, 0f, 2f).map(::along))

  @Test fun aPageOfNoSizeYetHasNobody() = assertEquals(0, leaningField(listOf(Leaning(1f, 1)), 0f, 400f).first.size)
}
