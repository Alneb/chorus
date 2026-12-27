package org.chorus.android.ui

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.provider.DocumentsContract
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.padding
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.unit.dp
import androidx.core.content.ContextCompat
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import java.io.File
import org.chorus.android.DEVICE
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import uniffi.chorus.OwnMusic

/** Reading other apps' music by its path; one's own files need nothing. */
private val READ = if (Build.VERSION.SDK_INT >= 33) Manifest.permission.READ_MEDIA_AUDIO else Manifest.permission.READ_EXTERNAL_STORAGE

/**
 * Where downloads become plain files other apps see. Only from Android 11 on: before, a path there needs the right to
 * write everywhere, and downloads stay inside the app.
 */
fun downloadsFolder(): String? =
  if (Build.VERSION.SDK_INT >= 30) File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MUSIC), "chorus").path else null

/** A folder of the phone's own music: songs of the library that are in it play from there. */
@Composable
fun OwnMusicScreen() = SettingsPage("Local files") { OwnMusicFolder() }

@Composable
private fun OwnMusicFolder() {
  val model = LocalModel.current
  val context = LocalContext.current
  val turn by model.ownTurn.collectAsStateWithLifecycle()
  var read by remember { mutableStateOf(model.core.ownMusic()) }
  LaunchedEffect(turn) { read = withContext(Dispatchers.Default) { model.core.ownMusic() } }
  val folders = rememberLauncherForActivityResult(ActivityResultContracts.OpenDocumentTree()) { tree ->
    val path = tree?.let(::pathOf)
    when {
      tree == null -> Unit
      path == null -> model.said.value = "chorus can’t read that folder. Pick one of this $DEVICE or its SD card."
      else -> model.attempt { model.core.pickOwnMusic(path) }
    }
  }
  val ask = rememberLauncherForActivityResult(ActivityResultContracts.RequestPermission()) { may ->
    if (may) folders.launch(null) else model.said.value = "Without that permission chorus can’t see your music files."
  }
  val pick = { if (mayRead(context)) folders.launch(null) else ask.launch(READ) }
  val soft = LocalColours.current.soft
  val own = read ?: return Text("Sign in first.", Modifier.padding(horizontal = GUTTER), color = soft)
  Column(Modifier.padding(horizontal = GUTTER), Arrangement.spacedBy(10.dp)) {
    val folder = own.folder
    if (folder == null) {
      Text("Pick a folder with your own music. Its songs show up under your music on this $DEVICE and play from there, also those your library doesn’t have. No file is changed or sent anywhere.", color = soft)
      Quiet("Pick a folder…", onClick = pick)
    } else {
      Text(shortOf(folder), style = Type.strong)
      Text(saysOf(own, mayRead(context)), color = soft)
      Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
        Quiet("Another…", onClick = pick)
        Quiet("Read again") { if (mayRead(context)) model.core.lookAtOwnMusic() else ask.launch(READ) }
        Quiet("Stop using it") { model.attempt { model.core.pickOwnMusic(null) } }
      }
    }
  }
}

private fun saysOf(own: OwnMusic, mayRead: Boolean): String = when {
  !mayRead -> "chorus may no longer read your music files. “Read again” asks for it."
  own.reading -> "Reading the files…"
  own.problem != null -> own.problem.orEmpty()
  own.files == 0u -> "No music in it."
  else -> listOfNotNull(
    "${own.files} ${if (own.files == 1u) "file" else "files"}.",
    own.known.takeIf { it > 0u }?.let { "$it ${if (it == 1u) "song" else "songs"} of your library ${if (it == 1u) "plays" else "play"} from here." },
    own.others.takeIf { it > 0u }?.let { "$it more only this $DEVICE plays." },
    own.nameless.takeIf { it > 0u }?.let { "$it can’t be played: nothing says who ${if (it == 1u) "it is" else "they are"} by." },
  ).joinToString(" ")
}

private fun mayRead(context: Context) = ContextCompat.checkSelfPermission(context, READ) == PackageManager.PERMISSION_GRANTED

/** "Music/Albums" of the phone's own storage. */
fun shortOf(path: String): String = path.removePrefix(Environment.getExternalStorageDirectory().path).trimStart('/').ifEmpty { "The whole phone" }

/** The path of a folder picked in the system's window: `primary:Music/Albums`, or a card's id. None: it isn't a disk of this phone. */
private fun pathOf(tree: Uri): String? {
  if (tree.authority != "com.android.externalstorage.documents") return null
  val (volume, inside) = DocumentsContract.getTreeDocumentId(tree).split(':', limit = 2).takeIf { it.size == 2 } ?: return null
  val root = if (volume == "primary") Environment.getExternalStorageDirectory() else File("/storage/$volume")
  return File(root, inside).path.takeIf { File(it).isDirectory }
}
