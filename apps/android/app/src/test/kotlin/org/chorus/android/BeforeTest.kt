package org.chorus.android

import org.chorus.android.ui.before
import org.junit.Assert.assertEquals
import org.junit.Test

class BeforeTest {
  @Test fun aMovedSongStandsBeforeTheOneAfterIt() = assertEquals("c", before(listOf("a", "b", "c"), "b"))

  @Test fun theLastGoesToTheEnd() = assertEquals(null, before(listOf("a", "b", "c"), "c"))
}
