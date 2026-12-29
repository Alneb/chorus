package org.chorus.android.ui

import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.clearAndSetSemantics
import androidx.compose.ui.unit.dp
import uniffi.chorus.ServiceHourState
import uniffi.chorus.ServiceNow

private val BAR = RoundedCornerShape(2.dp)

/** Which outside services answer the server: how each stands now, and its last 24 hours. */
@Composable
fun ServicesScreen() {
  val model = LocalModel.current
  SettingsPage("Outside services") {
    Answered({ model.core.services() }, "Asking the server…") { groups, _ ->
      if (groups.isEmpty()) Text("No service was asked in the last week.", Modifier.padding(horizontal = GUTTER, vertical = 24.dp), color = LocalColours.current.soft)
      groups.forEachIndexed { i, group ->
        Subject(group.title, if (i == 0) "The bars are the last 24 hours. An empty one: nobody asked." else "") { group.services.forEach { Service(it) } }
      }
    }
  }
}

@Composable
private fun Service(it: ServiceNow) {
  val colours = LocalColours.current
  Column(Modifier.fillMaxWidth().padding(vertical = 10.dp), Arrangement.spacedBy(4.dp)) {
    Row(Modifier.fillMaxWidth(), Arrangement.spacedBy(12.dp)) {
      Text(it.name, Modifier.weight(1f), style = Type.strong)
      Text(it.says, style = if (it.well) Type.small else Type.strong, color = if (it.well) colours.soft else colours.ink)
    }
    Hours(it.hours)
    val last = it.lastOkMs?.let { at -> "Last answer ${ago(System.currentTimeMillis() - at)}" }
    (listOfNotNull(last) + it.numbers).forEach { line -> Text(line, style = Type.small, color = colours.soft) }
  }
}

/** The words beside them say the same, so they are only for the eye. */
@Composable
private fun Hours(hours: List<ServiceHourState>) {
  val colours = LocalColours.current
  Row(Modifier.fillMaxWidth().height(16.dp).clearAndSetSemantics {}, Arrangement.spacedBy(2.dp)) {
    hours.forEach { hour ->
      val bar = Modifier.weight(1f).height(16.dp).clip(BAR)
      Box(
        when (hour) {
          ServiceHourState.GOOD -> bar.background(colours.accent)
          ServiceHourState.SOME -> bar.background(colours.accent.copy(alpha = 0.4f))
          ServiceHourState.BAD -> bar.background(colours.ink)
          ServiceHourState.QUIET -> bar.border(1.dp, colours.line, BAR)
        },
      )
    }
  }
}
