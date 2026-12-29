package org.chorus.android.ui

import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.LazyListScope
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.lazy.itemsIndexed
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.unit.Dp
import androidx.compose.ui.unit.dp
import androidx.lifecycle.compose.collectAsStateWithLifecycle
import org.chorus.android.Model
import uniffi.chorus.About
import uniffi.chorus.Did
import uniffi.chorus.Details
import uniffi.chorus.Elsewhere
import uniffi.chorus.Listed
import uniffi.chorus.Made
import uniffi.chorus.Place
import uniffi.chorus.SongCopy
import uniffi.chorus.To
import uniffi.chorus.Told

/** Everything about one song. */
@Composable
fun DetailsScreen(song: String) {
  val model = LocalModel.current
  Column(Modifier.fillMaxSize()) {
    Top("About this song")
    Answered({ model.core.details(song) }, "Reading it…", "details $song") { read, _ ->
      var now by remember(read) { mutableStateOf(read) }
      Whole(song, now) { copy -> model.slowly { now = model.core.chooseCopy(song, copy).also { model.answers.keep("details $song", it) } } }
    }
  }
}

@Composable
private fun Whole(song: String, d: Details, choose: (String?) -> Unit) {
  val model = LocalModel.current
  val nav = LocalNav.current
  val playing = playingSong()
  var silent by remember(song) { mutableStateOf<String?>(null) }
  val versions = asked(song, Elsewhere(emptyList(), emptyList(), emptyList(), ""), "versions $song", { silent = it }) { model.core.versions(song) }
  // Only the server knows them; without it the page is whole all the same.
  val people = asked(song, emptyList<Did>(), "took part $song", {}) { model.core.tookPart(song) }
  val story = asked<About?>(song, null, "about $song", {}) { model.core.about(Place.Song(song)) }
  val away = LocalAway.current
  // Only who may correct the library, never a guest.
  val corrects by model.corrects.collectAsStateWithLifecycle()
  var covers by remember(song) { mutableStateOf(false) }
  LazyColumn(Modifier.fillMaxSize(), rememberPlace(), contentPadding = PaddingValues(bottom = 24.dp)) {
    item("name") {
      Column(Modifier.padding(horizontal = GUTTER)) {
        Text(d.title, style = Type.heading)
        Text(d.artist, color = LocalColours.current.soft)
        PlayedOften(Place.Song(song))
        if (corrects) Quiet("Correct it", Modifier.padding(top = 8.dp), glyph = Glyph.EDIT) { nav.correct(Place.Song(song)) }
        d.song?.let { of ->
          Text("${d.versionOf} ${of.title}", Modifier.presses { nav.go(Screen.Aside(Side.DETAILS, of.id)) }, color = LocalColours.current.accent)
        }
      }
    }
    item("facts") { Facts(d.facts) }
    story?.let { item("story") { AboutIt(it, d.title, title = "The story of the song") } }
    val others = listOf(Made("Other versions here", d.versions)).filter { it.songs.isNotEmpty() }
    for (made in others + d.related) {
      item("made ${made.title}") { Section(made.title) }
      items(made.songs, { "${made.title} ${it.id}" }) { v -> SongLine(v, v.id == playing, { model.play(Place.Song(v.id), null, false) }, under = listOf(v.artist, v.album).filter { it != "" }.joinToString(" · ")) }
    }
    if (d.credits.isNotEmpty()) item("credits") {
      Section("Credits")
      Column(Modifier.fillMaxWidth().padding(vertical = 2.dp)) { for (c in d.credits) By(c) }
    }
    if (people.isNotEmpty()) item("took part") {
      Section("Who took part")
      Column(Modifier.fillMaxWidth().padding(vertical = 2.dp)) { for (p in people) By(p) }
      Soft("As Discogs says.")
    }
    if (d.albums.isNotEmpty()) {
      item("on") { Section(if (d.albums.size == 1) "On the album" else "On these albums") }
      items(d.albums, { "on ${it.name} ${it.to}" }) { on ->
        val here = (on.to as? To.Here)?.place
        if (here == null) Line(on.name, on.under, { nav.follow(on.to) }, lead = { Cover(on.cover, on.name, 52.dp) })
        else Picked(here) { mark, tap, hold ->
          Line(on.name, on.under, tap { nav.open(here) }, mark, onHold = hold, lead = { Cover(on.cover, on.name, 52.dp) }) { MoreOf(here, on.name) }
        }
      }
    }
    if (d.copies.isNotEmpty()) {
      item("copies") { Section(if (d.copies.size == 1) "The copy here" else "Copies") }
      items(d.copies, { it.id }) { Copy(it, d.copies.size > 1, choose) }
    }
    elsewhere("Also on the streaming services", versions.same, playing, model)
    elsewhere("Other versions to stream", versions.versions, playing, model)
    if (covers) elsewhere("Covers", versions.covers, playing, model)
    else if (versions.covers.isNotEmpty()) item("covers") { Quiet("Covers: ${versions.covers.size}", Modifier.padding(GUTTER, 12.dp)) { covers = true } }
    val why = silent ?: versions.silent
    if (why != "" && !away) item("silent") { Soft("There may be more versions to stream. $why") }
  }
}

