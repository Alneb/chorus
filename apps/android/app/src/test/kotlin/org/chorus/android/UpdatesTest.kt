package org.chorus.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class UpdatesTest {
  @Test
  fun `the checksum is the one of this very file`() {
    val sums = "aa11  chorus-kotlin.apk.old\nbb22  chorus.apk\ncc33  chorus-kotlin.apk\n"
    assertEquals("cc33", sumOf(sums, "chorus-kotlin.apk"))
    assertNull(sumOf(sums, "chorus"))
    assertNull(sumOf("", "chorus-kotlin.apk"))
  }
}
