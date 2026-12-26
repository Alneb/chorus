package org.chorus.android

import org.chorus.android.ui.SongList
import org.chorus.android.ui.SongList.CONCERTS
import org.chorus.android.ui.SongList.HERE
import org.chorus.android.ui.SongList.MOST
import org.chorus.android.ui.SongList.POPULAR
import org.chorus.android.ui.albumsWord
import org.chorus.android.ui.everyAlbumSays
import org.chorus.android.ui.lacking
import org.chorus.android.ui.songLists
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.chorus.AllAlbums
import uniffi.chorus.Card
import uniffi.chorus.KnownAlbum
import uniffi.chorus.To

class ArtistPageTest {
  private fun lists(popular: Int?, failed: Boolean = false, most: Int = 9, here: Int = 4, away: Boolean = false): List<SongList> = songLists(popular, failed, most, here, away)

  @Test fun whatTheyAreKnownForComesFirstAlsoWhileItIsAskedFor() {
    assertEquals(listOf(POPULAR, MOST, HERE, CONCERTS), lists(10))
    assertEquals(listOf(POPULAR, MOST, HERE, CONCERTS), lists(null))
  }

  @Test fun aListThatOnlySaysWhyItIsEmptyDoesNotComeFirst() {
    assertEquals(listOf(MOST, HERE, POPULAR, CONCERTS), lists(0))
    assertEquals(listOf(HERE, POPULAR, CONCERTS), lists(null, failed = true, most = 2))
  }

  @Test fun withoutTheServerThereIsWhatThePhoneKnows() {
    assertEquals(listOf(HERE), lists(null, most = 0, away = true))
    assertEquals(listOf(POPULAR, MOST, HERE), lists(5, away = true))
    assertEquals(emptyList<SongList>(), lists(null, most = 0, here = 0, away = true))
  }

  private fun told(complete: Boolean, silent: String = "") = AllAlbums(emptyList(), complete, silent)

  @Test fun theWordUnderTheAlbumsSaysWhatIsMissingAndWhy() {
    assertNull(albumsWord(told(true), null, away = false))
    assertEquals("There may be more albums than these.", albumsWord(told(false), null, away = false))
    assertEquals("Their other albums can’t be looked up now. Nobody answered.", albumsWord(told(false, "Nobody answered."), null, away = false))
    assertEquals("Their other albums can’t be looked up now. The server is busy.", albumsWord(null, "The server is busy.", away = false))
    assertEquals("Looking for their other albums…", albumsWord(null, null, away = false))
    assertEquals("Their other albums are looked up once your server is reached.", albumsWord(null, "No connection.", away = true))
  }

  private fun album(title: String, kind: UInt, held: Boolean) = KnownAlbum(Card(To.Album(title), title, "", null, null), title, kind, held, null, null)

  @Test fun allTheirAlbumsAreThoseWithoutAFileButNoLiveOnes() {
    val all = listOf(album("Here", 0u, true), album("Album", 0u, false), album("Single", 1u, false), album("Live", 2u, false))
    assertEquals(listOf("Album", "Single"), lacking(all).map { it.at })
    assertEquals("1 song of the library that only streams, and 2 albums you don’t have, singles and EPs included", everyAlbumSays(1, 2))
    assertEquals("1 album you don’t have, singles and EPs included", everyAlbumSays(0, 1))
  }
}
