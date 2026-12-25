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
private const val ROOM = 1.5f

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

/** The middle of each area with three artists and more; half of them are on each side, so that a few far away don't pull it
 *  along. */
fun areaMiddles(spots: List<MapSpot>, areas: Int): Map<Int, Pair<Float, Float>> = (0 until areas).mapNotNull { a ->
  val its = spots.filter { it.area?.toInt() == a }
  if (its.size < 3) null else a to (its.map { it.x }.sorted()[its.size / 2] to its.map { it.y }.sorted()[its.size / 2])
}.toMap()

/** Which names can be read, and how far down each goes: those before in the list first, and none across another. The
 *  first [free] of them, the areas', may go up or down to where there is room. */
fun readable(rooms: List<Room?>, free: Int = 0): Map<Int, Float> {
  val taken = mutableListOf<Room>()
  val out = mutableMapOf<Int, Float>()
  rooms.forEachIndexed { i, room ->
    if (room == null) return@forEachIndexed
    val line = room.bottom - room.top
    val down = (if (i < free) listOf(0f, -line, line, -2 * line, 2 * line) else listOf(0f)).firstOrNull { d ->
      taken.none { it.meets(room.copy(top = room.top + d, bottom = room.bottom + d)) }
    } ?: return@forEachIndexed
    taken += room.copy(top = room.top + down, bottom = room.bottom + down)
    out[i] = down
  }
  return out
}

/** Areas after each other get colours far apart. */
fun mapHue(area: Int): Float = (40f + area * 137.5f) % 360f
