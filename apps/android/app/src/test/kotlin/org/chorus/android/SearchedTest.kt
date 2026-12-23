package org.chorus.android

import org.chorus.android.ui.remembered
import org.junit.Assert.assertEquals
import org.junit.Test

class SearchedTest {
  @Test
  fun `the last search is first, once however it is written, and only a few are kept`() {
    assertEquals(listOf("Dover", "muse"), remembered(listOf("muse", "dover"), " Dover "))
    assertEquals(listOf("muse"), remembered(listOf("muse"), "  "))
    assertEquals(listOf("j", "i", "h", "g", "f", "e", "d", "c"), ('a'..'j').fold(emptyList<String>()) { all, w -> remembered(all, "$w") })
  }
}
