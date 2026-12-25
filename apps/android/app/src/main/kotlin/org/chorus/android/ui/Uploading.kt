package org.chorus.android.ui

import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.LinearProgressIndicator
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.chorus.android.Sending
import org.chorus.android.Way

/** What songs and archives of them may be called by the apps that lend them; lyrics are text or nothing known. */
private val KINDS = arrayOf(
  "audio/*", "application/ogg", "application/x-flac", "application/octet-stream", "application/zip", "application/x-zip-compressed", "text/*",
)

/** This phone's own music, sent into the person's library: how to choose it, and how far it is. */
@OptIn(ExperimentalLayoutApi::class)
@Composable
fun Uploading() {
  val model = LocalModel.current
  val all by model.uploads.all.collectAsStateWithLifecycle()
  val resting by model.uploads.resting.collectAsStateWithLifecycle()
  val choose = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { if (it.isNotEmpty()) model.uploads.add(it) }
  val folder = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { if (it != null) model.uploads.addFolder(it) }
  val going = all.any { it.going }
  val failed = all.filter { it.way == Way.FAILED }
  AskToNotify(going)
  Column(Modifier.fillMaxWidth().padding(horizontal = GUTTER, vertical = 8.dp), Arrangement.spacedBy(8.dp)) {
    if (all.isNotEmpty()) Text(uploadSays(all, resting), style = Type.strong)
    if (going) {
      val bytes = all.sumOf { it.song.size }.toFloat()
      val sent = all.sumOf { if (it.going) it.at else it.song.size }
      LinearProgressIndicator({ sent / bytes }, Modifier.fillMaxWidth(), color = LocalColours.current.accent, trackColor = LocalColours.current.hover)
    }
    for (s in failed.take(SHOWN)) Column {
      Text(s.song.name, style = Type.strong)
      Text(s.why.orEmpty().replaceFirstChar { it.uppercase() }, style = Type.small, color = LocalColours.current.soft)
    }
    if (failed.size > SHOWN) Text("and ${failed.size - SHOWN} more", style = Type.small, color = LocalColours.current.soft)
    FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
      if (going) Quiet("Stop uploading") { model.uploads.stop() }
      else {
        Quiet("Upload music") { choose.launch(KINDS) }
        Quiet("Upload a folder") { folder.launch(null) }
      }
      if (failed.isNotEmpty()) Quiet("Try again") { model.uploads.again() }
      if (!going && all.isNotEmpty()) Quiet("Clear") { model.uploads.clear() }
    }
  }
}

private const val SHOWN = 5

/** "Uploading: 3 of 12 songs", and what came of them once all went. [resting]: the server can't be reached. */
fun uploadSays(all: List<Sending>, resting: Boolean = false): String {
  if (all.any { it.going }) return "${if (resting) "Waiting for the server" else "Uploading"}: ${all.count { !it.going }} of ${songs(all.size)}"
  fun of(way: Way) = all.count { it.way == way }
  return listOfNotNull(
    of(Way.ADDED).takeIf { it > 0 }?.let { "${songs(it)} added" },
    of(Way.BEFORE).takeIf { it > 0 }?.let { "$it already here" },
    of(Way.FAILED).takeIf { it > 0 }?.let { "$it failed" },
  ).joinToString(" · ")
}
