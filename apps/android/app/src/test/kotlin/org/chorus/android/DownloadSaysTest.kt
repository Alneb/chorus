package org.chorus.android

import org.chorus.android.ui.arrivingSays
import org.chorus.android.ui.downloadSays
import org.chorus.android.ui.keepSays
import org.chorus.android.ui.serverShare
import org.chorus.android.ui.stands
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.chorus.Bandcamp

class DownloadSaysTest {
  @Test fun theButtonSaysWhereTheSongsAre() {
    assertEquals("Download", downloadSays(kept = false, here = 0, all = 9, coming = false, away = false))
    assertEquals("Downloading to the server", downloadSays(kept = false, here = 0, all = 9, coming = true, away = false))
    // The phone comes first: it is what the person holds.
    assertEquals("Downloading to this phone: 3 of 9", downloadSays(kept = true, here = 3, all = 9, coming = true, away = false))
    assertEquals("Kept on this phone", downloadSays(kept = true, here = 9, all = 9, coming = false, away = false))
  }

  /** The ring only turned, whatever came (2026-12-26). */
  @Test
  fun theRingOfAListFillsWithItsSongs() {
    assertEquals("Downloading to the server. Downloading, 40%", downloadSays(kept = false, here = 0, all = 4, coming = true, away = false, step = "Downloading, 40%"))
    assertEquals(null, serverShare(files = 0, all = 4, part = null))
    assertEquals(0.125f, serverShare(files = 0, all = 4, part = 0.5f))
    assertEquals(0.5f, serverShare(files = 2, all = 4, part = null))
    assertEquals(1f, serverShare(files = 4, all = 4, part = 1f))
  }

  @Test
  fun bandcampSaysHowItStands() {
    val mine = Bandcamp("somebody", false, 1L, null, 0u, false, emptyList())
    assertEquals("Not connected", stands(null))
    assertEquals("Connected as somebody", stands(mine))
    assertEquals("Connected as somebody, 3 to get", stands(mine.copy(left = 3u)))
    assertEquals("Connected as somebody, but nothing comes now", stands(mine.copy(trouble = "Nothing comes", left = 3u)))
  }

  @Test
  fun aPressIsAnsweredAtOnce() {
    assertEquals("Downloading to this phone: Bone Dry", keepSays("Bone Dry", on = true, here = false, away = false))
    assertEquals("Comes to this phone once your server answers: Bone Dry", keepSays("Bone Dry", on = true, here = false, away = true))
    assertEquals("Stays on this phone: Bone Dry", keepSays("Bone Dry", on = true, here = true, away = false))
    assertEquals("No longer kept on this phone: Bone Dry", keepSays("Bone Dry", on = false, here = true, away = false))
  }

  @Test
  fun itsEndIsSaidToo() {
    assertEquals("Downloading: 3 of 9", arrivingSays(3, 9, missed = 1, away = false))
    assertEquals("8 of 9 are here; 1 song couldn’t be downloaded", arrivingSays(8, 9, missed = 1, away = false))
    assertEquals("On this phone now: Bone Dry", arrivedSays("Bone Dry", 0))
    assertEquals("What you downloaded is on this phone now.", arrivedSays(SEVERAL, 0))
    assertEquals("2 songs couldn’t be downloaded. The others are on this phone.", arrivedSays(SEVERAL, 2))
  }

  @Test
  fun nothingDownloadsWithoutTheServer() {
    assertEquals("Waiting for your server: 3 of 9 are on this phone", downloadSays(kept = true, here = 3, all = 9, coming = false, away = true))
    assertEquals("Kept on this phone", downloadSays(kept = true, here = 9, all = 9, coming = false, away = true))
  }
}
