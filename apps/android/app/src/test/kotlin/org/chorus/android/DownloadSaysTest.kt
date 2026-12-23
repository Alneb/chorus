package org.chorus.android

import org.chorus.android.ui.downloadSays
import org.junit.Assert.assertEquals
import org.junit.Test

class DownloadSaysTest {
  @Test fun theButtonSaysWhereTheSongsAre() {
    assertEquals("Download", downloadSays(kept = false, here = 0, all = 9, coming = false))
    assertEquals("Downloading to the server", downloadSays(kept = false, here = 0, all = 9, coming = true))
    // The phone comes first: it is what the person holds.
    assertEquals("Downloading to this phone: 3 of 9", downloadSays(kept = true, here = 3, all = 9, coming = true))
    assertEquals("Kept on this phone", downloadSays(kept = true, here = 9, all = 9, coming = false))
  }
}
