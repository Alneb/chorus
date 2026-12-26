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
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalUriHandler
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import org.chorus.android.Model
import org.chorus.android.said
import uniffi.chorus.Change
import uniffi.chorus.PastListens
import uniffi.chorus.Place
import uniffi.chorus.Scrobbler
import uniffi.chorus.Scrobblers
import uniffi.chorus.Trouble

/** Which file of a song plays, for one album or artist: over the rule for everything in the settings. */
fun MenuHost.files(model: Model, place: Place, name: String) = model.slowly {
  val rules = model.core.copyRules(place)
  withContext(Dispatchers.Main) {
    val choices = listOf("As for everything") + rules.choices.drop(1)
    pick("Which files play", choices, rules.now.toInt(), { model.slowly { model.core.setCopyRule(place, it.toUInt()); model.said.value = "Saved for $name." } }, name)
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
      Accounts(now) { act -> model.slowly { act()?.let { now = it } } }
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
        "No Last.fm key on this server yet. An admin adds it on the web, under Server.",
        Modifier.padding(top = 12.dp), style = Type.small, color = LocalColours.current.soft,
      )
    }
  }
}

@OptIn(ExperimentalLayoutApi::class)
@Composable
private fun Account(a: Scrobbler, change: (suspend () -> Scrobblers?) -> Unit) {
  val model = LocalModel.current
  val core = model.core
  val menus = LocalMenus.current
  Toggle(a.name, a.note, a.on) { on -> change { core.switchScrobbler(a.id, on) } }
  FlowRow(horizontalArrangement = Arrangement.spacedBy(8.dp), verticalArrangement = Arrangement.spacedBy(8.dp)) {
    if (a.note != "") Quiet("Send now") { change { core.retryScrobbler(a.id) } }
    // What is seldom done is away from what is pressed often.
    Quiet("More…") {
      model.attempt {
        val past = if (a.takesPast) runCatching { core.pastListens(a.id) }.getOrNull() else null
        withContext(Dispatchers.Main) { menus.open(a.name, "", null, seldom(a, past, model, menus, change)) }
      }
    }
  }
}

/** Past listens are offered only when there are some to send, and only after the number was read. */
private fun seldom(a: Scrobbler, past: PastListens?, model: Model, menus: MenuHost, change: (suspend () -> Scrobblers?) -> Unit): List<Choice> = buildList {
  val core = model.core
  fun send(says: String, n: ULong, back: Boolean, why: String) {
    val listens = "%,d ${if (n == 1uL) "listen" else "listens"}".format(n.toLong())
    add(Choice(Glyph.UP, "$says…", note = listens) {
      menus.ask(Question.Sure("Send $listens?", why, "Send them") {
        change { core.sendPastListens(a.id, back).also { model.said.value = it.says }.scrobblers }
      })
    })
  }
  if (past != null && past.others > 0uL)
    send("Send past listens", past.others, false, "They go to ${a.name}, the newest first. What you play meanwhile still goes at once. What came from there stays out: it is there already.")
  if (past != null && past.fromThere > 0uL)
    send("Fill the empty account", past.others + past.fromThere, true, "${a.name} has no listens. Those that were imported from there once go back now, with all others.")
  add(Choice(Glyph.CLOSE, "Remove…") {
    menus.ask(Question.Sure("Remove ${a.name}?", "What still waits for it is not sent. What it has stays there.", "Remove") { change { core.removeScrobbler(a.id) } })
  })
}

/** Hearts, ratings, stars and hides as they were given, each with a way back. */
@Composable
fun MyChangesScreen() {
  Column(Modifier.fillMaxSize()) {
    Top("Loved and rated")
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
  fun undo(c: Change) = model.slowly {
    model.core.undoMyChange(c.id, c.twin)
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
    list == null && problem != null -> Message("This didn’t load", problem, "Try again") { scope.launch { more(emptyList()) } }
    list == null -> Soft("Reading it…")
    list.isEmpty() -> Message("Nothing yet", "Hearts, ratings, stars and hidden things are listed here.", null) {}
    else -> LazyColumn(Modifier.fillMaxSize(), rememberPlace(), contentPadding = PaddingValues(bottom = 24.dp)) {
      items(list, { it.id }) { c -> ChangeLine(c) { undo(c) } }
      if (problem != null) item("problem") { Quiet("Try again", Modifier.padding(GUTTER, 8.dp)) { scope.launch { more(list) } } }
      else if (!end) item("more ${list.size}") { LaunchedEffect(Unit) { more(list) } }
    }
  }
}
