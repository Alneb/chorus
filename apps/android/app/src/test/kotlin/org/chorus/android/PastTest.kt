package org.chorus.android

import org.chorus.android.ui.of
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.chorus.Listen

class PastTest {
  private fun past(vararg at: Long) = Past(at.map { Listen(id = "$it", atMs = it, title = "One", artist = "", album = "", song = null, guess = false, key = "", late = null, how = null) }, read = true)
  private fun Past.times() = listens.map { it.atMs }

  @Test fun whatWasReadFurtherDownStaysUnderTheNewestPage() =
    assertEquals(listOf(9L, 8, 7, 5, 3), past(8, 7, 5, 3).under(past(9, 8, 7)).times())

  @Test fun whatIsGoneFromTheNewestPageGoes() = assertEquals(listOf(9L, 7, 5), past(9, 8, 7, 5).under(past(9, 7)).times())

  @Test fun withoutAnAnswerTheListStays() {
    val kept = past(8, 7).under(Past(read = true, problem = "No answer"))
    assertEquals(listOf(8L, 7), kept.times())
    assertEquals("No answer", kept.problem)
  }

  @Test fun onlyTheListensWithTheseWordsFollowWhatIsSaid() {
    val listen = Listen(id = "1", atMs = 1, title = "One", artist = "", album = "Heard on", song = null, guess = true, key = "one", late = null, how = null)
    assertEquals(listen, listen.of("two", null, false))
    val said = listen.of("one", null, false)
    assertTrue(!said.guess)
    assertEquals("Heard on", said.album)
  }
}
