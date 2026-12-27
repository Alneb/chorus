package org.chorus.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

private const val HOUR = 60 * 60_000L

class SuggestingTest {
  private val suggesting = Suggesting()

  @Test fun aReportIsSuggestedSeldomAndNeverTwiceAboutOneThing() {
    assertTrue(suggesting.may("a", 0))
    assertFalse("a minute later", suggesting.may("b", 60_000))
    assertFalse("they saw it", suggesting.may("a", HOUR))
  }

  @Test fun threeAreEnough() = assertEquals(listOf(true, true, true, false), (0L..3L).map { suggesting.may("$it", it * HOUR) })
}
