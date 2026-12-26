package org.chorus.android.ui

import android.content.Context
import android.net.Uri
import android.provider.OpenableColumns
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.dp
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.withContext
import org.chorus.android.Model
import org.chorus.android.said
import uniffi.chorus.ExportSteps
import uniffi.chorus.Import
import uniffi.chorus.Trouble
import uniffi.chorus.importFormats
import uniffi.chorus.importSteps

/** What was listened to elsewhere, from the files the other service gives. */
@Composable
fun ImportsScreen() {
  val model = LocalModel.current
  val context = LocalContext.current.applicationContext
  val formats = remember { importFormats() }
  var format by rememberSaveable { mutableIntStateOf(0) }
  var sending by remember { mutableStateOf(false) }
  var all by remember { mutableStateOf<List<Import>?>(null) }
  var why by remember { mutableStateOf<String?>(null) }
  // One that runs is asked about until it is over; its listens are in the history then.
  LaunchedEffect(sending) {
    while (!sending) {
      try {
        all = model.core.imports()
        why = null
      } catch (e: Trouble) {
        why = e.said()
      }
      if (all?.none { it.running } != false) break
      delay(LOOK_MS)
    }
  }
  val choose = rememberLauncherForActivityResult(ActivityResultContracts.OpenMultipleDocuments()) { files ->
    if (files.isEmpty()) return@rememberLauncherForActivityResult
    sending = true
    model.attempt {
      try {
        model.importListens(context, format, files)
      } finally {
        withContext(Dispatchers.Main) { sending = false }
      }
    }
  }
  Column(Modifier.fillMaxSize()) {
    Top("Bring in your listens")
    LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(GUTTER, 0.dp, GUTTER, 24.dp), verticalArrangement = Arrangement.spacedBy(12.dp)) {
      item("new") {
        Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
          Text("What you listened to elsewhere counts here too. The same files again add nothing twice.", color = LocalColours.current.soft)
          Pick("From", formats, format) { format = it }
          remember(format) { importSteps(format.toUInt()) }?.let { Steps(it) }
          Fill(if (sending) "Sending…" else "Choose the files", enabled = !sending) { choose.launch(arrayOf("*/*")) }
        }
      }
      why?.let { item("why") { Text(it, color = LocalColours.current.soft) } }
      items(all.orEmpty(), { it.id }) { i ->
        Column(Modifier.padding(top = 6.dp)) {
          Text("${i.name}, ${ago(System.currentTimeMillis() - i.atMs)}", style = Type.strong)
          Text(i.note, style = Type.small, color = LocalColours.current.soft)
          i.files.forEach { Text(it, style = Type.small, color = LocalColours.current.soft) }
        }
      }
    }
  }
}

/** Asks where to, then writes one's history, playlists and loves there as one ZIP. */
@Composable
fun rememberDataSaver(): () -> Unit {
  val model = LocalModel.current
  val context = LocalContext.current.applicationContext
  val choose = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { place ->
    if (place != null) model.slowly("Putting your data together…") {
      val zip = model.core.ownData()
      model.said.value = if (written(context, place, zip)) "Your data is saved" else "It can’t be saved there."
    }
  }
  return { choose.launch("chorus-data.zip") }
}

private suspend fun written(context: Context, place: Uri, bytes: ByteArray): Boolean = withContext(Dispatchers.IO) {
  try {
    context.contentResolver.openOutputStream(place, "wt")?.use { it.write(bytes) } != null
  } catch (_: IOException) {
    false
  }
}

/** How the files come out of the other service, and the page where that begins. */
@Composable
fun Steps(of: ExportSteps) {
  val model = LocalModel.current
  val pages = LocalUriHandler.current
  of.steps.forEachIndexed { i, step -> Text(if (of.steps.size == 1) step else "${i + 1}. $step", color = LocalColours.current.soft) }
  of.page?.let { page ->
    Fill("Open the page") { runCatching { pages.openUri(page) }.onFailure { model.said.value = "No browser opened for $page" } }
  }
}

private const val LOOK_MS = 2_000L

/** The core reads files, and Android gives streams: they are written to a folder of this app for as long as it takes. */
internal suspend fun Model.importListens(context: Context, format: Int, files: List<Uri>) = withFiles(context, files) {
  core.importListens(format.toUInt(), it)
  said.value = "The server is reading them. You can go on."
}

/** `act` on a folder with these files in it, which is gone afterwards. */
suspend fun Model.withFiles(context: Context, files: List<Uri>, act: suspend (String) -> Unit) {
  val folder = File(context.cacheDir, "import-${System.nanoTime()}")
  try {
    withContext(Dispatchers.IO) { files.forEachIndexed { i, file -> copy(context, file, folder, i) } }
    act(folder.path)
  } catch (e: IOException) {
    said.value = "The files couldn’t be read: ${e.message}"
  } finally {
    withContext(Dispatchers.IO) { folder.deleteRecursively() }
  }
}

private fun copy(context: Context, from: Uri, folder: File, place: Int) {
  folder.mkdirs()
  val given = context.contentResolver.query(from, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { if (it.moveToFirst()) it.getString(0) else null }
  // Another app chose the name: only its last part, and never one that hides the file.
  val name = given?.substringAfterLast('/')?.trimStart('.')?.ifBlank { null } ?: "export $place"
  val to = File(folder, name).takeIf { !it.exists() } ?: File(folder, "$place $name")
  val stream = context.contentResolver.openInputStream(from) ?: throw IOException("$name can’t be opened")
  stream.use { source -> to.outputStream().use { source.copyTo(it) } }
}
