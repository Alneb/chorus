package org.chorus.android.ui

import androidx.compose.animation.core.LinearEasing
import androidx.compose.animation.core.RepeatMode
import androidx.compose.animation.core.animateFloat
import androidx.compose.animation.core.animateFloatAsState
import androidx.compose.animation.core.infiniteRepeatable
import androidx.compose.animation.core.rememberInfiniteTransition
import androidx.compose.animation.core.tween
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.widthIn
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.graphicsLayer
import androidx.compose.ui.semantics.LiveRegionMode
import androidx.compose.ui.semantics.liveRegion
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp

/** While the library comes: the logo, what happens, and how far it is. `share`: `null` while nobody can tell. */
@Composable
fun Opening(title: String, text: String = "", share: Float? = null) {
  val colours = LocalColours.current
  // A slow breath, so a wait without a number doesn't look stuck.
  val breath by rememberInfiniteTransition(label = "breath").animateFloat(1f, 0.55f, infiniteRepeatable(tween(1_400, easing = LinearEasing), RepeatMode.Reverse), label = "breath")
  Column(Modifier.fillMaxSize().padding(32.dp), Arrangement.Center, Alignment.CenterHorizontally) {
    Box(Modifier.graphicsLayer { alpha = breath }) { Mark(92.dp) }
    Text(title, Modifier.padding(top = 26.dp).semantics { liveRegion = LiveRegionMode.Polite }, style = Type.heading, textAlign = TextAlign.Center)
    if (text != "") Text(text, Modifier.padding(top = 8.dp), color = colours.soft, textAlign = TextAlign.Center)
    if (share != null) HowFar(share, Modifier.padding(top = 22.dp).widthIn(max = 280.dp))
  }
}

/** How much of something is done, from 0 to 1. */
@Composable
fun HowFar(share: Float, modifier: Modifier = Modifier) {
  val colours = LocalColours.current
  val shown by animateFloatAsState(share.coerceIn(0f, 1f), label = "progress")
  LinearProgressIndicator(
    progress = { shown },
    modifier.fillMaxWidth().height(6.dp).clip(RoundedCornerShape(3.dp)),
    color = colours.accent,
    trackColor = colours.hover,
    drawStopIndicator = {},
  )
}
