package org.chorus.android

import org.chorus.android.ui.leaves
import org.chorus.android.ui.opens
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class SheetTest {
  @Test fun aShortPullIsEnoughEitherWay() {
    assertFalse(opens(0.8f, was = true, velocity = 0f))
    assertTrue(opens(0.2f, was = false, velocity = 0f))
  }

  @Test fun aShorterOneSpringsBack() {
    assertTrue(opens(0.9f, was = true, velocity = 0f))
    assertFalse(opens(0.1f, was = false, velocity = 0f))
  }

  @Test fun aFlickDecidesWhateverItsLength() {
    assertFalse(opens(0.95f, was = true, velocity = 400f))
    assertTrue(opens(0.05f, was = false, velocity = -400f))
    // Pulled far, then thrown back up.
    assertTrue(opens(0.4f, was = true, velocity = -400f))
  }

  @Test fun aSlipOfTheFingerIsNothing() = assertTrue(opens(0.99f, was = true, velocity = 2000f))

  @Test fun sidewaysItGoesEitherWay() {
    assertTrue(leaves(0.2f, 0f))
    assertTrue(leaves(-0.2f, 0f))
    assertTrue(leaves(-0.05f, -400f))
    assertFalse(leaves(0.1f, 0f))
    assertFalse(leaves(0.3f, -400f))
    assertFalse(leaves(0.01f, 2000f))
  }
}
