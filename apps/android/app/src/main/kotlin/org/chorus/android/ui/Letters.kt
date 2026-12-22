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
import androidx.compose.runtime.rememberUpdatedState
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.hapticfeedback.HapticFeedbackType
import androidx.compose.ui.input.pointer.pointerInput
import androidx.compose.ui.platform.LocalHapticFeedback
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp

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

/** The room a list leaves for them at its end. */
val RAIL = 24.dp

/** The letters along the edge of a list: a finger on one goes to its rows, and on it goes with the finger. */
@Composable
fun Letters(jumps: List<Jump>, go: suspend (Int) -> Unit, list: @Composable () -> Unit) {
  Box(Modifier.fillMaxSize()) {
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
    Rail(jumps, under, Modifier.align(Alignment.CenterEnd)) { under = it }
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
      .clearAndSetSemantics { contentDescription = "Letters" }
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
