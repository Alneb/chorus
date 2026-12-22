package org.chorus.android

import org.chorus.android.ui.Shelf
import org.chorus.android.ui.Shelves
import org.junit.Assert.assertEquals
import org.junit.Test

class ShelvesTest {
  @Test
  fun `the order and what is put away come back as they were`() {
    val kept = Shelves(listOf(Shelf.WEEK, Shelf.RECENT) + (Shelf.entries - Shelf.WEEK - Shelf.RECENT), setOf(Shelf.RECENT))
    assertEquals(kept, Shelves.of(kept.text()))
  }

  @Test
  fun `a shelf that came later is last and in sight, and one that is gone is left out`() {
    val read = Shelves.of("RANDOM,-GONE,-WEEK,RANDOM")
    assertEquals(listOf(Shelf.RANDOM, Shelf.WEEK), read.order.take(2))
    assertEquals(Shelf.entries.toSet(), read.order.toSet())
    assertEquals(Shelf.entries.size, read.order.size)
    assertEquals(setOf(Shelf.WEEK), read.away)
    assertEquals(Shelves(), Shelves.of(""))
  }
}
