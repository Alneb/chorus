package org.chorus.android

import org.chorus.android.ui.foreign
import org.chorus.android.ui.foreignParts
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

class ForeignTest {
  @Test fun anotherScriptIsForeign() = listOf("夜に駆ける", "Кино", "Live at 東京").forEach { assertTrue(it, foreign(it)) }

  @Test fun latinLettersAndSignsAreNot() = listOf("", "Déjà Vu", "Ænima", "99 Luftballons (Remaster) – Nº 2", "10 µg").forEach { assertFalse(it, foreign(it)) }

  @Test fun onlyTheForeignPartsOfALineAreRead() {
    assertEquals("東京カーブ", foreignParts("東京カーブ · 2015"))
    assertEquals("東京カーブ · 夜の電車", foreignParts("東京カーブ · skipped · 夜の電車"))
    assertEquals("", foreignParts("Harbour Lights · 1994"))
  }
}
