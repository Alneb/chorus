package org.chorus.android.ui

import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import uniffi.chorus.ScanNow
import uniffi.chorus.ServerNow

/** How often a scan that runs is asked how far it is. */
private const val ASKED_EVERY = 2_000L

/** What the server needs looked at, and its scan for new music. Only who may correct the library comes here. */
@Composable
fun ServerScreen() {
  val model = LocalModel.current
  SettingsPage("Server") {
    Answered({ model.core.serverNow() }, "Asking the server…") { it, again ->
      LaunchedEffect(it.scan.running) {
        while (it.scan.running) {
          delay(ASKED_EVERY)
          again()
        }
      }
      Problems(it)
      Scan(it.scan, again)
    }
  }
}

@Composable
private fun Problems(it: ServerNow) = Subject("What needs looking at", "chorus ${it.version}") {
  val unseen = it.unseen
  if (unseen != null) Note(unseen)
  else if (it.problems.isEmpty()) Note("Nothing: all is well.")
  it.problems.forEach { p ->
    Column(Modifier.fillMaxWidth().padding(vertical = 10.dp)) {
      Text(p.title, style = Type.strong)
      Text(p.detail, style = Type.small, color = LocalColours.current.soft)
    }
  }
}

@Composable
private fun Scan(scan: ScanNow, again: () -> Unit) = Subject("New music", "New files are found by themselves. A scan looks at every folder again.") {
  val model = LocalModel.current
  val began = scan.atMs?.let { ", ${ago(System.currentTimeMillis() - it)}" }.orEmpty()
  Note(scan.says + began)
  scan.share?.let { HowFar(it, Modifier.padding(bottom = 10.dp)) }
  if (scan.running) Does("Stop the scan") { model.then({ model.core.scan(false) }, again) }
  else Does("Scan now") { model.then({ model.core.scan(true) }, again) }
}

@Composable
private fun Note(words: String) = Text(words, Modifier.padding(vertical = 10.dp), style = Type.small, color = LocalColours.current.soft)
