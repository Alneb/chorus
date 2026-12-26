package org.chorus.android.ui

import android.content.Context
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.runtime.Composable
import androidx.compose.ui.platform.LocalContext
import java.io.File
import java.io.IOException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.chorus.android.Model

/** One's listens, playlists and what one loves, saved where one says. */
@Composable
fun OwnData() {
  val model = LocalModel.current
  val context = LocalContext.current.applicationContext
  val save = rememberLauncherForActivityResult(ActivityResultContracts.CreateDocument("application/zip")) { to ->
    if (to != null) model.attempt { model.saveOwnData(context, to) }
  }
  Goes("Download your data", "Your history, playlists and what you love, as one zip") { save.launch("chorus-data.zip") }
}

private suspend fun Model.saveOwnData(context: Context, to: Uri) {
  said.value = "Your data is on its way…"
  val file = File(context.cacheDir, "own-data-${System.nanoTime()}")
  try {
    core.ownData(file.path)
    withContext(Dispatchers.IO) {
      val out = context.contentResolver.openOutputStream(to) ?: throw IOException("it can’t be opened")
      out.use { stream -> file.inputStream().use { it.copyTo(stream) } }
    }
    said.value = "Your data is saved"
  } catch (e: IOException) {
    said.value = "It couldn’t be saved: ${e.message}"
  } finally {
    withContext(Dispatchers.IO) { file.delete() }
  }
}
