package org.chorus.android.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.ExperimentalLayoutApi
import androidx.compose.foundation.layout.FlowRow
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.chorus.android.Model
import org.chorus.android.said
import uniffi.chorus.Change
import uniffi.chorus.CopyRules
import uniffi.chorus.Place
import uniffi.chorus.Scrobbler
import uniffi.chorus.Scrobblers
import uniffi.chorus.Setting
import uniffi.chorus.Settings
import uniffi.chorus.SoundChoice
import uniffi.chorus.Trouble

/** The settings the server keeps: the same on every device, but for this phone's own quality. */
@Composable
fun ServerSettings() {
  val model = LocalModel.current
  Answered({ model.core.settings() }, "Reading your settings…", "settings") { read, _ ->
    var now by remember(read) { mutableStateOf(read) }
    Chosen(now) { to -> model.attempt { now = model.core.changeSetting(to).also { model.answers.keep("settings", it) } } }
    Files()
  }
}

/** How this phone sounds; it needs no server. */
@Composable
fun SoundSettings() {
  val model = LocalModel.current
  var now by remember { mutableStateOf(model.core.sound()) }
  val s = now ?: return
  fun choose(to: SoundChoice) = model.attempt { now = model.core.changeSound(to) }
  Column(Modifier.padding(horizontal = GUTTER)) {
    Text("Sound", Modifier.padding(top = 18.dp), style = Type.heading)
    Text("For what plays on this phone.", style = Type.small, color = LocalColours.current.soft)
    Choose("Loudness", s.levels, s.level.toInt()) { choose(SoundChoice.Level(it.toUInt())) }
    Choose("Songs run into each other", s.crossfades, s.crossfade.toInt()) { choose(SoundChoice.Crossfade(it.toUInt())) }
    Choose("Equalizer", s.equalisers, s.equaliser.toInt()) { choose(SoundChoice.Equaliser(it.toUInt())) }
    Choose("Speed", s.speeds, s.speed.toInt()) { choose(SoundChoice.Speed(it.toUInt())) }
  }
}

/** Which file plays when a song has several. */
@Composable
private fun Files() {
  val model = LocalModel.current
  Answered({ model.core.copyRules(null) }, "Reading your rules…", "copy rules") { read, _ ->
    var now by remember(read) { mutableStateOf(read) }
    fun change(work: suspend () -> CopyRules) = model.attempt { now = work().also { model.answers.keep("copy rules", it) } }
    Column(Modifier.padding(horizontal = GUTTER)) {
      Choose("When a song has several files", now.choices, now.now.toInt()) { change { model.core.setCopyRule(null, it.toUInt()) } }
      now.narrower.forEach { r ->
        Row(Modifier.padding(top = 8.dp), Arrangement.spacedBy(8.dp), Alignment.CenterVertically) {
          Column(Modifier.weight(1f)) {
            Text(r.name, style = Type.strong)
            Text(r.note, style = Type.small, color = LocalColours.current.soft)
          }
          Quiet("Remove") { change { model.core.dropCopyRule(r.id) } }
        }
      }
    }
  }
}

/** The same for one album or artist, over the rule for everything. */
fun MenuHost.files(model: Model, place: Place, name: String) = model.attempt {
  val rules = model.core.copyRules(place)
  withContext(Dispatchers.Main) {
    val choices = listOf("As for everything") + rules.choices.drop(1)
    pick("Which files play", choices, rules.now.toInt(), { model.attempt { model.core.setCopyRule(place, it.toUInt()) } }, name)
  }
}

@Composable
private fun Chosen(s: Settings, set: (Setting) -> Unit) {
  Column(Modifier.padding(horizontal = GUTTER)) {
    Text("How music is sent", Modifier.padding(top = 18.dp), style = Type.heading)
    Text("Lower quality loads less. Songs kept on this phone stay as they are.", style = Type.small, color = LocalColours.current.soft)
    Choose("On Wi-Fi", s.qualities, s.wifi.toInt()) { set(Setting.Wifi(it.toUInt())) }
    Choose("On mobile data", s.qualities, s.mobile.toInt()) { set(Setting.Mobile(it.toUInt())) }
    Choose("On this phone only", listOf("As above") + s.qualities, s.here?.let { it.toInt() + 1 } ?: 0) { set(Setting.Here(if (it == 0) null else (it - 1).toUInt())) }
    Text("Playing", Modifier.padding(top = 18.dp), style = Type.heading)
    Choose("Shuffle", s.shufflers, s.shuffler.toInt()) { set(Setting.Shuffler(it.toUInt())) }
    Toggle("Go on when the queue ends", "Songs like the last one follow it.", s.goOn) { set(Setting.GoOn(it)) }
    Toggle("Show what I hid", "Hidden songs, albums and artists stay in the lists.", s.showHidden) { set(Setting.ShowHidden(it)) }
    Toggle("ListenBrainz’s weekly playlists", "They appear among your playlists.", s.weeklies) { set(Setting.Weeklies(it)) }
    Toggle("Download what I love", "The server gets the file of a streamed song you love.", s.loveOwns) { set(Setting.LoveOwns(it)) }
  }
}

