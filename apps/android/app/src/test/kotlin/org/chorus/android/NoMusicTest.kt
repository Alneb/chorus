package org.chorus.android

import org.chorus.android.ui.noMusic
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test
import uniffi.chorus.Copying
import uniffi.chorus.Reached

class NoMusicTest {
  @Test fun onlyACopyThatRunsOffersNothingToPress() {
    assertNull(noMusic(Copying.STARTING, Reached.HERE).does)
    assertNull(noMusic(Copying.RUNNING, Reached.HERE).does)
    for (reached in listOf(Reached.NO_NETWORK, Reached.NO_ANSWER)) assertEquals("Try again", noMusic(Copying.RUNNING, reached).does)
    assertEquals("Try again", noMusic(Copying.OFFLINE, Reached.HERE).does)
  }

  @Test fun aPhoneTheServerForgotSignsInAgain() {
    for (reached in Reached.entries) assertEquals("Sign out", noMusic(Copying.REFUSED, reached).does)
  }

  @Test fun nothingIsStreamedWithoutTheServer() {
    for (reached in listOf(Reached.NO_NETWORK, Reached.NO_ANSWER)) assertEquals("Try again", noMusic(Copying.DONE, reached).does)
  }

  @Test fun anEmptyServerLeadsToTheSearch() = assertEquals("Search for music", noMusic(Copying.DONE, Reached.HERE).does)

  @Test fun aLoginPageIsOpenedAndNotWaitedFor() {
    for (copying in listOf(Copying.RUNNING, Copying.OFFLINE, Copying.DONE)) assertEquals("Sign in", noMusic(copying, Reached.LOGIN_PAGE).does)
  }
}
