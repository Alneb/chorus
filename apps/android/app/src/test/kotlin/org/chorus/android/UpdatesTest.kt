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

  @Test
  fun `a release is known by its address, with a v or without`() {
    val at = "https://github.com/Alneb/chorus/releases/tag/"
    assertEquals("0.0.30", versionAt(at + "v0.0.30"))
    assertEquals("1.0.0", versionAt(at + "1.0.0"))
    for (no in listOf("", at, "https://github.com/Alneb/chorus/releases", at + "nightly", at + "v1.0.0-beta")) assertNull(versionAt(no))
  }
}
