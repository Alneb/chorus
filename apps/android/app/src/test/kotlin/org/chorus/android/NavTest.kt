package org.chorus.android

import org.chorus.android.ui.GUEST_PAGES
import org.chorus.android.ui.Nav
import org.chorus.android.ui.Screen
import org.chorus.android.ui.Side
import org.chorus.android.ui.screen
import org.chorus.android.ui.text
import org.junit.Assert.assertEquals
import org.junit.Test
import uniffi.chorus.Place

class NavTest {
  @Test fun everyPageComesBackFromItsText() {
    val pages = Nav.TABS + listOf(
      Screen.Settings, Screen.History, Screen.Far(true, "youtube_music:MPREb_1"), Screen.Far(false, "name:Sigur Rós and friends"),
      Screen.Open(Place.Album("1")), Screen.Open(Place.Loved), Screen.Open(Place.Genre("1")), Screen.Open(Place.Decade(1990)), Screen.Open(Place.Edition("1", "2")),
      Screen.Open(Place.Label("Quay & Sons Records")), Screen.Open(Place.Series("1")),
      Screen.Aside(Side.SHARING, "1"), Screen.Aside(Side.MARKS), Screen.Aside(Side.HOLES), Screen.Aside(Side.WANTED),
      Screen.Discogs("master/7"), Screen.Discogs("search/Harbour Low Water"),
    )
    assertEquals(pages, pages.map { screen(it.text()) })
  }

  @Test fun aGuestGoesBackToSearch() {
    val nav = Nav(emptyMap(), Screen.Search, GUEST_PAGES)
    assertEquals(false, nav.deep)
    nav.tab(Screen.Open(Place.Loved))
    nav.back()
    assertEquals(Screen.Search, nav.here)
    assertEquals(GUEST_PAGES, GUEST_PAGES.map { screen(it.text()) })
  }

  @Test fun aPageThatTurnedOutToBeAnotherIsNotComeBackTo() {
    val nav = Nav(emptyMap(), Screen.Home)
    val far = Screen.Far(true, "name:x")
    val here = Screen.Open(Place.Album("1"))
    nav.go(far)
    nav.instead(far, here)
    assertEquals(listOf(Screen.Home, here), nav.stack)
    nav.instead(far, Screen.Settings)
    assertEquals(here, nav.here)
  }
}
