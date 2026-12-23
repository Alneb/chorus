package org.chorus.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.chorus.Streams

class SoughtTest {
  private val had = Sought("dover", streams = Streams(emptyList(), emptyList(), emptyList(), false, "", true))

  @Test
  fun `the answers stay with their words, and are not shown for others`() {
    assertEquals(had, had.of(" dover "))
    assertNull(had.of("dove").streams)
    assertEquals("dove", had.of("dove").words)
  }
}
