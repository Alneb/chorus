package org.chorus.android.ui

import android.content.Context
import android.net.Uri
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.PickVisualMediaRequest
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.dp
import java.io.IOException
import org.chorus.android.DEVICE
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import org.chorus.android.Model
import uniffi.chorus.Claimed
import uniffi.chorus.Correcting
import uniffi.chorus.Disputed
import uniffi.chorus.Matched
import uniffi.chorus.Place
import uniffi.chorus.ToCorrect

fun Nav.correct(place: Place) = go(Screen.Aside(Side.CORRECT, Screen.Open(place).text()))

/** Correct a song, an album or an artist, for everybody on the server. Each change is made at once and can be undone. */
@Composable
fun CorrectScreen(what: String) {
  val model = LocalModel.current
  val place = (screen(what) as? Screen.Open)?.place ?: return
  Column(Modifier.fillMaxSize()) {
    Top("Correct it")
    Answered({ model.core.correcting(place) }, "Reading what is known…") { it, again -> Corrections(place, it, again) }
  }
}

@Composable
private fun Corrections(place: Place, c: Correcting, again: () -> Unit) {
  val model = LocalModel.current
  LazyColumn(Modifier.fillMaxSize(), rememberPlace(), contentPadding = PaddingValues(bottom = 24.dp)) {
    item("name") {
      Column(Modifier.padding(horizontal = GUTTER)) {
        Text(c.title, style = Type.heading)
        Text("What you change of this ${c.kind} changes for everybody on the server.", color = LocalColours.current.soft)
      }
    }
    c.ownPicture?.let { own -> item("picture") { OwnPicture(place, c, own, again) } }
    item("details") { Section("Details") }
    items(c.parts, { it.part }) { Part(it) { value -> model.corrected("Changed: ${it.label.lowercase()}", again) { model.core.correct(place, it.part, value) } } }
    if (c.disputed.isNotEmpty()) item("disputed") { Section("The sources disagree") }
    items(c.disputed, { "disputed ${it.field}" }) { Dispute(it) { claim -> model.corrected("${it.label}: ${claim.says}", again) { model.core.useClaim(place, it.field, claim.sourceId, claim.value) } } }
    if (c.matched.isNotEmpty()) item("matched") { Section("Matched with") }
    // Two songs made one keep both their links to the same source: only their places tell them apart.
    itemsIndexed(c.matched, { i, _ -> "matched $i" }) { _, it -> Match(it) { model.corrected("No longer matched with ${it.source}", again) { model.core.notThisMatch(place, it.sourceId) } } }
  }
}

/** Make a change, and offer to take it back. */
private fun Model.corrected(says: String, again: () -> Unit, change: suspend () -> List<String>) = slowly {
  val made = change()
  withContext(Dispatchers.Main) { again() }
  if (made.isEmpty()) said.value = says
  else backTaking(says) {
    attempt {
      core.takeBackCorrections(made)
      withContext(Dispatchers.Main) { again() }
    }
  }
}

@Composable
private fun Part(part: ToCorrect, change: (String) -> Unit) {
  val menus = LocalMenus.current
  val now = part.of.find { it.value == part.now }?.says ?: part.now
  Line(part.label, now.ifEmpty { "Not set" }, {
    if (part.of.isEmpty()) menus.ask(Question.Name(part.label, "Save", part.now, part.hint.ifEmpty { "Name" }, empty = part.mayBeEmpty, act = change))
    else {
      val all = listOf("" to "Not set") + part.of.map { it.value to it.says }
      menus.pick(part.label, all.map { it.second }, all.indexOfFirst { it.first == part.now }, { change(all[it].first) })
    }
  }) { Drawn(Glyph.EDIT, null, Modifier.padding(end = 12.dp), size = 18.dp, tint = LocalColours.current.soft) }
}

@Composable
private fun Dispute(field: Disputed, use: (Claimed) -> Unit) {
  Column(Modifier.fillMaxWidth().padding(bottom = 10.dp)) {
    Text(field.label, Modifier.padding(horizontal = GUTTER), style = Type.strong)
    for (claim in field.claims) Row(Modifier.fillMaxWidth().padding(horizontal = GUTTER, vertical = 4.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
      Column(Modifier.weight(1f)) {
        Text(claim.says)
        Text(claim.source, style = Type.small, color = LocalColours.current.soft)
      }
      if (claim.shown) Text("shown", style = Type.small, color = LocalColours.current.soft) else Quiet("Use this") { use(claim) }
    }
  }
}

@Composable
private fun Match(match: Matched, wrong: () -> Unit) {
  val pages = LocalUriHandler.current
  Line(match.source, if (match.link != null) "Tap to look at it" else "", match.link?.let { { pages.openUri(it) } }) { Quiet("This match is wrong", Modifier.padding(end = 12.dp), onClick = wrong) }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun OwnPicture(place: Place, c: Correcting, own: Boolean, again: () -> Unit) {
  val model = LocalModel.current
  val context = LocalContext.current
  val called = if (place is Place.Artist) "picture" else "cover"
  fun changed() {
    Pictures.turn++
    again()
  }
  fun back(says: String) = model.then({ model.core.unchoosePicture(place) }) {
    changed()
    model.said.value = says
  }
  val choose = rememberLauncherForActivityResult(ActivityResultContracts.PickVisualMedia()) { picked ->
    if (picked != null) model.slowly("Sending the picture…") {
      val bytes = bytesOf(context, picked)
      if (bytes == null) {
        model.said.value = "This $DEVICE can’t read that picture."
        return@slowly
      }
      model.core.choosePicture(place, bytes)
      withContext(Dispatchers.Main) { changed() }
      // The one chosen before it is gone: there is nothing to undo to.
      if (own) model.said.value = "The $called is changed" else model.backTaking("The $called is changed") { back("The $called is as it was") }
    }
  }
  Row(Modifier.fillMaxWidth().padding(GUTTER, 14.dp), Arrangement.spacedBy(16.dp), Alignment.CenterVertically) {
    Cover(model.core.page(place)?.covers?.firstOrNull(), c.title, 96.dp, round = place is Place.Artist)
    Column(Modifier.weight(1f), Arrangement.spacedBy(8.dp)) {
      if (own) Text("You or somebody else here chose this $called.", style = Type.small, color = LocalColours.current.soft)
      FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
        Quiet("Choose a $called") { choose.launch(PickVisualMediaRequest(ActivityResultContracts.PickVisualMedia.ImageOnly)) }
        if (own) Quiet("Take it back") { back("The $called of before is shown") }
      }
    }
  }
}

private suspend fun bytesOf(context: Context, picture: Uri): ByteArray? = withContext(Dispatchers.IO) {
  try {
    context.contentResolver.openInputStream(picture)?.use { it.readBytes() }
  } catch (_: IOException) {
    null
  }
}
