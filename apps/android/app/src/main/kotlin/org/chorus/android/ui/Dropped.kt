package org.chorus.android.ui

import uniffi.chorus.Part
import uniffi.chorus.Queued
import uniffi.chorus.Stood

/** A line of the queue's screen: a heading, or a song. */
sealed interface QueueLine {
  val key: String

  data class Head(val part: Part) : QueueLine {
    override val key get() = "head $part"
  }

  data class Row(val queued: Queued) : QueueLine {
    override val key get() = "${queued.entry}"
  }
}

/** The queue's songs with a heading over each part. */
fun queueLines(queue: List<Queued>): List<QueueLine> = buildList {
  var part: Part? = null
  for (q in queue) {
    if (q.part != part) {
      part = q.part
      add(QueueLine.Head(q.part))
    }
    add(QueueLine.Row(q))
  }
}

/** Only what is still to come can be dragged, and only among itself. */
fun QueueLine.toCome(): Boolean = this is QueueLine.Row && (queued.part == Part.NEXT || queued.part == Part.FROM)

/** The first place a song can be dropped: right after what plays. */
fun firstPlace(lines: List<QueueLine>): Int = lines.indexOfLast { it is QueueLine.Row && !it.toCome() } + 1

/**
 * Where the song now at `index` was dropped, in the core's words: right `after` (or before) `beside`. Beside a
 * song it joins that song's part, so one dropped under a heading belongs to what the heading says.
 */
data class Drop(val what: ULong, val beside: ULong, val after: Boolean)

fun dropped(lines: List<QueueLine>, index: Int): Drop? {
  val what = (lines.getOrNull(index) as? QueueLine.Row)?.queued ?: return null
  val above = lines.getOrNull(index - 1)
  val below = lines.getOrNull(index + 1)
  if (above is QueueLine.Row && above.toCome()) return Drop(what.entry, above.queued.entry, true)
  if (below is QueueLine.Row && below.toCome()) return Drop(what.entry, below.queued.entry, false)
  // Between what plays and the next heading: first of the part under it.
  val next = lines.drop(index + 1).firstOrNull { it.toCome() } as? QueueLine.Row
  if (next != null) return Drop(what.entry, next.queued.entry, false)
  val last = lines.take(index).lastOrNull { it is QueueLine.Row } as? QueueLine.Row
  return last?.let { Drop(what.entry, it.queued.entry, true) }
}

/** Rows on each side of a dropped song that the core is told of: one of them is still there, whatever changed meanwhile. */
private const val AROUND = 30

/** The songs around the one at `index`, as they stand on the screen. */
fun around(lines: List<QueueLine>, index: Int): List<Stood> =
  lines.subList((index - AROUND).coerceIn(0, lines.size), (index + AROUND + 1).coerceIn(0, lines.size))
    .mapNotNull { line -> (line as? QueueLine.Row)?.queued?.let { Stood(it.entry, it.song.id) } }

/** Where the song at `index` goes one place up (`by` -1) or down (1), without being dragged; `null` where it can't. */
fun stepped(lines: List<QueueLine>, index: Int, by: Int): Drop? {
  val rest = if (by < 0) lines.take(index) else lines.drop(index + 1)
  if (rest.none { it.toCome() }) return null
  return dropped(lines.toMutableList().apply { add(index + by, removeAt(index)) }, index + by)
}
