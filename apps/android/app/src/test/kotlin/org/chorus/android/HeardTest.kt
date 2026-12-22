package org.chorus.android

import java.time.LocalDate
import java.time.LocalDateTime
import org.chorus.android.ui.ago
import org.chorus.android.ui.dayName
import org.chorus.android.ui.greeting
import org.chorus.android.ui.moved
import org.chorus.android.ui.recapMonths
import org.chorus.android.ui.recapYears
import org.chorus.android.ui.staves
import org.junit.Assert.assertEquals
import org.junit.Test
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
