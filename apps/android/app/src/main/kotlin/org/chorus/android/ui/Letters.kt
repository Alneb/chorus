package org.chorus.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.gestures.awaitEachGesture
import androidx.compose.foundation.gestures.awaitFirstDown
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.BoxWithConstraints
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxHeight
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.ProgressBarRangeInfo
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.isTraversalGroup
import androidx.compose.ui.semantics.progressBarRangeInfo
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.setProgress
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.semantics.traversalIndex
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

/** A letter, and the first row that stands under it. */
data class Jump(val letter: String, val at: Int)

/** A list this short is quicker thumbed through. */
private const val FEW = 24

/** Where to jump in a list whose rows stand under `letters`; nothing in a short one, or one not sorted by a name. */
fun jumps(letters: List<String>): List<Jump> {
  if (letters.size < FEW) return emptyList()
  val first = letters.withIndex().filter { it.value != "" }.distinctBy { it.value }.map { Jump(it.value, it.index) }
  return first.takeIf { it.size > 1 }.orEmpty()
}

/** Which of the letters the list stands at when `row` is the first one seen; the first also above it. */
fun letterAt(jumps: List<Jump>, row: Int): Int = jumps.indexOfLast { it.at <= row }.coerceAtLeast(0)

/** Which of the letters, up to `last`, a screen reader goes to from `now`. It asks for a place on a scale, and by what
 *  part of the scale it steps is its own affair: less than a letter is still the next one. */
fun letterTo(now: Int, to: Float, last: Int): Int = when {
  to > now && to < now + 1 -> now + 1
  to < now && to > now - 1 -> now - 1
  else -> to.roundToInt()
}.coerceIn(0, last)

/** The room a list leaves for them at its end. */
val RAIL = 24.dp

/** The letters along the edge of a list: a finger on one goes to its rows, and on it goes with the finger. To a screen
 *  reader it is one control that says the letter and goes to the next or the one before. `row`: the first one seen. */
@Composable
fun Letters(jumps: List<Jump>, row: () -> Int, go: suspend (Int) -> Unit, list: @Composable () -> Unit) {
  // Read before the list, or one would have to pass every row to come to it.
  Box(Modifier.fillMaxSize().semantics { isTraversalGroup = true }) {
    list()
    if (jumps.isEmpty()) return@Box
    var under by remember { mutableStateOf<Jump?>(null) }
    val haptics = LocalHapticFeedback.current
    LaunchedEffect(under) {
      under?.let {
        haptics.performHapticFeedback(HapticFeedbackType.TextHandleMove)
        go(it.at)
      }
    }
    under?.let { Big(it.letter, Modifier.align(Alignment.Center)) }
    val scope = rememberCoroutineScope()
    val first by rememberUpdatedState(row)
    // The letter gone to, and the row seen first then: the last ones can't come to the top.
    var chosen by remember(jumps) { mutableStateOf<Pair<Int, Int>?>(null) }
    fun now(): Int = first().let { at -> chosen?.takeIf { it.second == at }?.first ?: letterAt(jumps, at) }
    val spoken = Modifier.clearAndSetSemantics {
      contentDescription = "Letters"
      traversalIndex = -1f
      stateDescription = jumps[now()].letter
      progressBarRangeInfo = ProgressBarRangeInfo(now().toFloat(), 0f..jumps.lastIndex.toFloat(), jumps.size - 2)
      setProgress { to ->
        val next = letterTo(now(), to, jumps.lastIndex)
        if (next != now()) scope.launch {
          go(jumps[next].at)
          chosen = next to first()
        }
        next != now()
      }
    }
    Rail(jumps, under, Modifier.align(Alignment.CenterEnd).then(spoken)) { under = it }
  }
}

@Composable
private fun Rail(jumps: List<Jump>, under: Jump?, modifier: Modifier, touch: (Jump?) -> Unit) {
  val colours = LocalColours.current
  val all by rememberUpdatedState(jumps)
  BoxWithConstraints(
    modifier
      .width(RAIL)
      .fillMaxHeight()
      .padding(vertical = 8.dp)
      .pointerInput(Unit) {
        awaitEachGesture {
          var finger = awaitFirstDown()
          while (finger.pressed) {
            finger.consume()
            touch(all[(finger.position.y / size.height * all.size).toInt().coerceIn(all.indices)])
            finger = awaitPointerEvent().changes.firstOrNull { it.id == finger.id } ?: break
          }
          touch(null)
        }
      },
  ) {
    // On a low screen only every second or third is written; a finger still finds them all.
    val step = (jumps.size * 15f / maxHeight.value.coerceAtLeast(1f)).toInt() + 1
    Column(Modifier.fillMaxSize(), Arrangement.SpaceAround, Alignment.CenterHorizontally) {
      jumps.filterIndexed { i, _ -> i % step == 0 }.forEach {
        Text(it.letter, style = Type.small.copy(fontSize = 11.sp, lineHeight = 13.sp), color = if (it == under) colours.accent else colours.soft)
      }
    }
  }
}

/** The letter under the finger, where the finger doesn't cover it. */
@Composable
private fun Big(letter: String, modifier: Modifier) {
  val colours = LocalColours.current
  Box(modifier.size(88.dp).clip(RoundedCornerShape(20.dp)).background(colours.fill), Alignment.Center) {
    Text(letter, style = Type.title.copy(fontSize = 40.sp), color = colours.onFill)
  }
}
