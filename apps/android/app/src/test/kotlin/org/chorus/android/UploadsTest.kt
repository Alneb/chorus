package org.chorus.android

import org.junit.Assert.assertEquals
import org.junit.Test

class UploadsTest {
  @Test fun lyricsGoBesideTheirSong() {
    assertEquals(listOf(2 to listOf(1), 0 to emptyList()), songsAmong(listOf("b.flac", "A.LRC", "a.mp3", "notes.txt")))
    assertEquals(emptyList<Pair<Int, List<Int>>>(), songsAmong(listOf("words.lrc")))
  }
}
