package org.chorus.android

import org.chorus.android.ui.grown
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.chorus.Listed
import uniffi.chorus.Streams

class SoughtTest {
  private val had = Sought("dover", streams = Streams(emptyList(), emptyList(), emptyList(), false, 1u, "", true))

  @Test
  fun `the answers stay with their words, and are not shown for others`() {
    assertEquals(had, had.of(" dover "))
    assertNull(had.of("dove").streams)
    assertEquals("dove", had.of("dove").words)
  }

  @Test
  fun `a row stays where it stands when a slower service answers`() {
    fun songs(vararg titles: String) = Streams(emptyList(), emptyList(), titles.map { Listed(it, "", null, 0uL, null, false, null, "", null) }, false, 1u, "", true)
    val got = grown(songs("one", "two"), songs("late", "two", "one"))
    assertEquals(listOf("one", "two", "late"), got.songs.map { it.title })
    assertEquals(listOf("late"), grown(null, songs("late")).songs.map { it.title })
  }
}
