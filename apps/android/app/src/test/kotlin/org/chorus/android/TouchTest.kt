package org.chorus.android

import org.chorus.android.ui.Touch
import org.chorus.android.ui.taps
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class TouchTest {
  private fun Touch.goes() = taps(slop = 20f, long = 400)

  @Test fun onlyAShortTouchThatStaysIsATap() {
    assertTrue(Touch(3f, 80).goes())
    assertFalse(Touch(21f, 80).goes())
    assertFalse(Touch(3f, 401).goes())
    assertFalse(Touch(3f, 80, fingers = 2).goes())
  }

  @Test fun theSystemsBackGestureIsNoTap() {
    assertFalse(Touch(3f, 80, edge = true).goes())
    assertFalse(Touch(3f, 80, taken = true).goes())
  }

  @Test fun stoppingAFlingIsNoTap() = assertFalse(Touch(3f, 80, flung = true).goes())
}