/** Where listens are sent. */
@Composable
fun ScrobblersScreen() {
  val model = LocalModel.current
  Column(Modifier.fillMaxSize()) {
    Top("Scrobbling")
    Answered({ model.core.scrobblers() }, "Reading your accounts…") { read, _ ->
      var now by remember(read) { mutableStateOf(read) }
      Accounts(now) { act -> model.attempt { act()?.let { now = it } } }
    }
  }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Accounts(all: Scrobblers, change: (suspend () -> Scrobblers?) -> Unit) {
  val model = LocalModel.current
  val menus = LocalMenus.current
  val pages = LocalUriHandler.current
  val core = model.core
  // The page to approve chorus on opens in the browser: this outlives the way there and back.
  var token by rememberSaveable { mutableStateOf<String?>(null) }
  LazyColumn(Modifier.fillMaxSize(), contentPadding = PaddingValues(GUTTER, 0.dp, GUTTER, 24.dp)) {
    if (all.accounts.isEmpty()) item("none") { Text("What you play is counted here. Link an account to send it there too.", color = LocalColours.current.soft) }
    items(all.accounts, { it.id }) { a -> Account(a, change) }
    item("link") {
      FlowRow(Modifier.padding(top = 16.dp), Arrangement.spacedBy(8.dp), Arrangement.spacedBy(8.dp)) {
        Quiet("Link ListenBrainz") {
          menus.ask(Question.Name("Link ListenBrainz", "Link", "", "The user token of your ListenBrainz settings") { t -> change { core.linkListenbrainz(t) } })
        }
        val waiting = token
        if (waiting != null) {
          Fill("I approved it") {
            change {
              val done = core.finishLastfm(waiting)
              if (done == null) model.said.value = "Last.fm says it isn’t approved yet." else token = null
              done
            }
          }
        } else if (all.lastfm) {
          Quiet("Link Last.fm") {
            change {
              val linking = core.linkLastfm()
              token = linking.token
              runCatching { pages.openUri(linking.url) }.onFailure { model.said.value = "No browser opened for Last.fm’s page." }
              null
            }
          }
        }
      }
      if (!all.lastfm) Text(
        "Last.fm can’t be linked yet: this server has no Last.fm key. An admin adds it on the web, under Server.",
        Modifier.padding(top = 12.dp), style = Type.small, color = LocalColours.current.soft,
      )
    }
  }
}

@Composable
private fun Account(a: Scrobbler, change: (suspend () -> Scrobblers?) -> Unit) {
  val core = LocalModel.current.core
  val menus = LocalMenus.current
  Toggle(a.name, a.note, a.on) { on -> change { core.switchScrobbler(a.id, on) } }
  Row(horizontalArrangement = Arrangement.spacedBy(8.dp)) {
    if (a.note != "") Quiet("Send now") { change { core.retryScrobbler(a.id) } }
    Quiet("Remove") {
      menus.ask(Question.Sure("Remove ${a.name}?", "What still waits for it is not sent. What it has stays there.", "Remove") { change { core.removeScrobbler(a.id) } })
    }
  }
}

/** Hearts, ratings, stars and hides as they were given, each with a way back. */
@Composable
fun MyChangesScreen() {
  Column(Modifier.fillMaxSize()) {
    Top("What you marked")
    MyChanges()
  }
}

/** The list of them, also a part of the history. */
@Composable
fun MyChanges() {
  val scope = rememberCoroutineScope()
  val model = LocalModel.current
  var all by remember { mutableStateOf(model.answers.of<List<Change>>("my changes")) }
  var why by remember { mutableStateOf<String?>(null) }
  var end by remember { mutableStateOf(false) }
  suspend fun more(from: List<Change>) {
    try {
      why = null
      val next = model.core.myChanges(from.lastOrNull()?.id)
      end = next.isEmpty()
      all = from + next
    } catch (e: Trouble) {
      why = e.said()
    }
  }
  /** What was read further down stays, and so does one's place in it. */
  suspend fun afresh() {
    val fresh = model.core.myChanges(null)
    all = fresh + all.orEmpty().filter { x -> fresh.none { it.id == x.id } }
  }
  fun undo(c: Change) = model.attempt {
    model.core.undoMyChange(c.id)
    all = all?.map { if (it.id == c.id) it.copy(stands = false) else it }
    afresh()
  }
  LaunchedEffect(Unit) {
    if (all == null) more(emptyList()) else try { afresh() } catch (e: Trouble) { why = e.said() }
  }
  LaunchedEffect(all) { all?.let { model.answers.keep("my changes", it) } }
  val list = all
  val problem = why
  when {
    list == null && problem != null -> Message("The server didn’t answer", problem, "Try again") { scope.launch { more(emptyList()) } }
    list == null -> Soft("Reading it…")
    list.isEmpty() -> Message("Nothing yet", "Hearts, ratings, stars and hidden things are listed here.", null) {}
    else -> LazyColumn(Modifier.fillMaxSize(), rememberPlace(), contentPadding = PaddingValues(bottom = 24.dp)) {
      items(list, { it.id }) { c -> ChangeLine(c) { undo(c) } }
      if (problem != null) item("problem") { Quiet("Try again", Modifier.padding(GUTTER, 8.dp)) { scope.launch { more(list) } } }
      else if (!end) item("more ${list.size}") { LaunchedEffect(Unit) { more(list) } }
    }
  }
}
