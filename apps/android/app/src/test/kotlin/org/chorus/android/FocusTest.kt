package org.chorus.android

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class FocusTest {
  private val did = mutableListOf<String>()
  private var free = true
  private val focus = Focus({ did += "ask"; free }, { did += "give back" }, { did += "pause" }, { did += "resume" })

  private fun after(what: () -> Unit): List<String> {
    did.clear()
    what()
    return did.toList()
  }

  @Test
  fun `asked for once while it plays, given back on a pause`() {
    assertEquals(listOf("ask"), after { focus.heard(true); focus.heard(true) })
    assertEquals(listOf("give back"), after { focus.heard(false); focus.heard(false) })
  }

  @Test
  fun `after a call the music goes on`() {
    focus.heard(true)
    assertFalse(focus.waits)
    assertEquals(listOf("pause"), after { focus.takenForNow(); focus.heard(true); focus.heard(false) })
    assertTrue(focus.waits)
    assertEquals(listOf("resume"), after { focus.back(); focus.heard(true) })
    assertFalse(focus.waits)
  }

  @Test
  fun `paused or unplugged during a call, it stays quiet`() {
    focus.heard(true)
    focus.takenForNow()
    focus.heard(false)
    assertEquals(listOf("give back"), after { focus.stays(); focus.back() })
    assertFalse(focus.waits)
  }

  @Test
  fun `started and paused by hand during a call, the call's end starts nothing`() {
    focus.heard(true)
    focus.takenForNow()
    focus.heard(false)
    assertEquals(listOf("ask", "give back"), after { focus.heard(true); focus.heard(false); focus.back() })
  }

  @Test
  fun `another app's sound isn't taken back by old news`() {
    focus.heard(true)
    assertEquals(listOf("pause"), after { focus.taken(); focus.heard(true); focus.heard(false); focus.back() })
    assertEquals(listOf("ask"), after { focus.heard(true) })
  }

  @Test
  fun `refused during a call, it doesn't play over it`() {
    free = false
    assertEquals(listOf("ask", "pause"), after { assertFalse(focus.heard(true)); focus.heard(true); focus.heard(false) })
    free = true
    assertTrue(focus.heard(true))
  }
}