private fun LazyListScope.elsewhere(says: String, songs: List<Listed>, playing: String?, model: Model) {
  if (songs.isEmpty()) return
  item(says) { Section(says) }
  itemsIndexed(songs, { i, _ -> "$says $i" }) { _, v -> ListedLine(v, playing) { model.playListed(listOf(v), 0, false) } }
}

@Composable
private fun Copy(copy: SongCopy, several: Boolean, choose: (String?) -> Unit) {
  Column(Modifier.padding(bottom = 12.dp)) {
    Text(copy.name, Modifier.padding(horizontal = GUTTER), style = Type.strong)
    Facts(copy.facts)
    if (several) Quiet(if (copy.chosen) "Your choice; tap to let chorus choose" else "Always play this one", Modifier.padding(horizontal = GUTTER), on = copy.chosen) {
      choose(if (copy.chosen) null else copy.id)
    }
  }
}

/** Who did what: a name with a page here opens it. */
@Composable
private fun By(c: Did) {
  val nav = LocalNav.current
  val to = c.place
  val tap = if (to == null) Modifier else Modifier.clickable(role = Role.Button, onClickLabel = "Open") { nav.open(to) }
  Row(Modifier.fillMaxWidth().then(tap).heightIn(min = if (to == null) 0.dp else 48.dp).padding(horizontal = GUTTER, vertical = 2.dp), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
    Text(c.told.label, Modifier.width(110.dp), style = Type.small, color = LocalColours.current.soft)
    Text(c.told.value, Modifier.weight(1f), style = Type.small)
    if (to != null) Drawn(Glyph.FORTH, null, size = 16.dp, tint = LocalColours.current.soft)
  }
}

/** What is known, a line each. One with a page elsewhere opens it in the browser. */
@Composable
fun Facts(facts: List<Told>, inset: Dp = GUTTER) {
  val model = LocalModel.current
  val pages = LocalUriHandler.current
  Column(Modifier.fillMaxWidth().padding(inset, 6.dp), Arrangement.spacedBy(8.dp)) {
    for (f in facts) {
      val to = f.link
      val tap = if (to == null) Modifier else Modifier.clickable(role = Role.Button, onClickLabel = "Open its page in the browser") {
        runCatching { pages.openUri(to) }.onFailure { model.said.value = "No browser opened." }
      }.heightIn(min = 48.dp)
      Row(Modifier.fillMaxWidth().then(tap), Arrangement.spacedBy(12.dp), Alignment.CenterVertically) {
        Text(f.label, Modifier.width(110.dp), style = Type.small, color = LocalColours.current.soft)
        Text(f.value, Modifier.weight(1f), style = Type.small, color = if (to == null) Color.Unspecified else LocalColours.current.accent)
        if (to != null) Drawn(Glyph.GLOBE, null, size = 16.dp, tint = LocalColours.current.accent)
      }
    }
  }
}
