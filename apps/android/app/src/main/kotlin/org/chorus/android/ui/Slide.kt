package org.chorus.android.ui

import androidx.compose.material3.Slider
import androidx.compose.material3.SliderDefaults
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.semantics.stateDescription

/** From 0 to 100 under a finger; `done`: it was let go. */
@Composable
fun Slide(at: Float, says: String, state: String, modifier: Modifier = Modifier, move: (Float) -> Unit, done: () -> Unit) {
  val colours = LocalColours.current
  Slider(
    at, move, valueRange = 0f..100f, onValueChangeFinished = done,
    modifier = modifier.semantics { contentDescription = says; stateDescription = state },
    colors = SliderDefaults.colors(thumbColor = colours.accent, activeTrackColor = colours.accent, inactiveTrackColor = colours.hover),
  )
}
