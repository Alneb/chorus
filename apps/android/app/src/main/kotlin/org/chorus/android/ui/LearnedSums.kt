package org.chorus.android.ui

import kotlin.math.abs
import kotlin.math.hypot
import kotlin.math.max
import kotlin.math.sqrt

/** One on the page of what was learned: how much they are liked (-3 to 2, the server's lean) and how often played. */
data class Leaning(val lean: Float, val plays: Int)

/** A circle's middle and half width, in dp. */
data class Stand(val x: Float, val y: Float, val r: Float)

private const val SMALLEST = 16f
private const val LARGEST = 40f
private const val BETWEEN = 5f

/** 0 (much less) to 1 (more); 0.5 is neither. */
fun along(lean: Float): Float = 0.5f + 0.5f * (if (lean < 0) lean / 3 else lean / 2)

/** The places of `all` on a field `wide`, who is liked more higher up, and how high it is; none is on another. As on the
 *  web (web/src/lib/tasteField.ts): many lean alike, so half of a place is by their order. */
fun leaningField(all: List<Leaning>, wide: Float, least: Float): Pair<List<Stand>, Float> {
  if (wide < 2 * LARGEST || all.isEmpty()) return emptyList<Stand>() to 0f
  val most = max(4, all.maxOf { it.plays })
  val sizes = all.map { SMALLEST + (LARGEST - SMALLEST) * sqrt(max(0, it.plays - 1).toFloat() / most) }
  val high = max(least, sizes.sumOf { ((2 * it + BETWEEN) * (2 * it + BETWEEN)).toDouble() }.toFloat() * 1.35f / wide)
  val order = all.indices.sortedByDescending { all[it].lean }
  val rank = order.withIndex().associate { (nth, i) -> i to (nth + 0.5f) / order.size }
  val spots = arrayOfNulls<Stand>(all.size)
  val placed = mutableListOf<Stand>()
  // The large ones choose first.
  for (i in order.sortedByDescending { sizes[it] }) {
    val r = sizes[i]
    val wanted = r + (high - 2 * r) * ((1 - along(all[i].lean) + rank.getValue(i)) / 2)
    var best: Stand? = null
    var far = Float.MAX_VALUE
    var off = 0f
    while (off <= high && off <= far) {
      for (y in if (off == 0f) listOf(wanted) else listOf(wanted - off, wanted + off)) {
        if (y < r || y > high - r) continue
        val beside = placed.filter { abs(it.y - y) < it.r + r + BETWEEN }
        var aside = 0f
        while (aside <= wide / 2 - r && off + aside * 0.35f < far) {
          val x = listOf(wide / 2 - aside, wide / 2 + aside).firstOrNull { x -> beside.all { hypot(it.x - x, it.y - y) >= it.r + r + BETWEEN } }
          if (x != null) {
            best = Stand(x, y, r)
            far = off + aside * 0.35f
          }
          aside += 4
        }
      }
      off += 4
    }
    spots[i] = (best ?: Stand(wide / 2, wanted, r)).also(placed::add)
  }
  return spots.filterNotNull() to high
}
