package org.chorus.android

import org.chorus.android.ui.Header
import org.chorus.android.ui.gateOf
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class GateTest {
  private fun header(name: String, value: String) = Header().also { it.name = name; it.value = value }

  @Test fun typedHeadersAndTheLoginPagesGoTogether() {
    assertNull(gateOf(listOf(header(" ", ""))))
    assertEquals("X-Token: t\nX-Other: 1", gateOf(listOf(header("X-Token:", " t "), header("", "")), "X-Other: 1"))
  }
}
