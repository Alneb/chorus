package org.chorus.android

import org.chorus.android.ui.Drop
import org.chorus.android.ui.QueueLine
import org.chorus.android.ui.clock
import org.chorus.android.ui.dropped
import org.chorus.android.ui.firstPlace
import org.chorus.android.ui.queueLines
import org.chorus.android.ui.stepped
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.chorus.Own
import uniffi.chorus.Part
import uniffi.chorus.Queued
import uniffi.chorus.Song

class DroppedTest {
  private fun song(n: Int) = Song("$n", "Song $n", "Someone", "Album", null, null, null, null, 1000u, false, false, null, Own.NO, false, null, false, 0u, false, "", false)
  private fun queue(vararg parts: Pair<Int, Part>) = queueLines(parts.map { (n, part) -> Queued(n.toULong(), part, song(n)) })
  private fun List<QueueLine>.moved(from: Int, to: Int) = toMutableList().apply { add(to, removeAt(from)) }

  // Played 1 | Now 2 | Next 3 | From 4 5
  private val all = queue(1 to Part.PLAYED, 2 to Part.NOW, 3 to Part.NEXT, 4 to Part.FROM, 5 to Part.FROM)

  @Test fun headingsStandOverEachPart() {
    assertEquals(listOf("head PLAYED", "1", "head NOW", "2", "head NEXT", "3", "head FROM", "4", "5"), all.map { it.key })
    assertEquals(4, firstPlace(all))
  }

  @Test fun beneathASongItFollowsIt() = assertEquals(Drop(5u, 3u, true), dropped(all.moved(8, 6), 6))

  @Test fun underAHeadingItComesFirst() = assertEquals(Drop(3u, 4u, false), dropped(all.moved(5, 6), 6))

  @Test fun rightAfterWhatPlaysItIsFirstOfTheNextPart() = assertEquals(Drop(5u, 3u, false), dropped(all.moved(8, 4), 4))

  @Test fun aloneItFollowsWhatPlays() {
    val two = queue(2 to Part.NOW, 4 to Part.FROM)
    assertEquals(Drop(4u, 2u, true), dropped(two.moved(3, 2), 2))
  }

  @Test fun aStepGoesOverAHeadingAndEndsWhereTheListDoes() {
    assertEquals(Drop(4u, 3u, true), stepped(all, 7, -1))
    assertEquals(Drop(3u, 4u, false), stepped(all, 5, 1))
    assertEquals(null, stepped(all, 5, -1))
    assertEquals(null, stepped(all, 8, 1))
    assertEquals(listOf(listOf(2, 1), null, null), listOf(listOf(1, 2).stepped(1, -1), listOf(1, 2).stepped(0, -1), listOf(1, 2).stepped(1, 1)))
  }

  @Test fun clocks() = assertEquals(listOf("0:00", "1:23", "1:02:03"), listOf(0L, 83_999L, 3_723_000L).map(::clock))
}
