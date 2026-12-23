package org.chorus.android

import org.chorus.android.ui.foreign
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ForeignTest {
  @Test fun anotherScriptIsForeign() = listOf("夜に駆ける", "Кино", "Live at 東京").forEach { assertTrue(it, foreign(it)) }

  @Test fun latinLettersAndSignsAreNot() = listOf("", "Déjà Vu", "Ænima", "99 Luftballons (Remaster) – Nº 2", "10 µg").forEach { assertFalse(it, foreign(it)) }
}
