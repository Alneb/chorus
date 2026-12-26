package org.chorus.android.ui

import android.content.Context
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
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
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import uniffi.chorus.Alert

/** What the server wants this person to know, until they put it away. */
@Composable
fun Alerts(all: List<Alert>) {
  val kept = LocalContext.current.getSharedPreferences("alerts", Context.MODE_PRIVATE)
  var seen by remember { mutableStateOf(kept.getStringSet("seen", null).orEmpty().toSet()) }
  for (alert in all.filter { it.key !in seen }) {
    Notice(alert.says, { Drawn(Glyph.SERVER, null, size = 22.dp, tint = LocalColours.current.accent) }) {
      // Only what still stands is remembered, so the list doesn't grow for good.
      seen = seen.intersect(all.map { it.key }.toSet()) + alert.key
      kept.edit { putStringSet("seen", seen) }
    }
  }
}

private const val LATER = "update put away"

/** There is a newer release than this app; put away, it is still said in the settings. */
@Composable
fun Newer() {
  val model = LocalModel.current
  val newer by model.updates.newer.collectAsStateWithLifecycle()
  val kept = LocalContext.current.getSharedPreferences("alerts", Context.MODE_PRIVATE)
  var later by remember { mutableStateOf(kept.getString(LATER, null)) }
  val (version, there) = newer?.takeIf { it.version != later } ?: return
  val here by model.updates.here.collectAsStateWithLifecycle()
  val comes = here
  Notice(
    if (comes == null) "chorus $version is out" else "Getting chorus $version…",
    { Mark(26.dp) },
    if (comes == null) if (there) "Your server already has it." else "Tap Update to install it." else "$comes %",
    comes?.let { it.toFloat() / 100 },
    { if (comes == null) Fill("Update") { model.update() } },
  ) {
    later = version
    kept.edit { putString(LATER, version) }
  }
}

/** A card over the page. `lead`: its mark. `share`: how far what it tells of is. */
@Composable
private fun Notice(says: String, lead: @Composable () -> Unit, under: String = "", share: Float? = null, does: @Composable () -> Unit = {}, putAway: () -> Unit) =
  Column(Modifier.padding(horizontal = GUTTER, vertical = 6.dp).fillMaxWidth().clip(RoundedCornerShape(16.dp)).background(LocalColours.current.hover)) {
    Row(Modifier.padding(start = 16.dp, top = 8.dp, bottom = 8.dp), Arrangement.spacedBy(14.dp), Alignment.CenterVertically) {
      lead()
      Column(Modifier.weight(1f).padding(vertical = 6.dp)) {
        Text(says, style = if (under == "") Type.small else Type.strong)
        if (under != "") Text(under, style = Type.small, color = LocalColours.current.soft)
        // Under the words: beside them it left them no room on a narrow phone.
        does()
      }
      Press(Glyph.CLOSE, "Put this away", putAway, size = 18.dp)
    }
    if (share != null) HowFar(share, Modifier.padding(start = 16.dp, end = 16.dp, bottom = 14.dp))
  }
