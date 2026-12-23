package org.chorus.android

import java.time.LocalDate
import java.time.LocalDateTime
import java.time.ZoneOffset
import org.chorus.android.ui.ago
import org.chorus.android.ui.dayName
import org.chorus.android.ui.greeting
import org.chorus.android.ui.moved
import org.chorus.android.ui.playedLine
import org.chorus.android.ui.recapMonths
import org.chorus.android.ui.recapYears
import org.chorus.android.ui.staves
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.chorus.PlayedTimes
import uniffi.chorus.Since
import uniffi.chorus.Statistics

class HeardTest {
  private val day = 86_400_000L

  @Test fun theTimeOfDayIsGreeted() {
    val said = listOf(4, 5, 12, 18).map { greeting(LocalDateTime.of(2026, 12, 21, it, 0)) }
    assertEquals(listOf("Monday night", "Monday morning", "Monday afternoon", "Monday evening"), said)
  }

  @Test fun aTimeAgoIsToldInTheUnitThatFits() =
    assertEquals(listOf("today", "1 day ago", "8 months ago", "2 years ago"), listOf(0L, 1, 250, 800).map { ago(it * day) })

  @Test fun howFarTheWordsWereMovedIsSaid() {
    assertEquals(listOf("Timing", "0.5 s sooner", "1.25 s later"), listOf(0L, 500L, -1250L).map(::moved))
  }

  @Test fun aRecapHasTheYearsAndMonthsThatHaveBegun() {
    assertEquals(listOf(2026, 2025, 2024), recapYears(2024, 2026))
    assertEquals(listOf(2026), recapYears(null, 2026))
    assertEquals(1..12, recapMonths(2025, LocalDate.of(2026, 2, 3)))
    assertEquals(1..2, recapMonths(2026, LocalDate.of(2026, 2, 3)))
  }

  @Test fun daysAreNamed() {
    val today = LocalDate.of(2026, 12, 22)
    val named = listOf(0L, 1, 8, 400).map { dayName(today.minusDays(it), today) }
    assertEquals(listOf("Today", "Yesterday", "Monday 14 December", "17 November 2025"), named)
  }

  @Test fun howOftenSomethingWasPlayedIsSaid() {
    val today = LocalDate.of(2026, 12, 23)
    val at = { d: LocalDate -> d.atTime(13, 0).toInstant(ZoneOffset.UTC).toEpochMilli() }
    val said = { n: Int, first: LocalDate, last: LocalDate -> playedLine(PlayedTimes(n.toUInt(), at(first), at(last)), today, ZoneOffset.UTC) }
    assertEquals("Not played yet", playedLine(PlayedTimes(0u, 0, 0), today, ZoneOffset.UTC))
    assertEquals("Played once, yesterday", said(1, today.minusDays(1), today.minusDays(1)))
    assertEquals("Played 3 times, all today", said(3, today, today))
    assertEquals("Played 1,234 times, first on 4 May 2019, last on 3 December", said(1234, LocalDate.of(2019, 5, 4), LocalDate.of(2026, 12, 3)))
  }

  private fun over(monthly: Boolean, vararg starts: String) = staves(
    Statistics(0u, 0u, 0u, "", monthly, starts.map { Since(it, 1u) }, emptyList(), emptyList(), emptyList(), emptyList(), 0u, emptyList()),
  )

  @Test fun someBarsHaveAWordUnderThem() {
    assertEquals(listOf("Mon", "Tue"), over(false, "2026-12-21", "2026-12-22").map { it.label })
    val month = over(false, *(20..28).map { "2026-12-$it" }.toTypedArray())
    assertEquals(listOf("", "21 Dec", "", "", "", "", "", "", "28 Dec"), month.map { it.label })
    assertEquals(listOf("", "2026"), over(true, "2025-12-01", "2026-01-01").map { it.label })
  }
}
