package org.chorus.android

import org.chorus.android.ui.Room
import org.chorus.android.ui.Sight
import org.chorus.android.ui.areaPlaces
import org.chorus.android.ui.land
import org.chorus.android.ui.mapSizes
import org.chorus.android.ui.mapYears
import org.chorus.android.ui.moveIn
import org.chorus.android.ui.moved
import org.chorus.android.ui.readable
import org.chorus.android.ui.says
import org.chorus.android.ui.underFinger
import org.chorus.android.ui.wholeMap
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import uniffi.chorus.MapSpot
import uniffi.chorus.MapYear

class MapTest {
  private fun spot(name: String, x: Float, radius: Float, vararg years: Pair<Int, Int>, area: UInt? = 0u) =
    MapSpot(name, name, x, 0f, radius, area, years.map { MapYear(it.first, it.second.toUInt()) }, null, "musicbrainz:$name", if (area == null) "near A" else "", null)

  private val all = listOf(spot("A", -10f, 1.35f, 2020 to 90, 2022 to 10), spot("B", 10f, 0.6f, 2021 to 9), spot("C", 12f, 0.4f, area = null))

  @Test fun theYearsShareOneScaleAndNobodyOutgrowsTheirRoom() {
    assertEquals(listOf(2020, 2021, 2022), mapYears(all))
    assertEquals(listOf(1.35f, 0.6f, 0.4f), mapSizes(all, null))
    val (a, b, c) = mapSizes(all, 2021)
    assertTrue(a < 0.2f && b > a && b <= 0.6f)
    assertEquals("a suggested one has no years", 0.4f, c)
  }

  @Test fun everythingIsInViewAndTwoFingersKeepWhatIsUnderThem() {
    val whole = wholeMap(all, 400f, 300f)
    assertTrue(whole.across(-11.35f, 400f) >= 0f && whole.across(12.4f, 400f) <= 400f)
    val near = whole.moved(0f, 0f, 2f, 100f, 100f, 400f, 300f, whole.scale)
    val under = { s: Sight -> (100f - 200f) / s.scale + s.x }
    assertEquals(under(whole), under(near), 0.001f)
    assertEquals("no farther than the whole", whole.scale, whole.moved(0f, 0f, 0.5f, 0f, 0f, 400f, 300f, whole.scale).scale)
    assertEquals("a finger takes the map along", whole.x - 40f / whole.scale, whole.moved(40f, 0f, 1f, 0f, 0f, 400f, 300f, whole.scale).x, 0.001f)
  }

  @Test fun aFingerFindsTheNearest() {
    assertEquals(1, underFinger(all, mapSizes(all, null), 10.2f, 0f, 1f))
    assertEquals(2, underFinger(all, mapSizes(all, null), 11.9f, 0f, 1f))
    assertNull(underFinger(all, mapSizes(all, null), 0f, 0f, 1f))
  }

  @Test fun noNameLiesOnAnotherNorOnACircle() {
    val (first, beside, lower) = Triple(Room(0f, 0f, 50f, 10f), Room(40f, 5f, 90f, 15f), Room(40f, 15f, 90f, 25f))
    assertEquals(mapOf(0 to first), readable(listOf(listOf(first), listOf(beside), emptyList())))
    assertEquals("it takes its second place", mapOf(0 to first, 1 to lower), readable(listOf(listOf(first), listOf(beside, lower))))
    assertEquals(mapOf(1 to lower), readable(listOf(listOf(first), listOf(lower)), listOf(Room(10f, 2f, 14f, 6f))))
  }

  @Test fun anAreaIsOneLandWithItsNameInTheMiddleAndNoNameIsCutOff() {
    val many = listOf(0f, 1f, 2f, 90f).map { spot("$it", it, 1f) }
    assertEquals(Triple(2f, 0f, null), areaPlaces(many)[0])
    assertTrue("an artist or two need no name", areaPlaces(many.take(2)).isEmpty())
    assertEquals("the one far away is joined to nobody else", listOf("90.0"), land(many).filter { it.second.name == "90.0" }.map { it.first.name })
    assertEquals(listOf(30f, 50f, 70f), listOf(5f, 50f, 99f).map { moveIn(it, 30f, 100f) })
    assertEquals("a name wider than the map", 50f, moveIn(5f, 80f, 100f))
  }

  @Test fun eachPlaceSaysItsPlaysOrWhyItIsThere() {
    assertEquals("100 plays", all[0].says(null))
    assertEquals("10 plays in 2022", all[0].says(2022))
    assertEquals("New to you, near A", all[2].says(null))
  }
}
