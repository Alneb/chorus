package org.chorus.android.ui

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.edit
import uniffi.chorus.Alert

/** What the server wants this person to know, until they put it away. */
@Composable
fun Alerts(all: List<Alert>) {
  val kept = LocalContext.current.getSharedPreferences("alerts", Context.MODE_PRIVATE)
  var seen by remember { mutableStateOf(kept.getStringSet("seen", null).orEmpty().toSet()) }
  for (alert in all.filter { it.key !in seen }) {
    Row(
      Modifier.fillMaxWidth().padding(horizontal = GUTTER, vertical = 4.dp).clip(RoundedCornerShape(12.dp)).background(LocalColours.current.hover).padding(start = 14.dp),
      verticalAlignment = Alignment.CenterVertically,
    ) {
      Text(alert.says, Modifier.weight(1f).padding(vertical = 10.dp), style = Type.small)
      Press(Glyph.CLOSE, "Put this away", {
        // Only what still stands is remembered, so the list doesn't grow for good.
        seen = seen.intersect(all.map { it.key }.toSet()) + alert.key
        kept.edit { putStringSet("seen", seen) }
      }, size = 18.dp)
    }
  }
}
