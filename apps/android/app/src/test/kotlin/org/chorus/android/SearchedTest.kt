package org.chorus.android

import org.chorus.android.ui.isLink
import org.chorus.android.ui.remembered
import org.chorus.android.ui.shared
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SearchedTest {
  @Test
  fun `the last search is first, once however it is written, and only a few are kept`() {
    assertEquals(listOf("Dover", "muse"), remembered(listOf("muse", "dover"), " Dover "))
    assertEquals(listOf("muse"), remembered(listOf("muse"), "  "))
    assertEquals(listOf("muse"), remembered(listOf("muse"), "https://youtu.be/tIOBLlehkpA"))
    assertEquals(listOf("j", "i", "h", "g", "f", "e", "d", "c"), ('a'..'j').fold(emptyList<String>()) { all, w -> remembered(all, "$w") })
  }

  @Test
  fun `a link is told from words`() {
    for (link in listOf(" https://youtu.be/tIOBLlehkpA", "http://x", "spotify:track:4uLU6hMCjMI75M1A2tKUQC")) assertTrue(link, isLink(link))
    for (words in listOf("say https://", "spotify", "spotify: a session: live")) assertFalse(words, isLink(words))
  }

  @Test
  fun `of a shared text the link is searched for, or else its words`() {
    assertEquals("https://youtu.be/tIOBLlehkpA?si=a", shared("Listen to this!\nhttps://youtu.be/tIOBLlehkpA?si=a\nSent from a phone"))
    assertEquals("Radiohead Lucky", shared(" Radiohead\n Lucky "))
    assertEquals("", shared(" \n"))
  }
}
