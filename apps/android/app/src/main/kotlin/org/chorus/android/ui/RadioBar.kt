package org.chorus.android.ui

import androidx.compose.animation.AnimatedVisibility
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableFloatStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import kotlin.math.roundToInt
import kotlinx.coroutines.delay
import org.chorus.android.note
import org.chorus.android.said
import uniffi.chorus.Radio
import uniffi.chorus.Trouble

/** A control of the radio: its name, and what its two ends mean. */
private enum class Control(val says: String, val low: String, val high: String) {
  WANDER("How far it goes", "Stays close", "Wanders off"),
  FRESH("How much is new", "Music I know", "New to me"),
  LANGUAGE("Language", "Any language", "The same"),
}

private fun Radio.level(of: Control): Int = when (of) {
  Control.WANDER -> wander
  Control.FRESH -> fresh
  Control.LANGUAGE -> language
}.toInt()

private fun Radio.turned(of: Control, to: Int): Radio = when (of) {
  Control.WANDER -> copy(wander = to.toUByte())
  Control.FRESH -> copy(fresh = to.toUByte())
  Control.LANGUAGE -> copy(language = to.toUByte())
}

/** The radio the queue plays, read again whenever the queue changed: a radio runs once the server has its songs. */
@Composable
fun rememberRadio(): RadioHere {
  val model = LocalModel.current
  val turn by model.queueTurn.collectAsStateWithLifecycle()
  val here = remember { RadioHere() }
  LaunchedEffect(turn) {
    // The server steers after what just happened: its word on that comes in a moment.
    delay(250)
    try {
      here.now = model.core.radio()
    } catch (e: Trouble) {
      note("the radio: ${e.said()}")
    }
  }
  return here
}

class RadioHere {
  var now by mutableStateOf<Radio?>(null)
}

/** The heading over a radio's next songs: what it is around, and its controls behind the button. */
@Composable
fun RadioHead(here: RadioHere, radio: Radio) {
  val model = LocalModel.current
  val colours = LocalColours.current
  var open by rememberSaveable { mutableStateOf(false) }
  // Sent once the finger rests.
  var asked by remember { mutableStateOf<Radio?>(null) }
  LaunchedEffect(asked) {
    val to = asked ?: return@LaunchedEffect
    delay(350)
    model.attempt { here.now = model.core.turnRadio(to.wander, to.fresh, to.language) }
    asked = null
  }
  Column(Modifier.fillMaxWidth()) {
    Row(Modifier.padding(start = 16.dp, end = 4.dp, top = 4.dp), Arrangement.spacedBy(10.dp), Alignment.CenterVertically) {
      Drawn(Glyph.MIX, null, size = 20.dp, tint = colours.soft)
      Text("Radio · ${radio.name}", Modifier.weight(1f), style = Type.heading, maxLines = 1, overflow = TextOverflow.Ellipsis)
      Press(Glyph.TUNE, "Radio controls", { open = !open }, tint = if (open) colours.accent else colours.ink, state = if (open) "open" else "closed")
    }
    AnimatedVisibility(open) {
      Column(Modifier.padding(start = 16.dp, end = 16.dp, bottom = 8.dp)) {
        for (c in Control.entries) Level(c, (asked ?: radio).level(c)) { asked = (asked ?: radio).turned(c, it) }
        Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
          Text("The next three songs stay. The ones after them follow you.", Modifier.weight(1f), style = Type.small, color = colours.soft)
          Quiet("Stop the radio") { model.attempt { model.core.stopRadio(); here.now = null } }
        }
      }
    }
  }
}

@Composable
private fun Level(of: Control, level: Int, turn: (Int) -> Unit) {
  val colours = LocalColours.current
  var at by remember(level) { mutableFloatStateOf(level.toFloat()) }
  val near = when {
    at < 40 -> of.low
    at > 60 -> of.high
    else -> null
  }
  Column {
    Row(Modifier.fillMaxWidth(), Arrangement.SpaceBetween) {
      for (end in listOf(of.low, of.high)) {
        Text(end, style = Type.small, color = if (end == near) colours.ink else colours.soft, fontWeight = if (end == near) FontWeight.SemiBold else null)
      }
    }
    Slider(
      at, { at = it }, valueRange = 0f..100f, onValueChangeFinished = { turn(at.roundToInt()) },
      modifier = Modifier.semantics { contentDescription = of.says; stateDescription = near ?: "In between" },
      colors = SliderDefaults.colors(thumbColor = colours.accent, activeTrackColor = colours.accent, inactiveTrackColor = colours.hover),
    )
  }
}
