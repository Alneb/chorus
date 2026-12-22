package org.chorus.android

import kotlinx.coroutines.delay
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class ReadingsTest {
  @Test
  fun `a screen's names are asked for once, together`() = runBlocking {
    val asked = mutableListOf<List<String>>()
    val readings = Readings { names -> asked += names; names.map { if (it == "東京") "Tōkyō" else null } }
    val screen = listOf("Ágætis byrjun", "東京", "Кино", "東京")
    screen.forEach { assertNull(readings.of(it, this)) }
    delay(300)
    assertEquals(listOf(null, "Tōkyō", null, "Tōkyō"), screen.map { readings.of(it, this) })
    delay(100)
    assertEquals(listOf(listOf("東京", "Кино")), asked)
  }
}
