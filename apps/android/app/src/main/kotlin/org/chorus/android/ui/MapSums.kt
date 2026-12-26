package org.chorus.android.ui

import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.min
import kotlin.math.sqrt
import uniffi.chorus.MapSpot

// What the map of one's music draws, how large, and which names fit. Of no screen: tested in MapTest.

/** What is in view: the map's point in the middle, and how many pixels one of its units takes. */
data class Sight(val x: Float, val y: Float, val scale: Float) {
  fun across(at: Float, width: Float) = (at - x) * scale + width / 2
  fun down(at: Float, height: Float) = (at - y) * scale + height / 2
}

private const val NONE = 0.12f
private const val ROOM = 2.6f

/** How far an area reaches beyond its artists, and how far apart two may stand and still be joined. */
const val SHORE = 1.5f
private const val APART = 4.2f

fun MapSpot.plays(year: Int?): Long = years.filter { year == null || it.year == year }.sumOf { it.plays.toLong() }

fun mapYears(spots: List<MapSpot>): List<Int> = spots.flatMap { s -> s.years.map { it.year } }.distinct().sorted()

/** Each place's size in a year. One scale for all of them, that of all years together: none is ever larger than the room
 *  it was given, and the years compare. */
fun mapSizes(spots: List<MapSpot>, year: Int?): List<Float> {
  if (year == null) return spots.map { it.radius }
  val most = max(1L, spots.maxOfOrNull { it.plays(null) } ?: 1L).toFloat()
  return spots.map { s ->
    val n = s.plays(year)
    if (s.area == null) s.radius else if (n == 0L) NONE else min(s.radius, 0.25f + 1.1f * sqrt(n / most))
  }
}

/** The view that shows everything. */
fun wholeMap(spots: List<MapSpot>, width: Float, height: Float): Sight {
  if (spots.isEmpty() || width <= 0f || height <= 0f) return Sight(0f, 0f, 1f)
  val left = spots.minOf { it.x - it.radius } - ROOM
  val right = spots.maxOf { it.x + it.radius } + ROOM
  val top = spots.minOf { it.y - it.radius } - ROOM
  val bottom = spots.maxOf { it.y + it.radius } + ROOM
  return Sight((left + right) / 2, (top + bottom) / 2, min(width / (right - left), height / (bottom - top)))
}

/** Moved by a finger, and nearer or farther by two, with what is under them staying there. */
fun Sight.moved(panX: Float, panY: Float, zoom: Float, atX: Float, atY: Float, width: Float, height: Float, whole: Float): Sight {
  val to = (scale * zoom).coerceIn(whole, max(whole, width / 6))
  val (px, py) = (atX - width / 2) to (atY - height / 2)
  return Sight(x + px / scale - (px + panX) / to, y + py / scale - (py + panY) / to, to)
}

/** Who is under a finger: the nearest whose circle, or the finger's own width, reaches the point. */
fun underFinger(spots: List<MapSpot>, sizes: List<Float>, x: Float, y: Float, finger: Float): Int? = spots.indices
  .map { it to hypot(spots[it].x - x, spots[it].y - y) }
  .filter { (i, away) -> away <= max(sizes[i], finger) }
  .minByOrNull { (i, away) -> away - sizes[i] }?.first

/** A name's room on the screen. */
data class Room(val left: Float, val top: Float, val right: Float, val bottom: Float) {
  fun meets(o: Room) = left < o.right && o.left < right && top < o.bottom && o.top < bottom
}

/** Where a name's middle is: under its place, or moved in from the edge. */
fun moveIn(x: Float, half: Float, width: Float): Float = if (2 * half >= width) width / 2 else x.coerceIn(half, width - half)

/** An area as land: the pairs of its artists that lines join, drawn `2 * SHORE` wide with round ends. Everybody is joined
 *  to themselves too, so one who is far from all others is an island. */
fun land(its: List<MapSpot>): List<Pair<MapSpot, MapSpot>> = its.flatMapIndexed { i, a ->
  its.drop(i).filter { hypot(it.x - a.x, it.y - a.y) <= APART }.map { a to it }
}

/** Where an area's name may stand: in its middle, else over (`true`) or under one of the artists nearest to it. Areas of
 *  an artist or two have no name. Half of them are on each side of the middle: a few far away don't pull it along. */
fun areaPlaces(its: List<MapSpot>): List<Triple<Float, Float, Boolean?>> {
  if (its.size < 3) return emptyList()
  val (x, y) = its.map { it.x }.sorted()[its.size / 2] to its.map { it.y }.sorted()[its.size / 2]
  val near = its.sortedBy { hypot(it.x - x, it.y - y) }.take(12)
  return listOf<Triple<Float, Float, Boolean?>>(Triple(x, y, null)) + near.flatMap { listOf(Triple(it.x, it.y - it.radius, true), Triple(it.x, it.y + it.radius, false)) }
}

/** Which names can be read, and where: each has the rooms it may take, the best first; those before in the list go first,
 *  and none lies across another nor over one of `circles`. */
fun readable(names: List<List<Room>>, circles: List<Room> = emptyList()): Map<Int, Room> {
  val taken = mutableListOf<Room>()
  val out = mutableMapOf<Int, Room>()
  names.forEachIndexed { i, rooms ->
    val room = rooms.firstOrNull { r -> taken.none(r::meets) && circles.none(r::meets) } ?: return@forEachIndexed
    taken += room
    out[i] = room
  }
  return out
}

/** Areas after each other get colours far apart. */
fun mapHue(area: Int): Float = (40f + area * 137.5f) % 360f
