package org.chorus.android

import java.io.ByteArrayOutputStream
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream
import org.junit.Assert.assertEquals
import org.junit.Assert.assertThrows
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class UploadsTest {
  @get:Rule val folder = TemporaryFolder()

  private fun zip(vararg names: String) = ByteArrayOutputStream().also { out ->
    ZipOutputStream(out).use { zip ->
      for (name in names) {
        zip.putNextEntry(ZipEntry(name))
        if (!name.endsWith("/")) zip.write(name.toByteArray())
      }
    }
  }.toByteArray().inputStream()

  @Test fun lyricsGoBesideTheirSong() {
    assertEquals(listOf(2 to listOf(1), 0 to emptyList()), songsAmong(listOf("b.flac", "A.LRC", "a.mp3", "notes.txt")))
    assertEquals(emptyList<Pair<Int, List<Int>>>(), songsAmong(listOf("words.lrc")))
  }

  @Test fun anAlbumsFirstSongTakesItsCoverAndLog() {
    assertEquals(listOf(3 to listOf(1, 4, 2), 0 to emptyList()), albumAmong(listOf("2.flac", "1.lrc", "Cover.jpg", "1.flac", "rip.log", "back.jpg")))
    assertEquals(listOf(0 to emptyList<Int>()), albumAmong(listOf("1.flac", "a.png", "b.png")))
    assertEquals(emptyList<Pair<Int, List<Int>>>(), albumAmong(listOf("cover.jpg")))
  }

  @Test fun anArchiveIsUnpackedUnderNumbers() {
    val into = folder.newFolder()
    val all = unzipped(zip("A/", "A/1.flac", "../../2.mp3", "A/x.exe", "__MACOSX/1.flac", "A/.1.flac", "cover.jpg"), into) { Long.MAX_VALUE }
    assertEquals(listOf("A" to "1.flac", "" to "cover.jpg"), all.map { it.folder to it.name })
    assertEquals(listOf("A/1.flac", "cover.jpg"), all.map { it.file.readText() })
    assertEquals(setOf("0", "1"), into.list()?.toSet())
  }

  @Test fun anArchiveTooLargeForThePhoneStops() {
    assertThrows(NoRoom::class.java) { unzipped(zip("1.flac"), folder.newFolder()) { 3 } }
  }

  @Test fun whatWaitsIsReadBackAsItWas() {
    val songs = listOf(listOf(Noted("content://a/1%20b", "Bäck & \n forth.flac", 7), Noted("file:///x y", "a.lrc", 1)), listOf(Noted("content://a/2", "2.mp3", 9)))
    val file = folder.root.resolve("uploads")
    Waiting(file).write(songs)
    assertEquals(songs, Waiting(file).read())
    assertEquals(songs.take(1), readBack(written(songs).dropLast(2)))
    Waiting(file).write(emptyList())
    assertEquals(emptyList<List<Noted>>(), Waiting(file).read())
  }
}
